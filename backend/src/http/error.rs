use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use trakkin_provider_sdk::Code;

use crate::{
    error::Error,
    storage::{catalog::CatalogError, connections::ConnectionPersistenceError},
};

#[derive(Serialize)]
pub(in crate::http) struct ErrorResponse {
    code: &'static str,
    message: String,
}

impl From<&Error> for ErrorResponse {
    fn from(error: &Error) -> Self {
        Self {
            code: error.code(),
            message: match error {
                Error::Connection(ConnectionPersistenceError::Database(_))
                | Error::Catalog(CatalogError::Database(_))
                | Error::Database(_) => "the database is not available".to_owned(),
                error => error.to_string(),
            },
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::ProviderNotFound(_)
            | Self::Connection(ConnectionPersistenceError::ConnectionNotFound)
            | Self::Catalog(CatalogError::SourceNotFound) => StatusCode::NOT_FOUND,
            Self::Connection(_) | Self::Catalog(CatalogError::Database(_)) | Self::Database(_) => {
                tracing::error!(error = %self, "request failed");
                StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::Provider(status) if status.code() == Code::NotFound => StatusCode::NOT_FOUND,
            Self::Catalog(CatalogError::NotScanned(_)) => StatusCode::CONFLICT,
            Self::InvalidRequest(_)
            | Self::Mappings(_)
            | Self::Catalog(CatalogError::Invalid(_)) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::ProviderStart(_) | Self::Provider(_) => StatusCode::BAD_GATEWAY,
        };
        (status, Json(ErrorResponse::from(&self))).into_response()
    }
}
