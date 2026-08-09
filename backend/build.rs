use std::{env, error::Error, fs, path::PathBuf};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use postgresql_archive::{VersionReq, blocking::get_archive, configuration::theseus};

const POSTGRESQL_VERSION: &str = "18.4.0";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rustc-env=TRAKKIN_APP_POSTGRESQL_VERSION={POSTGRESQL_VERSION}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=migrations");
    embed_postgresql()
}

fn embed_postgresql() -> Result<(), Box<dyn Error>> {
    let version = VersionReq::parse(&format!("={POSTGRESQL_VERSION}"))?;
    let (_, archive) = get_archive(theseus::URL, &version)?;
    let output = PathBuf::from(env::var("OUT_DIR")?).join("postgresql.tar.gz");
    package_runtime(&archive, fs::File::create(output)?)?;
    Ok(())
}

fn package_runtime(archive: &[u8], output: impl std::io::Write) -> std::io::Result<()> {
    let mut source = tar::Archive::new(GzDecoder::new(archive));
    let mut runtime = tar::Builder::new(GzEncoder::new(output, Compression::fast()));
    for entry in source.entries()? {
        let entry = entry?;
        let path = entry.path()?.into_owned();
        let relative = path.iter().skip(1).collect::<PathBuf>();
        if relative.starts_with("include") || relative.extension().is_some_and(|ext| ext == "a") {
            continue;
        }
        if relative.starts_with("bin")
            && !entry.header().entry_type().is_dir()
            && !matches!(
                relative.file_stem().and_then(|name| name.to_str()),
                Some("postgres" | "initdb" | "pg_ctl")
            )
        {
            continue;
        }
        runtime.append_data(&mut entry.header().clone(), path, entry)?;
    }
    runtime.into_inner()?.finish()?;
    Ok(())
}
