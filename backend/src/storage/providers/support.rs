use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::ProviderLaunchError,
};

pub(super) fn host_platform() -> String {
    let architecture = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    };
    format!("{}/{architecture}", std::env::consts::OS)
}

pub(super) fn has_database_code(error: &sqlx::Error, code: &str) -> bool {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .is_some_and(|candidate| candidate == code)
}

pub(super) fn provider_source_not_found() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderSourceNotFound,
        "The provider source was not found.",
    )
}

pub(super) fn provider_not_found() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderNotFound,
        "This provider is not installed.",
    )
}

pub(super) fn invalid_artifact(
    provider_id: &str,
    reason: impl Into<String>,
) -> ProviderLaunchError {
    ProviderLaunchError::InvalidInstallation {
        provider_id: provider_id.to_owned(),
        reason: reason.into(),
    }
}

#[track_caller]
pub(crate) fn internal_error(error: impl std::fmt::Display) -> ApplicationError {
    tracing::error!(
        %error,
        location = %std::panic::Location::caller(),
        "provider registry operation failed"
    );
    ApplicationError::internal("Trakkin couldn't complete the provider registry operation.")
}
