use sqlx::{FromRow, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    ProviderStore,
    support::{has_database_code, provider_source_not_found},
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        AvailableProvider, ChangeProviderRelease, ChangeProviderSourceChecks,
        ChangeProviderSourceTrust, ProviderPublisher, ProviderSource, ProviderUpdatePolicy,
        RefreshProviderSource, RemoveProviderSource, TrustProviderSource,
    },
};

const COLUMNS: &str = r#"
id, repository_url, publisher, available_providers, trusted_at, revoked_at,
restore_quarantined, check_interval_minutes, last_checked_at, next_check_at,
last_error
"#;

#[derive(Clone, FromRow)]
pub(crate) struct SourceRow {
    pub(crate) id: Uuid,
    repository_url: String,
    publisher: Option<Json<ProviderPublisher>>,
    available_providers: Json<Vec<AvailableProvider>>,
    trusted_at: OffsetDateTime,
    pub(crate) revoked_at: Option<OffsetDateTime>,
    pub(crate) restore_quarantined: bool,
    check_interval_minutes: Option<i32>,
    last_checked_at: Option<OffsetDateTime>,
    pub(crate) next_check_at: Option<OffsetDateTime>,
    last_error: Option<String>,
}

#[derive(FromRow)]
pub(crate) struct DiscoveryRow {
    pub(crate) provider_id: String,
    pub(crate) artifact_id: Uuid,
    pub(crate) version: String,
    pub(crate) index_digest: String,
    pub(crate) update_policy: ProviderUpdatePolicy,
}

pub(crate) struct UpdateCandidate {
    pub(crate) provider: DiscoveryRow,
    pub(crate) release: Option<(String, String)>,
}

impl SourceRow {
    pub(crate) fn snapshot(self) -> ProviderSource {
        ProviderSource {
            id: self.id,
            interval_minutes: self.check_interval_minutes,
            repository_url: self.repository_url,
            publisher: ProviderPublisher::official(self.id).or_else(|| self.publisher.map(|p| p.0)),
            available_providers: self.available_providers.0,
            trusted_at: self.trusted_at,
            revoked_at: self.revoked_at,
            last_checked_at: self.last_checked_at,
            next_check_at: self.next_check_at,
            last_error: self.last_error,
        }
    }

    pub(crate) fn trusted_snapshot(self) -> Result<ProviderSource, ApplicationError> {
        if self.restore_quarantined {
            return Err(provider_source_restore_required());
        }
        if self.revoked_at.is_some() {
            return Err(provider_source_revoked());
        }
        Ok(self.snapshot())
    }
}

impl ProviderStore {
    /// Advancing the schedule here lets other workers claim a different source
    /// without holding a database lock during a registry request.
    pub(crate) async fn claim_due_source(
        &self,
        now: OffsetDateTime,
    ) -> Result<Option<Uuid>, ApplicationError> {
        sqlx::query_scalar(
            r#"
WITH due AS (
    SELECT id FROM provider_sources
    WHERE next_check_at <= $1
    ORDER BY next_check_at, id
    LIMIT 1 FOR UPDATE SKIP LOCKED
)

UPDATE provider_sources SET last_checked_at = $1
WHERE id = (SELECT id FROM due) RETURNING id
"#,
        )
        .bind(now)
        .fetch_optional(&self.pool)
        .await
        .map_err(Into::into)
    }

    pub(crate) async fn sources(&self) -> Result<Vec<ProviderSource>, ApplicationError> {
        let rows =
            sqlx::query_as::<_, SourceRow>(&format!("SELECT {COLUMNS} FROM provider_sources"))
                .fetch_all(&self.pool)
                .await?;
        Ok(rows.into_iter().map(SourceRow::snapshot).collect())
    }

    pub(crate) async fn source(&self, source_id: Uuid) -> Result<ProviderSource, ApplicationError> {
        self.listed_source(source_id).await?.trusted_snapshot()
    }

    pub(crate) async fn listed_source(
        &self,
        source_id: Uuid,
    ) -> Result<SourceRow, ApplicationError> {
        sqlx::query_as::<_, SourceRow>(&format!(
            r#"
SELECT {COLUMNS} FROM provider_sources
WHERE id = $1
"#
        ))
        .bind(source_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(provider_source_not_found)
    }

    pub(crate) async fn change_source_trust(
        &self,
        command: ChangeProviderSourceTrust,
    ) -> Result<ProviderSource, ApplicationError> {
        sqlx::query_as::<_, SourceRow>(&format!(
            r#"
UPDATE provider_sources SET
    revoked_at = CASE
        WHEN $2 THEN NULL ELSE coalesce(revoked_at, $3)
    END
WHERE id = $1
RETURNING {COLUMNS}
"#
        ))
        .bind(command.source_id)
        .bind(command.trusted)
        .bind(command.changed_at)
        .fetch_optional(&self.pool)
        .await?
        .map(SourceRow::snapshot)
        .ok_or_else(provider_source_not_found)
    }

    pub(crate) async fn change_source_checks(
        &self,
        command: ChangeProviderSourceChecks,
    ) -> Result<ProviderSource, ApplicationError> {
        validate_interval(command.interval_minutes)?;
        sqlx::query_as::<_, SourceRow>(&format!(
            r#"
UPDATE provider_sources SET check_interval_minutes = $2
WHERE id = $1
RETURNING {COLUMNS}
"#
        ))
        .bind(command.source_id)
        .bind(command.interval_minutes)
        .fetch_optional(&self.pool)
        .await?
        .map(SourceRow::snapshot)
        .ok_or_else(provider_source_not_found)
    }

    pub(crate) async fn create_source(
        &self,
        command: TrustProviderSource,
    ) -> Result<ProviderSource, ApplicationError> {
        validate_interval(command.interval_minutes)?;
        let row = sqlx::query_as::<_, SourceRow>(&format!(
            r#"
INSERT INTO provider_sources (
    id, repository_url, publisher, trusted_at, last_checked_at, revoked_at,
    check_interval_minutes
) VALUES ($1, $2, $3, $4, $4, $5, $6)
RETURNING {COLUMNS}
"#
        ))
        .bind(command.source_id)
        .bind(&command.repository_url)
        .bind(command.publisher.map(Json))
        .bind(command.trusted_at)
        .bind((!command.trust_execution).then_some(command.trusted_at))
        .bind(command.interval_minutes)
        .fetch_one(&self.pool)
        .await
        .map_err(|error| {
            if has_database_code(&error, "23505") {
                ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "This provider source has already been added.",
                )
            } else {
                ApplicationError::from(error)
            }
        })?;
        Ok(row.snapshot())
    }

    pub(crate) async fn save_listing(
        &self,
        source: &ProviderSource,
    ) -> Result<(), ApplicationError> {
        sqlx::query(
            "UPDATE provider_sources SET available_providers = $2, last_error = $3 WHERE id = $1",
        )
        .bind(source.id)
        .bind(Json(&source.available_providers))
        .bind(&source.last_error)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn delete_source(
        &self,
        command: RemoveProviderSource,
    ) -> Result<(), ApplicationError> {
        let deleted = sqlx::query_scalar::<_, Uuid>(
            r#"
DELETE FROM provider_sources
WHERE id = $1
RETURNING id
"#,
        )
        .bind(command.source_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| {
            if has_database_code(&error, "23001") || has_database_code(&error, "23503") {
                ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "An installed provider still uses this source.",
                )
            } else {
                ApplicationError::from(error)
            }
        })?;
        if deleted.is_none() {
            return Err(provider_source_not_found());
        }
        Ok(())
    }

    pub(crate) async fn record_source_error(
        &self,
        command: &RefreshProviderSource,
        message: &str,
    ) -> Result<(), ApplicationError> {
        sqlx::query(
            "UPDATE provider_sources SET last_checked_at = $2, last_error = $3 WHERE id = $1",
        )
        .bind(command.source_id)
        .bind(command.checked_at)
        .bind(message)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub(crate) async fn refresh_revoked(
        &self,
        command: &RefreshProviderSource,
        available_providers: &[AvailableProvider],
    ) -> Result<ProviderSource, ApplicationError> {
        let row = sqlx::query_as::<_, SourceRow>(&format!(
            r#"
UPDATE provider_sources SET
    available_providers = $2, last_checked_at = $3, last_error = NULL
WHERE id = $1 AND revoked_at IS NOT NULL AND NOT restore_quarantined
RETURNING {COLUMNS}
"#
        ))
        .bind(command.source_id)
        .bind(Json(&available_providers))
        .bind(command.checked_at)
        .fetch_one(&self.pool)
        .await?;
        Ok(row.snapshot())
    }

    pub(crate) async fn discovery_candidates(
        &self,
        source_id: Uuid,
    ) -> Result<Vec<DiscoveryRow>, ApplicationError> {
        let providers = sqlx::query_as::<_, DiscoveryRow>(
            r#"
SELECT
    provider.provider_id, provider.artifact_id, provider.update_policy,
    installation.version, installation.index_digest
FROM providers provider
JOIN
    provider_installations installation
    ON installation.artifact_id = provider.artifact_id
WHERE provider.source_id = $1
"#,
        )
        .bind(source_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(providers)
    }

    pub(crate) async fn save_discovery(
        &self,
        command: &RefreshProviderSource,
        recover_restore: bool,
        available_providers: &[AvailableProvider],
        candidates: Vec<UpdateCandidate>,
    ) -> Result<(ProviderSource, Vec<ChangeProviderRelease>), ApplicationError> {
        let mut automatic = Vec::new();
        let mut tx = self.pool.begin().await?;
        for UpdateCandidate { provider, release } in candidates {
            let (version, digest) = release.map_or((None, None), |(version, digest)| {
                (Some(version), Some(digest))
            });
            let changed = sqlx::query(
                r#"
UPDATE providers SET
    available_discovered_at = CASE
        WHEN available_index_digest = $3 THEN available_discovered_at
        WHEN $3 IS NULL THEN NULL
        ELSE $4
    END,
    last_update_error = CASE
        WHEN available_index_digest = $3 THEN last_update_error ELSE NULL
    END,
    available_version = $2, available_index_digest = $3
WHERE provider_id = $1 AND artifact_id = $5
"#,
            )
            .bind(&provider.provider_id)
            .bind(&version)
            .bind(&digest)
            .bind(command.checked_at)
            .bind(provider.artifact_id)
            .execute(&mut *tx)
            .await?;
            if changed.rows_affected() == 1
                && provider.update_policy == ProviderUpdatePolicy::Automatic
                && let (Some(version), Some(index_digest)) = (version, digest)
            {
                automatic.push(ChangeProviderRelease {
                    provider_id: provider.provider_id,
                    artifact_id: crate::random_uuid()?,
                    version,
                    index_digest,
                    changed_at: command.checked_at,
                });
            }
        }
        let recovered = sqlx::query(
            r#"
UPDATE provider_sources
SET
    available_providers = $2, last_checked_at = $3, last_error = NULL,
    restore_quarantined = FALSE
WHERE id = $1 AND (NOT restore_quarantined OR $4) AND revoked_at IS NULL
"#,
        )
        .bind(command.source_id)
        .bind(Json(&available_providers))
        .bind(command.checked_at)
        .bind(recover_restore)
        .execute(&mut *tx)
        .await?;
        if recovered.rows_affected() != 1 {
            return Err(provider_source_restore_required());
        }
        tx.commit().await?;
        Ok((self.source(command.source_id).await?, automatic))
    }
}

fn validate_interval(interval_minutes: Option<i32>) -> Result<(), ApplicationError> {
    if interval_minutes.is_some_and(|minutes| !(1..=10_080).contains(&minutes)) {
        return Err(ApplicationError::invalid(
            "Check interval must be between 1 minute and 7 days.",
        ));
    }
    Ok(())
}

pub(crate) fn provider_source_restore_required() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderConflict,
        super::RESTORE_REFRESH_REQUIRED,
    )
}

pub(super) fn provider_source_revoked() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderConflict,
        "Trakkin no longer trusts this source to run providers.",
    )
}
