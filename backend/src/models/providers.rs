use std::{future::Future, path::PathBuf, pin::Pin, sync::Arc};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use time::OffsetDateTime;
use trakkin_provider_release::valid_provider_key;
use uuid::Uuid;

#[derive(Deserialize)]
pub(crate) struct ProviderDisplay {
    pub name: Option<String>,
    pub description: Option<String>,
    pub release_notes: Option<String>,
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, sqlx::FromRow)]
pub struct ProviderDeployment {
    pub artifact_id: Uuid,
    pub generation: i64,
}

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

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize, sqlx::Type)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
pub enum ProviderUpdatePolicy {
    #[default]
    Manual,
    Automatic,
    Pinned,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableProviderSnapshot {
    pub provider_id: String,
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
pub struct ProviderSourceChecks {
    pub enabled: bool,
    pub interval_minutes: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderSourceSnapshot {
    pub id: Uuid,
    pub checks: ProviderSourceChecks,
    pub repository_url: String,
    pub publisher: Option<ProviderPublisher>,
    pub available_providers: Vec<AvailableProviderSnapshot>,
    pub trusted_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    pub last_checked_at: Option<OffsetDateTime>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderUpdateSnapshot {
    pub version: String,
    pub index_digest: String,
    pub discovered_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderSnapshot {
    pub publisher: Option<String>,
    pub provider_id: String,
    pub source_id: Uuid,
    pub name: Option<String>,
    pub description: Option<String>,
    pub version: String,
    pub platform: String,
    pub index_digest: String,
    pub binary_digest: String,
    pub update_policy: ProviderUpdatePolicy,
    pub available_update: Option<ProviderUpdateSnapshot>,
    pub last_update_error: Option<String>,
    pub installed_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderReleaseCompatibility {
    Compatible,
    UnsupportedPlatform,
    IncompatibleProtocol,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ProviderMaintainerSnapshot {
    pub name: String,
    pub email: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderReleaseInspectionSnapshot {
    pub publisher: Option<String>,
    pub verification_error: Option<String>,
    pub provider_id: String,
    pub version: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub repository_url: Option<String>,
    pub homepage_url: Option<String>,
    pub documentation_url: Option<String>,
    pub release_notes_url: Option<String>,
    pub license: Option<String>,
    pub maintainer: Option<ProviderMaintainerSnapshot>,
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
    pub checks: ProviderSourceChecks,
    pub trust_execution: bool,
    pub publisher: Option<ProviderPublisher>,
    pub source_id: Uuid,
    pub repository_url: String,
    pub trusted_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangeProviderSourceTrust {
    pub source_id: Uuid,
    pub trusted: bool,
    pub changed_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangeProviderSourceChecks {
    pub source_id: Uuid,
    pub checks: ProviderSourceChecks,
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
    pub installed_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpdateProvider {
    pub provider_id: String,
    pub artifact_id: Uuid,
    pub version: String,
    pub index_digest: String,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RollbackProvider {
    pub provider_id: String,
    pub retained_artifact_id: Uuid,
    pub new_artifact_id: Uuid,
    pub expected_generation: i64,
    pub recovery_reason: Option<String>,
    pub selected_at: OffsetDateTime,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RetainedProviderInstallationSnapshot {
    pub artifact_id: Uuid,
    pub version: String,
    pub index_digest: String,
    pub binary_digest: String,
    pub platform: Option<String>,
    pub active: bool,
    pub verified: bool,
    pub compatible: bool,
}

#[derive(Clone, Debug, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct ProviderActivationSnapshot {
    pub generation: i64,
    pub previous_artifact_id: Option<Uuid>,
    pub artifact_id: Uuid,
    pub selection_kind: String,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderHistorySnapshot {
    pub provider_id: String,
    pub artifact_id: Uuid,
    pub generation: i64,
    pub installations: Vec<RetainedProviderInstallationSnapshot>,
    pub activations: Vec<ProviderActivationSnapshot>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChangeProviderUpdatePolicy {
    pub provider_id: String,
    pub update_policy: ProviderUpdatePolicy,
    pub updated_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoveProvider {
    pub provider_id: String,
}

pub trait ProviderRegistryApi: Send + Sync {
    fn provider_history(
        &self,
        provider_id: String,
    ) -> ProviderApiFuture<'_, ProviderHistorySnapshot>;

    fn rollback_provider(
        &self,
        command: RollbackProvider,
    ) -> ProviderApiFuture<'_, ProviderSnapshot>;

    fn ensure_provider_installed(&self, provider_id: &str) -> ProviderApiFuture<'_, ()>;

    fn list_provider_sources(&self) -> ProviderApiFuture<'_, Vec<ProviderSourceSnapshot>>;

    fn trust_provider_source(
        &self,
        command: TrustProviderSource,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot>;

    fn change_provider_source_trust(
        &self,
        command: ChangeProviderSourceTrust,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot>;

    fn change_provider_source_checks(
        &self,
        command: ChangeProviderSourceChecks,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot>;

    fn refresh_provider_source(
        &self,
        command: RefreshProviderSource,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot>;

    fn remove_provider_source(&self, command: RemoveProviderSource) -> ProviderApiFuture<'_, ()>;

    fn inspect_provider_release(
        &self,
        command: InspectProviderRelease,
    ) -> ProviderApiFuture<'_, ProviderReleaseInspectionSnapshot>;

    fn list_providers(&self) -> ProviderApiFuture<'_, Vec<ProviderSnapshot>>;

    fn install_provider(&self, command: InstallProvider)
    -> ProviderApiFuture<'_, ProviderSnapshot>;

    fn update_provider(&self, command: UpdateProvider) -> ProviderApiFuture<'_, ProviderSnapshot>;

    fn change_provider_update_policy(
        &self,
        command: ChangeProviderUpdatePolicy,
    ) -> ProviderApiFuture<'_, ProviderSnapshot>;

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
        if source_id.is_nil()
            || source_id.to_string() != source
            || !valid_provider_key(published_id)
        {
            return Err(ProviderIdentityError);
        }
        Ok(Self {
            source_id,
            published_id: published_id.into(),
        })
    }
}

impl Default for ProviderSourceChecks {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_minutes: 360,
        }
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
