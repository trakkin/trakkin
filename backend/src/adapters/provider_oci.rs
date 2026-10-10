use std::collections::{BTreeMap, BTreeSet};

use semver::Version;
use trakkin_provider_release::parse_release_tag;

use crate::{
    adapters::oci::{OciTransport, ParsedRepository},
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{AvailableProviderSnapshot, ProviderSourceSnapshot},
};

const MAXIMUM_TAGS: usize = 100_000;

#[derive(Clone, Default)]
pub(crate) struct OciProviderSource {
    transport: OciTransport,
}

impl OciProviderSource {
    pub(crate) async fn list_releases(
        &self,
        source: &ProviderSourceSnapshot,
    ) -> Result<Vec<AvailableProviderSnapshot>, ApplicationError> {
        let repository = parse_repository_url(&source.repository_url)?;
        let tags = self
            .transport
            .list_tags(&repository, MAXIMUM_TAGS)
            .await
            .map_err(provider_source_error)?;
        Ok(available_providers(tags))
    }
}

#[cfg(test)]
fn valid_repository_url(value: &str) -> bool {
    parse_repository_url(value).is_ok()
}

fn parse_repository_url(value: &str) -> Result<ParsedRepository, ApplicationError> {
    crate::adapters::oci::parse_repository_url(value).map_err(invalid_provider)
}

fn available_providers(tags: impl IntoIterator<Item = String>) -> Vec<AvailableProviderSnapshot> {
    let mut releases = BTreeMap::<String, BTreeSet<Version>>::new();
    for tag in tags {
        if let Some((provider_id, version)) = parse_release_tag(&tag) {
            releases.entry(provider_id).or_default().insert(version);
        }
    }
    releases
        .into_iter()
        .map(|(provider_id, versions)| AvailableProviderSnapshot {
            provider_id,
            versions: versions
                .into_iter()
                .rev()
                .map(|version| version.to_string())
                .collect(),
        })
        .collect()
}

fn provider_source_error(message: String) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::ProviderUnavailable, message)
}

fn invalid_provider(error: impl std::fmt::Display) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidProviderData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repository_urls_include_the_registry_protocol() {
        assert!(valid_repository_url(
            "https://registry.example/trakkin/providers"
        ));
        assert!(valid_repository_url(
            "http://127.0.0.1:5000/trakkin-dev/providers"
        ));
        assert!(valid_repository_url(
            "http://localhost:5000/trakkin-dev/providers"
        ));
        assert!(!valid_repository_url(
            "http://registry.example/trakkin/providers"
        ));
        assert!(!valid_repository_url("registry.example/trakkin/providers"));
        assert!(!valid_repository_url(
            "ftp://registry.example/trakkin/providers"
        ));
        assert!(!valid_repository_url(
            "https://registry.example/trakkin/providers:latest"
        ));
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
}
