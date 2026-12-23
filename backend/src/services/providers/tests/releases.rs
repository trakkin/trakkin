use crate::services::providers::*;

#[test]
fn oci_sources_require_a_repository_path_and_secure_transport() {
    let command = |repository_url: &str| TrustProviderSource {
        checks: Default::default(),
        trust_execution: true,
        publisher: None,
        source_id: Uuid::from_u128(1),
        repository_url: repository_url.to_owned(),
        trusted_at: OffsetDateTime::UNIX_EPOCH,
    };

    validate_source(&command("http://127.0.0.1:5000/providers")).unwrap();
    assert!(validate_source(&command("http://publisher.example/providers")).is_err());
    assert!(validate_source(&command("https://registry.example/")).is_err());
    assert!(validate_source(&command("https://registry.example/providers/")).is_err());
    assert!(
        validate_source(&TrustProviderSource {
            source_id: Uuid::nil(),
            ..command("https://registry.example/providers")
        })
        .is_err()
    );
    validate_source(&command("https://registry.example/providers")).expect("HTTPS source is valid");
    let error = validate_source(&command("registry.example/trakkin/providers"))
        .expect_err("source without a protocol is rejected");
    assert_eq!(error.code, ApplicationErrorCode::InvalidField);
    assert_eq!(error.field_problems[0].path, "repositoryUrl");
}

#[test]
fn stable_installations_ignore_prerelease_updates() {
    let releases = [AvailableProviderSnapshot {
        provider_id: "dev.trakkin.fixture".to_owned(),
        versions: vec!["1.1.0-beta.1".to_owned(), "1.0.1".to_owned()],
    }];
    assert_eq!(
        latest_release(&releases, "dev.trakkin.fixture", &Version::new(1, 0, 0)),
        Some(Version::new(1, 0, 1))
    );
}
