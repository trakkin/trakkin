use std::{path::Path, process::Command};

pub struct NativePublisher {
    pub provider_id: String,
}

impl NativePublisher {
    pub async fn for_provider(registry: &str, binary: &Path, provider_name: &str) -> Self {
        Self::version(registry, binary, provider_name, "0.0.0")
    }

    pub fn version(registry: &str, binary: &Path, provider_name: &str, version: &str) -> Self {
        let endpoint = url::Url::parse(registry).unwrap();
        assert_eq!(endpoint.scheme(), "http");
        assert!(matches!(
            endpoint.host_str(),
            Some("127.0.0.1" | "localhost")
        ));
        let reference = registry.strip_prefix("http://").unwrap();
        let platform = match std::env::consts::ARCH {
            "x86_64" => "linux/amd64",
            "aarch64" => "linux/arm64",
            _ => panic!("unsupported fixture architecture"),
        };
        let artifact = tempfile::tempdir().unwrap();
        std::fs::copy(binary, artifact.path().join("provider")).unwrap();
        std::fs::write(
            artifact.path().join("provider.json"),
            serde_json::to_vec(&serde_json::json!({
                "schema": trakkin_provider_release::PROVIDER_SCHEMA,
                "id": provider_name,
                "name": "Independent fixture",
                "version": version,
                "platforms": [platform],
                "protocol": trakkin_provider_sdk::PROTOCOL_VERSION.to_string(),
            }))
            .unwrap(),
        )
        .unwrap();
        let manifest = oras(
            Some(artifact.path()),
            &[
                "push",
                "--plain-http",
                "--format",
                "go-template={{.digest}}",
                "--artifact-type",
                "application/vnd.trakkin.provider.v1",
                "--artifact-platform",
                platform,
                &format!(
                    "{reference}:{provider_name}_platform_{}_v{version}",
                    platform.replace('/', "-")
                ),
                "provider.json:application/vnd.trakkin.provider.metadata.v1+json",
                "provider:application/vnd.trakkin.provider.binary.v1",
            ],
        );
        oras(
            None,
            &[
                "manifest",
                "index",
                "create",
                "--plain-http",
                "--artifact-type",
                "application/vnd.trakkin.provider.v1",
                &format!("{reference}:{provider_name}_v{version}"),
                &manifest,
            ],
        );
        Self {
            provider_id: format!("{}/{}", super::SOURCE_ID, provider_name),
        }
    }
}

pub fn oras(directory: Option<&Path>, arguments: &[&str]) -> String {
    let mut command = Command::new("oras");
    command.args(arguments);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}
