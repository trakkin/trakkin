use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

const BOOTSTRAP_JSON: &str =
    "#[derive(serde::Deserialize, serde::Serialize)]\n#[serde(rename_all = \"camelCase\")]";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let proto_root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("proto");
    let mut protos = Vec::new();
    collect_protos(&proto_root, &mut protos)?;
    protos.sort();
    let descriptor_path = PathBuf::from(env::var("OUT_DIR")?).join("trakkin_provider.bin");
    let protoc = protoc_bin_vendored::protoc_bin_path()?;

    let mut prost_config = tonic_prost_build::Config::new();
    prost_config.protoc_executable(protoc);

    let mut builder = tonic_prost_build::configure().file_descriptor_set_path(descriptor_path);
    for message in ["LaunchRequest", "ReadyMessage"] {
        builder = builder.type_attribute(format!("trakkin.bootstrap.v1.{message}"), BOOTSTRAP_JSON);
    }
    builder.compile_with_config(prost_config, &protos, &[proto_root])?;

    println!("cargo:rerun-if-changed=proto/trakkin");
    Ok(())
}

fn collect_protos(directory: &Path, protos: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            collect_protos(&path, protos)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension == "proto")
        {
            protos.push(path);
        }
    }
    Ok(())
}
