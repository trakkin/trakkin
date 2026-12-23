use semver::Version;
use sqlx::{FromRow, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    PostgresProviderRegistry,
    support::{
        has_database_code, internal_error, latest_release, provider_source_not_found,
        provider_update_error_message, validate_source,
    },
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        AvailableProviderSnapshot, ChangeProviderRelease, ChangeProviderSourceChecks,
        ChangeProviderSourceTrust, ProviderPublisher, ProviderSourceChecks, ProviderSourceSnapshot,
        ProviderUpdatePolicy, RefreshProviderSource, RemoveProviderSource, TrustProviderSource,
    },
};

#[derive(Clone, FromRow)]
pub(super) struct SourceRow {
    pub(super) id: Uuid,
    repository_url: String,
    publisher: Option<Json<ProviderPublisher>>,
    available_providers: Json<Vec<AvailableProviderSnapshot>>,
    trusted_at: OffsetDateTime,
    revoked_at: Option<OffsetDateTime>,
    restore_quarantined: bool,
    automatic_checks: bool,
    check_interval_minutes: i32,
    last_checked_at: Option<OffsetDateTime>,
    last_error: Option<String>,
}

#[derive(FromRow)]
struct DiscoveryRow {
    provider_id: String,
    artifact_id: Uuid,
    version: String,
    index_digest: String,
    update_policy: ProviderUpdatePolicy,
}

impl SourceRow {
    pub(super) fn snapshot(self) -> ProviderSourceSnapshot {
        ProviderSourceSnapshot {
            id: self.id,
            checks: ProviderSourceChecks {
                enabled: self.automatic_checks,
                interval_minutes: self.check_interval_minutes,
            },
            repository_url: self.repository_url,
            publisher: super::publisher::official(self.id).or_else(|| self.publisher.map(|p| p.0)),
            available_providers: self.available_providers.0,
            trusted_at: self.trusted_at,
            revoked_at: self.revoked_at,
            last_checked_at: self.last_checked_at,
            last_error: self.last_error,
        }
    }

    pub(super) fn trusted_snapshot(self) -> Result<ProviderSourceSnapshot, ApplicationError> {
        if self.restore_quarantined {
            return Err(provider_source_restore_required());
        }
        if self.revoked_at.is_some() {
            return Err(provider_source_revoked());
        }
        Ok(self.snapshot())
    }
}

fn validate_checks(checks: &ProviderSourceChecks) -> Result<(), ApplicationError> {
    if checks.interval_minutes < 1 {
        return Err(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "Provider update checks must be at least a minute apart",
        ));
    }
    Ok(())
}

pub(super) fn provider_source_restore_required() -> ApplicationError {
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

impl PostgresProviderRegistry {
    pub(super) async fn claim_due_source(
        &self,
        now: OffsetDateTime,
    ) -> Result<Option<Uuid>, ApplicationError> {
        sqlx::query_scalar(
            "WITH due AS (
    SELECT id FROM provider_sources
    WHERE
        automatic_checks AND revoked_at IS NULL AND NOT restore_quarantined
        AND (
            last_checked_at IS NULL
            OR last_checked_at + make_interval(mins => check_interval_minutes)
            <= $1
        )
    ORDER BY last_checked_at NULLS FIRST, id
    LIMIT 1 FOR UPDATE SKIP LOCKED
)

UPDATE provider_sources SET last_checked_at = $1
WHERE id = (SELECT id FROM due) RETURNING id",
        )
        .bind(now)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)
    }

    pub(super) async fn sources(&self) -> Result<Vec<ProviderSourceSnapshot>, ApplicationError> {
        let rows = sqlx::query_as::<_, SourceRow>(
            "SELECT
    id, repository_url, publisher, available_providers, trusted_at, revoked_at,
    automatic_checks, check_interval_minutes, last_checked_at,
    last_error, restore_quarantined
FROM provider_sources
",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(internal_error)?;
        Ok(rows.into_iter().map(SourceRow::snapshot).collect())
    }

    pub(super) async fn source(
        &self,
        source_id: Uuid,
    ) -> Result<ProviderSourceSnapshot, ApplicationError> {
        self.listed_source(source_id).await?.trusted_snapshot()
    }

    pub(super) async fn listed_source(
        &self,
        source_id: Uuid,
    ) -> Result<SourceRow, ApplicationError> {
        sqlx::query_as::<_, SourceRow>(
            "SELECT
    id, repository_url, publisher, available_providers, trusted_at, revoked_at,
    automatic_checks, check_interval_minutes, last_checked_at,
    last_error, restore_quarantined
FROM provider_sources
WHERE id = $1
",
        )
        .bind(source_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)?
        .ok_or_else(provider_source_not_found)
    }

    pub(super) async fn change_source_trust(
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
    id, repository_url, publisher, available_providers, trusted_at, revoked_at,
    automatic_checks, check_interval_minutes, last_checked_at,
    last_error, restore_quarantined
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

    pub(super) async fn change_source_checks(
        &self,
        command: ChangeProviderSourceChecks,
    ) -> Result<ProviderSourceSnapshot, ApplicationError> {
        validate_checks(&command.checks)?;
        sqlx::query_as::<_, SourceRow>(
            "UPDATE provider_sources SET automatic_checks = $2, check_interval_minutes = $3
WHERE id = $1
RETURNING
    id, repository_url, publisher, available_providers, trusted_at, revoked_at,
    automatic_checks, check_interval_minutes, last_checked_at,
    last_error, restore_quarantined",
        )
        .bind(command.source_id)
        .bind(command.checks.enabled)
        .bind(command.checks.interval_minutes)
        .fetch_optional(&self.pool)
        .await
        .map_err(internal_error)?
        .map(SourceRow::snapshot)
        .ok_or_else(provider_source_not_found)
    }

    pub(super) async fn trust_source(
        &self,
        command: TrustProviderSource,
    ) -> Result<ProviderSourceSnapshot, ApplicationError> {
        validate_source(&command)?;
        validate_checks(&command.checks)?;
        let row = sqlx::query_as::<_, SourceRow>(
            "INSERT INTO provider_sources (
    id, repository_url, publisher, trusted_at, last_checked_at, revoked_at,
    automatic_checks, check_interval_minutes
) VALUES ($1, $2, $3, $4, $4, $5, $6, $7)
RETURNING
    id,
    repository_url,
    publisher,
    available_providers,
    trusted_at,
    revoked_at,
    restore_quarantined,
    automatic_checks,
    check_interval_minutes,
    last_checked_at,
    last_error
",
        )
        .bind(command.source_id)
        .bind(&command.repository_url)
        .bind(command.publisher.map(Json))
        .bind(command.trusted_at)
        .bind((!command.trust_execution).then_some(command.trusted_at))
        .bind(command.checks.enabled)
        .bind(command.checks.interval_minutes)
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
        match self.artifact_source.list_releases(&snapshot).await {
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
        Ok(snapshot)
    }

    pub(super) async fn remove_source(
        &self,
        command: RemoveProviderSource,
    ) -> Result<(), ApplicationError> {
        let deleted = sqlx::query_scalar::<_, Uuid>(
            "DELETE FROM provider_sources
WHERE id = $1
RETURNING id
",
        )
        .bind(command.source_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|error| {
            if has_database_code(&error, "23001") || has_database_code(&error, "23503") {
                ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "provider source is still used by an installed provider",
                )
            } else {
                internal_error(error)
            }
        })?;
        if deleted.is_none() {
            return Err(provider_source_not_found());
        }
        Ok(())
    }

    pub(super) async fn discover_updates(
        &self,
        command: &RefreshProviderSource,
        recover_restore: bool,
    ) -> Result<(ProviderSourceSnapshot, Vec<ChangeProviderRelease>), ApplicationError> {
        let source = self.listed_source(command.source_id).await?;
        if source.restore_quarantined && (!recover_restore || source.revoked_at.is_some()) {
            return Err(provider_source_restore_required());
        }
        if !recover_restore && (source.revoked_at.is_some() || !source.automatic_checks) {
            return Ok((source.snapshot(), Vec::new()));
        }
        let source = source.snapshot();
        let discovery = self.artifact_source.list_releases(&source).await;
        let available_providers = match discovery {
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
        if source.revoked_at.is_some() {
            let row = sqlx::query_as::<_, SourceRow>(
                "UPDATE provider_sources SET
    available_providers = $2, last_checked_at = $3, last_error = NULL
WHERE id = $1 AND revoked_at IS NOT NULL AND NOT restore_quarantined
RETURNING
    id, repository_url, publisher, available_providers, trusted_at, revoked_at,
    automatic_checks, check_interval_minutes, last_checked_at,
    last_error, restore_quarantined
",
            )
            .bind(command.source_id)
            .bind(Json(&available_providers))
            .bind(command.checked_at)
            .fetch_one(&self.pool)
            .await
            .map_err(internal_error)?;
            return Ok((row.snapshot(), Vec::new()));
        }
        let providers = sqlx::query_as::<_, DiscoveryRow>(
            "SELECT
    provider.provider_id, provider.artifact_id, provider.update_policy,
    installation.version, installation.index_digest
FROM providers provider
JOIN
    provider_installations installation
    ON installation.artifact_id = provider.artifact_id
WHERE provider.source_id = $1
",
        )
        .bind(command.source_id)
        .fetch_all(&self.pool)
        .await
        .map_err(internal_error)?;
        let mut candidates = Vec::new();
        for provider in providers {
            let installed = Version::parse(&provider.version).map_err(internal_error)?;
            let selected = latest_release(&available_providers, &provider.provider_id, &installed);
            let candidate = if let Some(version) = selected {
                match self
                    .artifact_source
                    .inspect(&source, &provider.provider_id, &version, &self.platform)
                    .await
                {
                    Ok(release) if release.index_digest != provider.index_digest => {
                        Some((version.to_string(), release.index_digest))
                    }
                    Ok(_) => None,
                    Err(error) => {
                        self.record_update_error(
                            &provider.provider_id,
                            &provider_update_error_message(&error),
                            command.checked_at,
                        )
                        .await?;
                        continue;
                    }
                }
            } else {
                None
            };
            candidates.push((provider, candidate));
        }
        let mut automatic = Vec::new();
        let mut transaction = self.pool.begin().await.map_err(internal_error)?;
        for (provider, candidate) in candidates {
            let (version, digest) = candidate.map_or((None, None), |(version, digest)| {
                (Some(version), Some(digest))
            });
            let changed = sqlx::query(
                "UPDATE providers SET
    available_discovered_at
    = CASE
        WHEN available_index_digest = $3 THEN available_discovered_at WHEN
            $3 IS NULL
            THEN NULL
        ELSE $4
    END,
    last_update_error
    = CASE
        WHEN available_index_digest = $3 THEN last_update_error ELSE NULL
    END,
    available_version = $2, available_index_digest = $3
WHERE provider_id = $1 AND artifact_id = $5
",
            )
            .bind(&provider.provider_id)
            .bind(&version)
            .bind(&digest)
            .bind(command.checked_at)
            .bind(provider.artifact_id)
            .execute(&mut *transaction)
            .await
            .map_err(internal_error)?;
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
            "UPDATE provider_sources
SET
    available_providers = $2, last_checked_at = $3, last_error = NULL,
    restore_quarantined = FALSE
WHERE id = $1 AND (NOT restore_quarantined OR $4) AND revoked_at IS NULL
",
        )
        .bind(command.source_id)
        .bind(Json(&available_providers))
        .bind(command.checked_at)
        .bind(recover_restore)
        .execute(&mut *transaction)
        .await
        .map_err(internal_error)?;
        if recovered.rows_affected() != 1 {
            return Err(provider_source_restore_required());
        }
        transaction.commit().await.map_err(internal_error)?;
        Ok((self.source(command.source_id).await?, automatic))
    }
}
