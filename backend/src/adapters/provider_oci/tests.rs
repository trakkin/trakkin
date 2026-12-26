use std::{path::Path, process::Command};

use semver::VersionReq;
use time::OffsetDateTime;
use trakkin_provider_release::{PROVIDER_SCHEMA, ProviderMaintainer};
use uuid::Uuid;

use super::*;

fn push_test_provider_manifest(
    directory: &Path,
    repository: &str,
    tag: &str,
    platform: &str,
) -> String {
    run_oras(
        Some(directory),
        &[
            "push".to_owned(),
            "--plain-http".to_owned(),
            "--format".to_owned(),
            "go-template={{.digest}}".to_owned(),
            "--artifact-type".to_owned(),
            PROVIDER_ARTIFACT_TYPE.to_owned(),
            "--artifact-platform".to_owned(),
            platform.to_owned(),
            format!("{repository}:{tag}"),
            format!("provider.json:{PROVIDER_METADATA_MEDIA_TYPE}"),
            format!("provider:{PROVIDER_BINARY_MEDIA_TYPE}"),
        ],
    )
}

fn move_test_release_tag(repository: &str, tag: &str, manifest_digest: &str) -> String {
    run_oras(
        None,
        &[
            "manifest".to_owned(),
            "index".to_owned(),
            "create".to_owned(),
            "--plain-http".to_owned(),
            "--artifact-type".to_owned(),
            PROVIDER_ARTIFACT_TYPE.to_owned(),
            format!("{repository}:{tag}"),
            manifest_digest.to_owned(),
        ],
    );
    run_oras(
        None,
        &[
            "resolve".to_owned(),
            "--plain-http".to_owned(),
            format!("{repository}:{tag}"),
        ],
    )
}

fn run_oras(directory: Option<&Path>, arguments: &[String]) -> String {
    let mut command = Command::new("oras");
    command.args(arguments);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    let output = command.output().expect("oras is available on PATH");
    assert!(
        output.status.success(),
        "oras failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("oras output is UTF-8")
        .trim()
        .to_owned()
}

#[tokio::test]
#[ignore = "set TRAKKIN_APP_TEST_PROVIDER_MUTATION_REPOSITORY_URL to a disposable loopback OCI repository and provide oras on PATH"]
async fn digest_pinned_pull_survives_release_tag_mutation() {
    let repository_url = std::env::var("TRAKKIN_APP_TEST_PROVIDER_MUTATION_REPOSITORY_URL")
        .expect("TRAKKIN_APP_TEST_PROVIDER_MUTATION_REPOSITORY_URL is set");
    let repository = parse_repository_url(&repository_url).expect("repository URL is valid");
    assert!(matches!(repository.protocol, RepositoryProtocol::Http));

    let directory = tempfile::tempdir().expect("temporary artifact directory");
    let provider_id = "dev.trakkin.digest-mutation";
    let version = Version::new(1, 0, 0);
    let platform = if cfg!(target_arch = "aarch64") {
        "linux/arm64"
    } else {
        "linux/amd64"
    };
    let release_tag = provider_release_tag(provider_id, &version).expect("release tag");
    let metadata = serde_json::to_vec(&serde_json::json!({
        "schema": PROVIDER_SCHEMA,
        "id": provider_id,
        "name": "Digest mutation fixture",
        "version": version,
        "platforms": [platform],
        "protocol": PROTOCOL_VERSION.to_string()
    }))
    .expect("provider metadata");
    std::fs::write(directory.path().join("provider.json"), metadata)
        .expect("provider metadata is written");
    let native = std::env::var("TRAKKIN_APP_TEST_NATIVE_PROVIDER_BINARY")
        .expect("TRAKKIN_APP_TEST_NATIVE_PROVIDER_BINARY points to a static native provider");
    let first_binary = std::fs::read(native).expect("native provider bytes");
    std::fs::write(directory.path().join("provider"), &first_binary)
        .expect("first provider revision is written");

    let first_manifest = push_test_provider_manifest(
        directory.path(),
        &repository.reference,
        "digest-mutation-a",
        platform,
    );
    let first_digest = move_test_release_tag(&repository.reference, &release_tag, &first_manifest);
    let source = ProviderSourceSnapshot {
        id: Uuid::from_u128(1),
        checks: Default::default(),
        repository_url,
        publisher: None,
        available_providers: Vec::new(),
        trusted_at: OffsetDateTime::UNIX_EPOCH,
        revoked_at: None,
        last_checked_at: None,
        last_error: None,
    };
    let artifact_source = OciProviderSource::default();
    let provider_id = format!("{}/{}", source.id, provider_id);
    let first_inspection = artifact_source
        .inspect(&source, &provider_id, &version, platform)
        .await
        .expect("first release is inspected");
    assert_eq!(first_inspection.index_digest, first_digest);

    let mut second_binary = first_binary.clone();
    second_binary.extend_from_slice(b"revision B");
    std::fs::write(directory.path().join("provider"), second_binary)
        .expect("second provider revision is written");
    let second_manifest = push_test_provider_manifest(
        directory.path(),
        &repository.reference,
        "digest-mutation-b",
        platform,
    );
    let second_digest =
        move_test_release_tag(&repository.reference, &release_tag, &second_manifest);
    let second_inspection = artifact_source
        .inspect(&source, &provider_id, &version, platform)
        .await
        .expect("moved release tag is inspected");
    assert_eq!(second_inspection.index_digest, second_digest);
    assert_ne!(first_digest, second_digest);

    let pulled = artifact_source
        .pull_pinned(&source, &provider_id, &version, &first_digest, platform)
        .await
        .expect("original digest remains pullable");
    assert_eq!(pulled.index_digest, first_digest);
    assert_eq!(pulled.binary, first_binary);
}

#[test]
fn metadata_requires_identity_and_platform() {
    let metadata = ProviderMetadata {
        schema: PROVIDER_SCHEMA.to_owned(),
        id: "dev.trakkin.fixture".to_owned(),
        name: Some("Fixture".to_owned()),
        description: None,
        version: Version::new(1, 2, 3),
        platforms: vec!["linux/amd64".to_owned()],
        protocol: VersionReq::parse("1.0").unwrap(),
        repo: Some("https://github.com/trakkin/trakkin".to_owned()),
        homepage: None,
        documentation: None,
        release_notes: None,
        license: Some("Apache-2.0".to_owned()),
        maintainer: Some(ProviderMaintainer {
            name: "Trakkin".to_owned(),
            email: None,
            url: Some("https://trakkin.dev".to_owned()),
        }),
        icon: None,
    };

    metadata
        .validate("dev.trakkin.fixture", &Version::new(1, 2, 3), "linux/amd64")
        .expect("metadata is compatible");
    assert!(
        metadata
            .validate("dev.trakkin.fixture", &Version::new(1, 2, 3), "linux/arm64",)
            .is_err()
    );
    assert_eq!(
        metadata.compatibility(true),
        ProviderReleaseCompatibility::Compatible
    );
}

#[test]
fn a_release_names_the_platforms_and_protocol_versions_it_supports() {
    use ProviderReleaseCompatibility::{Compatible, IncompatibleProtocol, UnsupportedPlatform};

    let mut metadata: ProviderMetadata = serde_json::from_value(serde_json::json!({
        "schema": PROVIDER_SCHEMA,
        "id": "dev.trakkin.example",
        "version": "0.0.0",
        "platforms": ["linux/amd64"],
        "protocol": "1.0",
    }))
    .unwrap();
    assert_eq!(metadata.compatibility(false), UnsupportedPlatform);
    for (protocol, expected) in [
        ("1.0", Compatible),
        ("=1.0", Compatible),
        (">=1.0, <3.0", Compatible),
        ("1.1", IncompatibleProtocol),
        ("2.0", IncompatibleProtocol),
    ] {
        metadata.protocol = protocol.parse().unwrap();
        assert_eq!(metadata.compatibility(true), expected, "{protocol}");
    }
    assert_eq!(
        metadata
            .compatibility(true)
            .require_compatible()
            .unwrap_err()
            .code,
        ApplicationErrorCode::InvalidRequest
    );
}

#[test]
fn release_tags_form_a_multi_provider_catalog() {
    let releases = available_providers([
        "dev.trakkin.fixture_v1.0.0".to_owned(),
        "dev.trakkin.calendar_v2.0.0-beta.1".to_owned(),
        "dev.trakkin.fixture_v1.2.0".to_owned(),
        "latest".to_owned(),
    ]);
    assert_eq!(
        releases,
        vec![
            AvailableProviderSnapshot {
                provider_id: "dev.trakkin.calendar".to_owned(),
                versions: vec!["2.0.0-beta.1".to_owned()],
            },
            AvailableProviderSnapshot {
                provider_id: "dev.trakkin.fixture".to_owned(),
                versions: vec!["1.2.0".to_owned(), "1.0.0".to_owned()],
            },
        ]
    );
}
