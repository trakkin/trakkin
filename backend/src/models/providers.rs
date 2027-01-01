use std::{future::Future, path::PathBuf, pin::Pin, sync::Arc};

use serde::{Deserialize, Serialize, de::IgnoredAny};
use thiserror::Error;
use time::OffsetDateTime;
use trakkin_provider_release::valid_provider_id;
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Deserialize)]
pub(crate) struct ProviderDisplay {
    pub name: Option<String>,
    pub description: Option<String>,
    pub release_notes: Option<String>,
    pub icon: Option<IgnoredAny>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderIdentity {
    pub source_id: Uuid,
    pub published_id: String,
}

#[derive(Debug, Error)]
#[error("source-qualified provider identity is invalid")]
pub struct ProviderIdentityError;

pub type ProviderFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, ProviderLaunchError>> + Send + 'a>>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderLaunchTarget {
    pub provider_id: String,
    pub published_id: String,
    pub version: String,
    pub artifact_id: Uuid,
    pub executable: PathBuf,
    pub working_directory: PathBuf,
}

pub trait ProviderLaunchResolver: Clone + Send + Sync {
    fn resolve_provider(&self, provider_id: &str) -> ProviderFuture<'_, ProviderLaunchTarget>;
}

pub type ProviderApiFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, crate::error::ApplicationError>> + Send + 'a>>;

#[derive(
    Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, sqlx::Type, ToSchema,
)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[schema(
    description = "`manual` requires an explicit update. `automatic` can install verified newer versions. `pinned` prevents any release change."
)]
pub enum ProviderUpdatePolicy {
    #[default]
    Manual,
    Automatic,
    Pinned,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A provider advertised by a registry. Listing a version does not verify its signature or platform support."
)]
pub struct AvailableProvider {
    /// Provider ID in the form `<source UUID>/<published ID>`.
    pub provider_id: String,
    /// Semantic versions, newest first.
    pub versions: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "method", rename_all = "camelCase", deny_unknown_fields)]
pub enum ProviderPublisher {
    Keyless {
        issuer: String,
        identities: Vec<String>,
    },
    PublicKey {
        pem: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderSource {
    pub id: Uuid,
    pub interval_minutes: Option<i32>,
    pub repository_url: String,
    pub publisher: Option<ProviderPublisher>,
    pub available_providers: Vec<AvailableProvider>,
    pub trusted_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    pub last_checked_at: Option<OffsetDateTime>,
    pub next_check_at: Option<OffsetDateTime>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderUpdate {
    pub version: String,
    pub index_digest: String,
    pub discovered_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "The release that was active before the current one. Trakkin keeps a copy, so switching back to it works while the registry is offline."
)]
pub struct PreviousProviderRelease {
    pub version: String,
    pub index_digest: String,
    /// Whether this version of Trakkin can still run the release.
    pub compatible: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Provider {
    pub publisher: Option<String>,
    pub provider_id: String,
    pub source_id: Uuid,
    pub name: Option<String>,
    pub icon: bool,
    pub description: Option<String>,
    pub version: String,
    pub platform: String,
    pub index_digest: String,
    pub binary_digest: String,
    pub update_policy: ProviderUpdatePolicy,
    pub available_update: Option<ProviderUpdate>,
    pub previous_release: Option<PreviousProviderRelease>,
    pub last_update_error: Option<String>,
    pub installed_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, sqlx::FromRow)]
pub struct ProviderInstallation {
    pub version: String,
    pub index_digest: String,
    pub publisher: Option<String>,
    pub automatic: bool,
    pub installed_at: OffsetDateTime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "Whether the release offers an artifact for this host and supports its provider protocol. Signature verification is reported separately."
)]
pub enum ProviderReleaseCompatibility {
    Compatible,
    UnsupportedPlatform,
    IncompatibleProtocol,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[schema(
    description = "Contact details supplied by the provider author. They do not establish who signed the release."
)]
pub struct ProviderMaintainer {
    pub name: String,
    pub email: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderReleaseInspection {
    pub publisher: Option<String>,
    pub verification_error: Option<String>,
    pub provider_id: String,
    pub version: String,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub description: Option<String>,
    pub repository_url: Option<String>,
    pub homepage_url: Option<String>,
    pub documentation_url: Option<String>,
    pub release_notes_url: Option<String>,
    pub license: Option<String>,
    pub maintainer: Option<ProviderMaintainer>,
    pub distributor: Option<String>,
    pub published_at: Option<OffsetDateTime>,
    pub revision: Option<String>,
    pub platforms: Vec<String>,
    pub protocol: String,
    pub compatibility: ProviderReleaseCompatibility,
    pub platform: String,
    pub index_digest: String,
    pub manifest_digest: Option<String>,
    pub metadata_digest: Option<String>,
    pub binary_digest: Option<String>,
    pub binary_size: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrustProviderSource {
    pub interval_minutes: Option<i32>,
    pub trust_execution: bool,
    pub publisher: Option<ProviderPublisher>,
    pub source_id: Uuid,
    pub repository_url: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangeProviderSourceTrust {
    pub source_id: Uuid,
    pub trusted: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangeProviderSourceChecks {
    pub source_id: Uuid,
    pub interval_minutes: Option<i32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RefreshProviderSource {
    pub source_id: Uuid,
    pub checked_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoveProviderSource {
    pub source_id: Uuid,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InspectProviderRelease {
    pub source_id: Uuid,
    pub provider_id: String,
    pub version: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InstallProvider {
    pub artifact_id: Uuid,
    pub source_id: Uuid,
    pub provider_id: String,
    pub version: String,
    pub index_digest: String,
    pub update_policy: ProviderUpdatePolicy,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangeProviderRelease {
    pub provider_id: String,
    pub artifact_id: Uuid,
    pub version: String,
    pub index_digest: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangeProviderUpdatePolicy {
    pub provider_id: String,
    pub update_policy: ProviderUpdatePolicy,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoveProvider {
    pub provider_id: String,
}

pub trait ProviderRegistryApi: Send + Sync {
    fn provider_history(
        &self,
        provider_id: String,
    ) -> ProviderApiFuture<'_, Vec<ProviderInstallation>>;

    fn ensure_provider_installed(&self, provider_id: &str) -> ProviderApiFuture<'_, ()>;

    fn list_provider_sources(&self) -> ProviderApiFuture<'_, Vec<ProviderSource>>;

    fn trust_provider_source(
        &self,
        command: TrustProviderSource,
    ) -> ProviderApiFuture<'_, ProviderSource>;

    fn change_provider_source_trust(
        &self,
        command: ChangeProviderSourceTrust,
    ) -> ProviderApiFuture<'_, ProviderSource>;

    fn change_provider_source_checks(
        &self,
        command: ChangeProviderSourceChecks,
    ) -> ProviderApiFuture<'_, ProviderSource>;

    fn refresh_provider_source(
        &self,
        command: RefreshProviderSource,
    ) -> ProviderApiFuture<'_, ProviderSource>;

    fn remove_provider_source(&self, command: RemoveProviderSource) -> ProviderApiFuture<'_, ()>;

    fn inspect_provider_release(
        &self,
        command: InspectProviderRelease,
    ) -> ProviderApiFuture<'_, ProviderReleaseInspection>;

    fn list_providers(&self) -> ProviderApiFuture<'_, Vec<Provider>>;

    fn install_provider(&self, command: InstallProvider) -> ProviderApiFuture<'_, Provider>;

    fn change_provider_release(
        &self,
        command: ChangeProviderRelease,
    ) -> ProviderApiFuture<'_, Provider>;

    fn change_provider_update_policy(
        &self,
        command: ChangeProviderUpdatePolicy,
    ) -> ProviderApiFuture<'_, Provider>;

    fn remove_provider(&self, command: RemoveProvider) -> ProviderApiFuture<'_, ()>;
}

pub type SharedProviderRegistry = Arc<dyn ProviderRegistryApi>;

#[derive(Debug, Error)]
pub enum ProviderLaunchError {
    #[error("provider {0} is not installed")]
    NotInstalled(String),
    #[error("provider {provider_id} installation is invalid: {reason}")]
    InvalidInstallation { provider_id: String, reason: String },
    #[error("provider registry failed: {0}")]
    Registry(String),
    #[error("provider storage failed: {0}")]
    Storage(#[from] std::io::Error),
}

impl ProviderPublisher {
    pub(crate) const OFFICIAL_SOURCE: Uuid = uuid::uuid!("714f3570-8870-4c39-a621-27fb1307b610");

    const OFFICIAL_IDENTITY: &str = "https://github.com/trakkin/trakkin-providers/.github/workflows/publish.yaml@refs/heads/main";

    pub(crate) fn official(id: Uuid) -> Option<Self> {
        (id == Self::OFFICIAL_SOURCE).then(|| Self::Keyless {
            issuer: "https://token.actions.githubusercontent.com".into(),
            identities: vec![Self::OFFICIAL_IDENTITY.into()],
        })
    }
}

impl ProviderIdentity {
    pub fn qualified(&self) -> String {
        format!("{}/{}", self.source_id, self.published_id)
    }

    pub(crate) fn parse_for_source(
        value: &str,
        source_id: Uuid,
    ) -> Result<Self, ProviderIdentityError> {
        let identity = Self::parse(value)?;
        if identity.source_id != source_id {
            return Err(ProviderIdentityError);
        }
        Ok(identity)
    }

    pub fn parse(value: &str) -> Result<Self, ProviderIdentityError> {
        let (source, published_id) = value.split_once('/').ok_or(ProviderIdentityError)?;
        let source_id = Uuid::parse_str(source).map_err(|_| ProviderIdentityError)?;
        if source_id.is_nil() || source_id.to_string() != source || !valid_provider_id(published_id)
        {
            return Err(ProviderIdentityError);
        }
        Ok(Self {
            source_id,
            published_id: published_id.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_identity_requires_a_canonical_source_and_valid_published_id() {
        let source_id = Uuid::from_u128(1);
        let qualified = format!("{source_id}/dev.example.provider");
        let identity = ProviderIdentity::parse(&qualified).unwrap();
        assert_eq!(identity.source_id, source_id);
        assert_eq!(identity.published_id, "dev.example.provider");
        assert_eq!(identity.qualified(), qualified);
        assert_eq!(
            ProviderIdentity::parse_for_source(&qualified, source_id).unwrap(),
            identity
        );
        assert!(ProviderIdentity::parse_for_source(&qualified, Uuid::from_u128(2)).is_err());
        for invalid in [
            "00000000-0000-0000-0000-000000000000/provider".to_owned(),
            "00000000000000000000000000000001/provider".to_owned(),
            "00000000-0000-0000-0000-00000000000A/provider".to_owned(),
            format!("{source_id}/"),
            format!("{source_id}/../provider"),
            format!("{source_id}/Uppercase"),
            format!("{source_id}/-provider"),
            format!("{source_id}/dev..provider"),
            format!("{source_id}/dev_provider"),
            format!("{source_id}/{}", "a".repeat(257)),
        ] {
            assert!(ProviderIdentity::parse(&invalid).is_err(), "{invalid}");
        }
    }
}
