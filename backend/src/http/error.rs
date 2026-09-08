use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Serialize;
use trakkin_provider_sdk::{ClientError, FailureKind};
use utoipa::ToSchema;

use crate::{
    error::Error,
    storage::{
        catalog::CatalogError, connections::ConnectionPersistenceError,
        mappings::MappingStoreError, policies::PolicyStoreError, sync::SyncStoreError,
    },
};

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct ErrorResponse {
    code: &'static str,
    message: String,
    field_problems: Vec<FieldProblemResponse>,
}

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct FieldProblemResponse {
    path: String,
    code: String,
    message: String,
}

impl From<&Error> for ErrorResponse {
    fn from(error: &Error) -> Self {
        Self {
            code: error.code(),
            message: match error {
                Error::Connection(ConnectionPersistenceError::Database(_))
                | Error::Catalog(CatalogError::Database(_))
                | Error::MappingSource(MappingStoreError::Database(_))
                | Error::Policy(PolicyStoreError::Database(_))
                | Error::Sync(SyncStoreError::Database(_))
                | Error::Database(_) => "the database is not available".to_owned(),
                error => error.to_string(),
            },
            field_problems: match error {
                Error::Provider(ClientError::Provider(failure)) => failure
                    .field_problems
                    .iter()
                    .map(|problem| FieldProblemResponse {
                        path: problem.path.clone(),
                        code: problem.code.clone(),
                        message: problem.message.clone(),
                    })
                    .collect(),
                _ => Vec::new(),
            },
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match &self {
            Self::ProviderNotFound(_)
            | Self::Connection(ConnectionPersistenceError::ConnectionNotFound)
            | Self::Catalog(CatalogError::SourceNotFound | CatalogError::ItemNotFound)
            | Self::MappingSource(MappingStoreError::SourceNotFound)
            | Self::Policy(PolicyStoreError::PolicyNotFound)
            | Self::Sync(SyncStoreError::RunNotFound | SyncStoreError::WriteNotFound) => {
                StatusCode::NOT_FOUND
            }
            Self::Connection(_)
            | Self::Catalog(CatalogError::Database(_))
            | Self::MappingSource(MappingStoreError::Database(_))
            | Self::Policy(PolicyStoreError::Database(_))
            | Self::Sync(SyncStoreError::Database(_))
            | Self::Database(_) => {
                tracing::error!(error = %self, "request failed");
                StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::Provider(ClientError::Provider(failure))
                if failure.kind == FailureKind::InvalidInput =>
            {
                StatusCode::UNPROCESSABLE_ENTITY
            }
            Self::Catalog(CatalogError::NotScanned(_))
            | Self::MappingSource(MappingStoreError::SourceExists)
            | Self::Sync(SyncStoreError::RunInProgress | SyncStoreError::NotAwaitingReview) => {
                StatusCode::CONFLICT
            }
            Self::InvalidRequest(_)
            | Self::Mappings(_)
            | Self::Catalog(CatalogError::Invalid(_)) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::ProviderStart(_)
            | Self::InvalidProviderData(_)
            | Self::Provider(_)
            | Self::UncertainWrite(_) => StatusCode::BAD_GATEWAY,
        };
        (status, Json(ErrorResponse::from(&self))).into_response()
    }
}
