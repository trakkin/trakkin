use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    error::ApplicationError,
    http::dto::timestamp,
    models::providers::{self, ProviderSourceSnapshot},
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A provider advertised by a registry. Listing a version does not verify its platform support."
)]
pub(crate) struct AvailableProviderSnapshot {
    pub provider_id: String,
    #[doc = "Semantic versions, newest first."]
    pub versions: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "Grant or revoke permission to run binaries from an existing registry.")]
pub struct ChangeProviderSourceTrustRequest {
    pub trusted: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(description = "An OCI repository to add to the instance.")]
pub struct TrustProviderSourceRequest {
    #[serde(default)]
    #[doc = "Grant permission to execute programs from this repository. Defaults to false."]
    pub trust_execution: bool,
    #[doc = "Repository URL without a tag or digest. Use HTTPS except for a loopback registry."]
    pub repository_url: String,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "An OCI repository and the release list from its last check.")]
pub struct ProviderSourceResponse {
    pub id: Uuid,
    pub repository_url: String,
    pub available_providers: Vec<AvailableProviderSnapshot>,
    pub trusted_at: String,
    #[doc = "When permission to run code from this source was revoked. Null while execution is trusted."]
    pub revoked_at: Option<String>,
    pub last_checked_at: Option<String>,
    #[doc = "The last registry check error. Cached versions may still be listed."]
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A provider found in the provider folder.")]
pub struct ProviderResponse {
    #[doc = "Name of the executable without its `trakkin-provider-` prefix."]
    pub provider_id: String,
}

impl From<providers::AvailableProviderSnapshot> for AvailableProviderSnapshot {
    fn from(source: providers::AvailableProviderSnapshot) -> Self {
        Self {
            provider_id: source.provider_id,
            versions: source.versions,
        }
    }
}

impl ProviderSourceResponse {
    pub fn from_snapshot(snapshot: ProviderSourceSnapshot) -> Result<Self, ApplicationError> {
        Ok(Self {
            id: snapshot.id,
            repository_url: snapshot.repository_url,
            available_providers: snapshot
                .available_providers
                .into_iter()
                .map(Into::into)
                .collect(),
            trusted_at: timestamp(snapshot.trusted_at)?,
            revoked_at: snapshot.revoked_at.map(timestamp).transpose()?,
            last_checked_at: snapshot.last_checked_at.map(timestamp).transpose()?,
            last_error: snapshot.last_error,
        })
    }
}
