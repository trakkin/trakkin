use sqlx::{FromRow, PgPool, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    adapters::{oci::parse_repository_url, provider_oci::OciProviderSource},
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        AvailableProviderSnapshot, ChangeProviderSourceTrust, InspectProviderRelease,
        ProviderReleaseInspectionSnapshot, ProviderSourceSnapshot, RefreshProviderSource,
        RemoveProviderSource, TrustProviderSource,
    },
    services::providers::support::{
        ensure_supported_platform, host_platform, inspection_snapshot, parse_provider_version,
    },
};

#[derive(Clone)]
pub struct ProviderSources {
    pool: PgPool,
    registry: OciProviderSource,
}

#[derive(FromRow)]
struct SourceRow {
    id: Uuid,
    repository_url: String,
    available_providers: Json<Vec<AvailableProviderSnapshot>>,
    trusted_at: OffsetDateTime,
    revoked_at: Option<OffsetDateTime>,
    last_checked_at: Option<OffsetDateTime>,
    last_error: Option<String>,
}

impl SourceRow {
    fn snapshot(self) -> ProviderSourceSnapshot {
        ProviderSourceSnapshot {
            id: self.id,
            repository_url: self.repository_url,
            available_providers: self.available_providers.0,
            trusted_at: self.trusted_at,
            revoked_at: self.revoked_at,
            last_checked_at: self.last_checked_at,
            last_error: self.last_error,
        }
    }
}

impl ProviderSources {
    pub fn new(pool: PgPool) -> Self {
        Self {
            pool,
            registry: OciProviderSource::default(),
        }
    }

    pub async fn list(&self) -> Result<Vec<ProviderSourceSnapshot>, ApplicationError> {
        let rows = sqlx::query_as::<_, SourceRow>(
            "SELECT
    id, repository_url, available_providers, trusted_at, revoked_at,
    last_checked_at, last_error
FROM provider_sources
",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(internal_error)?;
        Ok(rows.into_iter().map(SourceRow::snapshot).collect())
    }

    async fn source(&self, source_id: Uuid) -> Result<ProviderSourceSnapshot, ApplicationError> {
        sqlx::query_as::<_, SourceRow>(
            "SELECT
    id, repository_url, available_providers, trusted_at, revoked_at,
    last_checked_at, last_error
FROM provider_sources
WHERE id = $1
",
        )
        .bind(source_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)?
        .map(SourceRow::snapshot)
        .ok_or_else(provider_source_not_found)
    }

    pub async fn change_trust(
        &self,
        command: ChangeProviderSourceTrust,
    ) -> Result<ProviderSourceSnapshot, ApplicationError> {
        sqlx::query_as::<_, SourceRow>(
            "UPDATE provider_sources SET
    revoked_at = CASE
        WHEN $2 THEN NULL ELSE coalesce(revoked_at, $3)
    END
WHERE id = $1
RETURNING
    id, repository_url, available_providers, trusted_at, revoked_at,
    last_checked_at, last_error
",
        )
        .bind(command.source_id)
        .bind(command.trusted)
        .bind(command.changed_at)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)?
        .map(SourceRow::snapshot)
        .ok_or_else(provider_source_not_found)
    }

    pub async fn trust(
        &self,
        command: TrustProviderSource,
    ) -> Result<ProviderSourceSnapshot, ApplicationError> {
        validate_source(&command)?;
        let row = sqlx::query_as::<_, SourceRow>(
            "INSERT INTO provider_sources (
    id, repository_url, trusted_at, last_checked_at, revoked_at
) VALUES ($1, $2, $3, $3, $4)
RETURNING
    id,
    repository_url,
    available_providers,
    trusted_at,
    revoked_at,
    last_checked_at,
    last_error
",
        )
        .bind(command.source_id)
        .bind(&command.repository_url)
        .bind(command.trusted_at)
        .bind((!command.trust_execution).then_some(command.trusted_at))
        .fetch_one(&self.pool)
        .await
        .map_err(|error| {
            if has_database_code(&error, "23505") {
                ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "This provider source has already been added.",
                )
            } else {
                internal_error(error)
            }
        })?;
        let mut snapshot = row.snapshot();
        match self.registry.list_releases(&snapshot).await {
            Ok(available) => {
                sqlx::query(
                    "UPDATE provider_sources SET available_providers = $2 WHERE id = $1
",
                )
                .bind(command.source_id)
                .bind(Json(&available))
                .execute(&self.pool)
                .await
                .map_err(internal_error)?;
                snapshot.available_providers = available;
            }
            Err(error) => {
                sqlx::query(
                    "UPDATE provider_sources SET last_error = $2 WHERE id = $1
",
                )
                .bind(command.source_id)
                .bind(&error.message)
                .execute(&self.pool)
                .await
                .map_err(internal_error)?;
                snapshot.last_error = Some(error.message);
            }
        }
        tracing::info!(
            provider.source.id = %snapshot.id,
            available_provider_count = snapshot.available_providers.len(),
            execution_trusted = snapshot.revoked_at.is_none(),
            "provider source added"
        );
        Ok(snapshot)
    }

    pub async fn remove(&self, command: RemoveProviderSource) -> Result<(), ApplicationError> {
        let deleted = sqlx::query_scalar::<_, Uuid>(
            "DELETE FROM provider_sources
WHERE id = $1
RETURNING id
",
        )
        .bind(command.source_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)?;
        if deleted.is_none() {
            return Err(provider_source_not_found());
        }
        tracing::info!(provider.source.id = %command.source_id, "provider source removed");
        Ok(())
    }

    pub async fn refresh(
        &self,
        command: RefreshProviderSource,
    ) -> Result<ProviderSourceSnapshot, ApplicationError> {
        let source = self.source(command.source_id).await?;
        let available_providers = match self.registry.list_releases(&source).await {
            Ok(available_providers) => available_providers,
            Err(error) => {
                sqlx::query(
                    "UPDATE provider_sources
SET last_checked_at = $2, last_error = $3
WHERE id = $1
",
                )
                .bind(command.source_id)
                .bind(command.checked_at)
                .bind(&error.message)
                .execute(&self.pool)
                .await
                .map_err(internal_error)?;
                return Err(error);
            }
        };
        let source = sqlx::query_as::<_, SourceRow>(
            "UPDATE provider_sources SET
    available_providers = $2, last_checked_at = $3, last_error = NULL
WHERE id = $1
RETURNING
    id, repository_url, available_providers, trusted_at, revoked_at,
    last_checked_at, last_error
",
        )
        .bind(command.source_id)
        .bind(Json(&available_providers))
        .bind(command.checked_at)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)?
        .map(SourceRow::snapshot)
        .ok_or_else(provider_source_not_found)?;
        tracing::info!(
            provider.source.id = %source.id,
            available_provider_count = source.available_providers.len(),
            "provider source refreshed"
        );
        Ok(source)
    }

    pub async fn inspect(
        &self,
        command: InspectProviderRelease,
    ) -> Result<ProviderReleaseInspectionSnapshot, ApplicationError> {
        let version = parse_provider_version(&command.version)?;
        let platform = host_platform();
        ensure_supported_platform(&platform)?;
        let source = self.source(command.source_id).await?;
        let inspection = self
            .registry
            .inspect(&source, &command.provider_id, &version, &platform)
            .await?;
        inspection_snapshot(inspection, platform)
    }
}

fn validate_source(command: &TrustProviderSource) -> Result<(), ApplicationError> {
    if command.source_id.is_nil() || parse_repository_url(&command.repository_url).is_err() {
        return Err(ApplicationError::field(
            ApplicationErrorCode::InvalidField,
            "provider source is invalid",
            "repositoryUrl",
            "invalid_provider_repository_url",
            "an OCI repository URL is required (HTTPS, or HTTP on loopback)",
        ));
    }
    Ok(())
}

fn has_database_code(error: &sqlx::Error, code: &str) -> bool {
    error
        .as_database_error()
        .and_then(sqlx::error::DatabaseError::code)
        .is_some_and(|candidate| candidate == code)
}

fn provider_source_not_found() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderNotFound,
        "provider source was not found",
    )
}

#[track_caller]
fn internal_error<E: std::fmt::Display>(_error: E) -> ApplicationError {
    tracing::error!(error.kind = std::any::type_name::<E>(), location = %std::panic::Location::caller(), "provider source operation failed");
    ApplicationError::internal("provider sources failed")
}
