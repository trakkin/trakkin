use thiserror::Error;

use crate::error::{ApplicationError, ApplicationErrorCode, IntoApplicationError};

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
