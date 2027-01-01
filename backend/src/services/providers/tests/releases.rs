use crate::services::providers::*;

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
