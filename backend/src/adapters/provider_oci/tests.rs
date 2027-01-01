use trakkin_provider_release::PROVIDER_SCHEMA;

use super::*;

#[test]
fn a_release_must_match_its_tag_platform_and_protocol() {
    use ProviderReleaseCompatibility::{Compatible, IncompatibleProtocol, UnsupportedPlatform};

    let mut metadata: ProviderMetadata = serde_json::from_value(serde_json::json!({
        "schema": PROVIDER_SCHEMA,
        "id": "dev.trakkin.example",
        "version": "1.2.3",
        "platforms": ["linux/amd64"],
        "protocol": "1.0",
    }))
    .unwrap();
    let version = Version::new(1, 2, 3);
    for (id, version, platform, valid) in [
        ("dev.trakkin.example", &version, "linux/amd64", true),
        ("dev.trakkin.example", &version, "linux/arm64", false),
        ("dev.trakkin.other", &version, "linux/amd64", false),
        (
            "dev.trakkin.example",
            &Version::new(1, 2, 4),
            "linux/amd64",
            false,
        ),
    ] {
        let result = metadata.validate_release(id, version, platform);
        assert_eq!(result.is_ok(), valid, "{id} {version} {platform}");
    }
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
    let refused = metadata.compatibility(true).require_compatible();
    assert_eq!(
        refused.unwrap_err().code,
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
