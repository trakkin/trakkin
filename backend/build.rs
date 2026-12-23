use std::{env, error::Error};

const POSTGRESQL_VERSION: &str = "19.0.0";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rustc-env=TRAKKIN_APP_POSTGRESQL_VERSION={POSTGRESQL_VERSION}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=migrations");
    let embeds_frontend =
        cfg!(feature = "bundled") && env::var_os("CARGO_CFG_DEBUG_ASSERTIONS").is_none();
    if embeds_frontend {
        println!("cargo:rerun-if-changed=../frontend/build");
    }

    #[cfg(feature = "embedded-database")]
    embed_postgresql()?;

    Ok(())
}

#[cfg(feature = "embedded-database")]
fn embed_postgresql() -> Result<(), Box<dyn Error>> {
    use std::{fs, io, path::PathBuf};

    use postgresql_archive::{VersionReq, blocking::get_archive, configuration::theseus};
    use sha2::{Digest, Sha256};

    println!("cargo:rerun-if-env-changed=TRAKKIN_APP_POSTGRESQL_ARCHIVE");
    println!("cargo:rerun-if-env-changed=TRAKKIN_APP_POSTGRESQL_ARCHIVE_SHA256");
    let archive = match (
        env::var_os("TRAKKIN_APP_POSTGRESQL_ARCHIVE"),
        env::var_os("TRAKKIN_APP_POSTGRESQL_ARCHIVE_SHA256"),
    ) {
        (Some(path), Some(digest)) => {
            let path = PathBuf::from(path);
            println!("cargo:rerun-if-changed={}", path.display());
            let archive = fs::read(&path)?;
            let actual = Sha256::digest(&archive)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            if digest.to_str() != Some(&actual) {
                return Err(io::Error::other("prefetched PostgreSQL archive does not match TRAKKIN_APP_POSTGRESQL_ARCHIVE_SHA256").into());
            }
            archive
        }
        (None, None) => {
            let version = VersionReq::parse(&format!("={POSTGRESQL_VERSION}"))?;
            get_archive(theseus::URL, &version).map_err(|error| io::Error::other(format!(
                "could not retrieve PostgreSQL {POSTGRESQL_VERSION} from Theseus: {error}; set TRAKKIN_APP_POSTGRESQL_ARCHIVE and TRAKKIN_APP_POSTGRESQL_ARCHIVE_SHA256 to use a prefetched archive"
            )))?.1
        }
        _ => {
            return Err(io::Error::other(
                "set TRAKKIN_APP_POSTGRESQL_ARCHIVE and TRAKKIN_APP_POSTGRESQL_ARCHIVE_SHA256 together",
            )
            .into());
        }
    };
    let output = PathBuf::from(env::var("OUT_DIR")?).join("postgresql.tar.gz");
    package_runtime(&archive, fs::File::create(output)?)?;
    Ok(())
}

#[cfg(feature = "embedded-database")]
fn package_runtime(archive: &[u8], output: impl std::io::Write) -> std::io::Result<()> {
    use flate2::{Compression, read::GzDecoder, write::GzEncoder};

    let mut source = tar::Archive::new(GzDecoder::new(archive));
    let mut runtime = tar::Builder::new(GzEncoder::new(output, Compression::fast()));
    for entry in source.entries()? {
        let entry = entry?;
        let path = entry.path()?.into_owned();
        let relative = path.iter().skip(1).collect::<std::path::PathBuf>();
        if relative.starts_with("include") || relative.extension().is_some_and(|ext| ext == "a") {
            continue;
        }
        if relative.starts_with("bin")
            && !entry.header().entry_type().is_dir()
            && !matches!(
                relative.file_stem().and_then(|name| name.to_str()),
                Some(
                    "postgres"
                        | "initdb"
                        | "pg_ctl"
                        | "pg_basebackup"
                        | "pg_verifybackup"
                        | "pg_waldump"
                )
            )
        {
            continue;
        }
        runtime.append_data(&mut entry.header().clone(), path, entry)?;
    }
    runtime.into_inner()?.finish()?;
    Ok(())
}
