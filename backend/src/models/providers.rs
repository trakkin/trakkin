use serde::{Deserialize, Serialize};
use thiserror::Error;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::error::{ApplicationError, ApplicationErrorCode, IntoApplicationError};

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableProviderSnapshot {
    pub provider_id: String,
    pub versions: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderSourceSnapshot {
    pub id: Uuid,
    pub repository_url: String,
    pub available_providers: Vec<AvailableProviderSnapshot>,
    pub trusted_at: OffsetDateTime,
    pub revoked_at: Option<OffsetDateTime>,
    pub last_checked_at: Option<OffsetDateTime>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TrustProviderSource {
    pub trust_execution: bool,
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
pub struct RefreshProviderSource {
    pub source_id: Uuid,
    pub checked_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoveProviderSource {
    pub source_id: Uuid,
}

#[derive(Debug, Error)]
pub enum ProviderLaunchError {
    #[error("provider {0} is not installed")]
    NotInstalled(String),
    #[error("provider storage failed: {0}")]
    Storage(#[from] std::io::Error),
}

impl IntoApplicationError for ProviderLaunchError {
    fn into_application_error(self) -> ApplicationError {
        let code = match self {
            Self::NotInstalled(_) => ApplicationErrorCode::ProviderNotFound,
            Self::Storage(_) => ApplicationErrorCode::Internal,
        };
        ApplicationError::new(code, self.to_string())
    }
}
