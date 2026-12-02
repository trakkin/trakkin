use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

const BOOTSTRAP_JSON: &str =
    "#[derive(serde::Deserialize, serde::Serialize)]\n#[serde(rename_all = \"camelCase\")]";
const OWNED_JSON: &str = "#[derive(serde::Deserialize, serde::Serialize)]\n#[serde(rename_all = \"camelCase\", deny_unknown_fields)]";
const JSON_SCHEMA: &str = "#[cfg_attr(feature = \"schema\", derive(utoipa::ToSchema))]";
const SCALAR_JSON: &str = r#"#[derive(serde::Deserialize, serde::Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let proto_root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("proto");
    let mut protos = Vec::new();
    collect_protos(&proto_root, &mut protos)?;
    protos.sort();
    let descriptor_path = PathBuf::from(env::var("OUT_DIR")?).join("trakkin_provider.bin");
    let protoc = protoc_bin_vendored::protoc_bin_path()?;

    let mut prost_config = tonic_prost_build::Config::new();
    prost_config.protoc_executable(protoc);

    let mut builder = tonic_prost_build::configure()
        .file_descriptor_set_path(descriptor_path)
        .type_attribute("trakkin.common.v1.Scalar.value", SCALAR_JSON)
        .type_attribute("trakkin.common.v1.Scalar.value", JSON_SCHEMA)
        .type_attribute(
            "trakkin.common.v1.Scalar.value",
            r#"#[cfg_attr(feature = "schema", schema(as = ScalarValue, description = "A provider metadata value. Decimals are strings, bytes are hexadecimal and timestamps are Unix milliseconds."))]"#,
        )
        .field_attribute(
            "trakkin.common.v1.Scalar.value.bytes",
            r#"#[serde(with = "crate::common::hex_bytes")]
#[cfg_attr(feature = "schema", schema(value_type = String))]"#,
        );
    for message in ["LaunchRequest", "ReadyMessage"] {
        builder = builder.type_attribute(format!("trakkin.bootstrap.v1.{message}"), BOOTSTRAP_JSON);
    }
    for message in ["Term", "BinaryAssetReference"] {
        builder = builder.type_attribute(format!("trakkin.control.v1.{message}"), OWNED_JSON);
    }
    for message in ["CalendarDate", "Key"] {
        let path = format!("trakkin.common.v1.{message}");
        builder = builder
            .type_attribute(&path, OWNED_JSON)
            .type_attribute(path, JSON_SCHEMA);
    }
    builder = builder
        .type_attribute(
            "trakkin.common.v1.Key",
            r#"#[derive(Ord, PartialOrd)]
#[cfg_attr(feature = "schema", schema(description = "A provider key. Compare both the namespace and the value when matching keys."))]"#,
        )
        .btree_map(".trakkin.library.v1");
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
