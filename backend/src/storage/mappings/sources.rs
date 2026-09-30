use std::collections::BTreeSet;

use sqlx::{FromRow, PgConnection};

use super::{MappingStore, database_error, git, invalid_request, load_configuration};
use crate::{
    error::ApplicationError,
    models::mappings::{
        LOCAL_SOURCE, MappingSource, MappingSourceKind, MappingSourcesSnapshot,
        MappingStateSnapshot, OrderMappingSources, SaveMappingSource, SetMappingSourceEnabled,
        TargetMappingSource,
    },
};

const MAXIMUM_GIT_SOURCES: i64 = 32;
const CHECK_INTERVAL_MINUTES: std::ops::RangeInclusive<i32> = 1..=10_080;

#[derive(FromRow)]
struct SourceRow {
    id: String,
    priority: i64,
    display_name: String,
    kind: MappingSourceKind,
    enabled: bool,
    url: Option<String>,
    branch: Option<String>,
    check_interval_minutes: Option<i32>,
    revision: Option<String>,
    last_checked_at: Option<time::OffsetDateTime>,
    check_started_at: Option<time::OffsetDateTime>,
    last_successful_check_at: Option<time::OffsetDateTime>,
    last_updated_at: Option<time::OffsetDateTime>,
    next_check_at: Option<time::OffsetDateTime>,
    consecutive_failures: i32,
    last_error: Option<String>,
    cached_records: i64,
}

impl From<SourceRow> for MappingSource {
    fn from(row: SourceRow) -> Self {
        Self {
            id: row.id,
            priority: row.priority as u32,
            display_name: row.display_name,
            kind: row.kind,
            enabled: row.enabled,
            url: row.url,
            branch: row.branch,
            interval_minutes: row.check_interval_minutes,
            cached_records: row.cached_records as u64,
            revision: row.revision,
            last_checked_at: row.last_checked_at,
            check_started_at: row.check_started_at,
            last_successful_check_at: row.last_successful_check_at,
            last_updated_at: row.last_updated_at,
            next_check_at: row.next_check_at,
            consecutive_failures: row.consecutive_failures as u32,
            last_error: row.last_error,
        }
    }
}

impl MappingStore {
    pub async fn sources(&self) -> Result<MappingSourcesSnapshot, ApplicationError> {
        let mut transaction = self.begin_read().await?;
        let state = super::projection::state(&mut transaction).await?;
        let rows = sqlx::query_as::<_, SourceRow>(
            "SELECT
    id,
    priority,
    display_name,
    kind,
    enabled,
    url,
    branch,
    check_interval_minutes,
    revision,
    last_checked_at,
    check_started_at,
    last_successful_check_at,
    last_updated_at,
    next_check_at,
    consecutive_failures,
    last_error,
    (
        SELECT count(*) FROM mapping_origins
        WHERE source_id = mapping_sources.id
    ) AS cached_records
FROM mapping_sources
ORDER BY priority, id
",
        )
        .fetch_all(&mut *transaction)
        .await
        .map_err(database_error)?;
        transaction.commit().await.map_err(database_error)?;
        Ok(MappingSourcesSnapshot {
            fingerprint: state.fingerprint,
            sources: rows.into_iter().map(MappingSource::from).collect(),
        })
    }

    pub async fn save_source(
        &self,
        command: SaveMappingSource,
    ) -> Result<MappingStateSnapshot, ApplicationError> {
        let name = command.display_name.trim();
        if name.is_empty() || name.len() > 128 || name.chars().any(char::is_control) {
            return Err(invalid_request(
                "source name must contain 1 to 128 bytes without control characters",
            ));
        }
        if !CHECK_INTERVAL_MINUTES.contains(&command.interval_minutes) {
            return Err(invalid_request(
                "Check interval must be between 1 minute and 7 days.",
            ));
        }
        let url = git::normalize_url(&command.url, &command.branch)?;
        let mut transaction = self
            .begin_write(Some(&command.expected_fingerprint))
            .await?;
        match &command.id {
            Some(id) => update_git(&mut transaction, id, name, &url, &command).await?,
            None => insert_git(&mut transaction, name, &url, &command).await?,
        }
        self.commit_write(transaction).await
    }

    pub async fn set_source_enabled(
        &self,
        command: SetMappingSourceEnabled,
    ) -> Result<MappingStateSnapshot, ApplicationError> {
        let mut transaction = self
            .begin_write(Some(&command.expected_fingerprint))
            .await?;
        let changed = sqlx::query(
            "UPDATE mapping_sources SET
    enabled = $2,
    generation = generation + 1,
    check_started_at = NULL,
    next_check_at = CASE WHEN kind = 'git' THEN now() END
WHERE id = $1
",
        )
        .bind(&command.id)
        .bind(command.enabled)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        if changed.rows_affected() == 0 {
            return Err(invalid_request("mapping source does not exist"));
        }
        self.commit_write(transaction).await
    }

    pub async fn order_sources(
        &self,
        command: OrderMappingSources,
    ) -> Result<MappingStateSnapshot, ApplicationError> {
        let mut transaction = self
            .begin_write(Some(&command.expected_fingerprint))
            .await?;
        let sources = load_configuration(&mut transaction).await?;
        let incoming = command.source_ids.iter().collect::<BTreeSet<_>>();
        if incoming.len() != command.source_ids.len()
            || incoming != sources.iter().map(|source| &source.id).collect()
        {
            return Err(invalid_request(
                "source order must contain every source exactly once",
            ));
        }
        sqlx::query(
            "UPDATE mapping_sources source SET priority = ordered.priority - 1
FROM unnest($1::text[]) WITH ORDINALITY ordered (id, priority)
WHERE source.id = ordered.id AND source.priority <> ordered.priority - 1
",
        )
        .bind(&command.source_ids)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        self.commit_write(transaction).await
    }

    pub async fn refresh_source(
        &self,
        command: TargetMappingSource,
    ) -> Result<MappingStateSnapshot, ApplicationError> {
        let mut transaction = self
            .begin_write(Some(&command.expected_fingerprint))
            .await?;
        require_git(&mut transaction, &command.id).await?;
        let scheduled = sqlx::query(
            "UPDATE mapping_sources SET
    generation = generation + 1,
    next_check_at = now(),
    consecutive_failures = 0,
    last_error = NULL,
    check_started_at = NULL
WHERE id = $1 AND enabled
",
        )
        .bind(&command.id)
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        if scheduled.rows_affected() == 0 {
            return Err(invalid_request("enable the source before refreshing it"));
        }
        self.commit_write(transaction).await
    }

    pub async fn delete_source(
        &self,
        command: TargetMappingSource,
    ) -> Result<MappingStateSnapshot, ApplicationError> {
        let mut transaction = self
            .begin_write(Some(&command.expected_fingerprint))
            .await?;
        require_git(&mut transaction, &command.id).await?;
        discard_records(&mut transaction, &command.id).await?;
        sqlx::query("DELETE FROM mapping_sources WHERE id = $1")
            .bind(&command.id)
            .execute(&mut *transaction)
            .await
            .map_err(database_error)?;
        let state = self.commit_write(transaction).await?;
        self.git.discard(&command.id).await;
        Ok(state)
    }
}

async fn discard_records(connection: &mut PgConnection, id: &str) -> Result<(), ApplicationError> {
    sqlx::query(
        "WITH removed AS (
    DELETE FROM mapping_origins WHERE source_id = $1
    RETURNING claim_id
)

INSERT INTO mapping_invalidations (claim_id)
SELECT claim_id FROM removed
ON CONFLICT DO NOTHING
",
    )
    .bind(id)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

async fn insert_git(
    connection: &mut PgConnection,
    name: &str,
    url: &str,
    command: &SaveMappingSource,
) -> Result<(), ApplicationError> {
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM mapping_sources WHERE kind = 'git'")
        .fetch_one(&mut *connection)
        .await
        .map_err(database_error)?;
    if count >= MAXIMUM_GIT_SOURCES {
        return Err(invalid_request(&format!(
            "at most {MAXIMUM_GIT_SOURCES} Git mapping sources are supported"
        )));
    }
    sqlx::query(
        "INSERT INTO mapping_sources (
    id,
    priority,
    display_name,
    kind,
    url,
    branch,
    check_interval_minutes,
    enabled,
    next_check_at
) VALUES (
    $1,
    (SELECT COALESCE(MAX(priority), -1) + 1 FROM mapping_sources),
    $2,
    'git',
    $3,
    $4,
    $5,
    $6,
    NOW()
)
",
    )
    .bind(crate::random_uuid()?.to_string())
    .bind(name)
    .bind(url)
    .bind(&command.branch)
    .bind(command.interval_minutes)
    .bind(command.enabled)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

async fn update_git(
    connection: &mut PgConnection,
    id: &str,
    name: &str,
    url: &str,
    command: &SaveMappingSource,
) -> Result<(), ApplicationError> {
    require_git(connection, id).await?;
    let (previous_url, previous_branch, previous_interval, previous_enabled): (
        String,
        String,
        i32,
        bool,
    ) = sqlx::query_as(
        "SELECT url, branch, check_interval_minutes, enabled
FROM mapping_sources
WHERE id = $1
",
    )
    .bind(id)
    .fetch_one(&mut *connection)
    .await
    .map_err(database_error)?;
    let moved = previous_url != url || previous_branch != command.branch;
    if moved {
        discard_records(connection, id).await?;
    }
    let rescheduled = moved
        || previous_interval != command.interval_minutes
        || previous_enabled != command.enabled;
    let due = moved || (!previous_enabled && command.enabled);
    sqlx::query(
        "UPDATE mapping_sources SET
    display_name = $2,
    url = $3,
    branch = $4,
    check_interval_minutes = $5,
    enabled = $6,
    generation = generation + $7::int,
    consecutive_failures = CASE WHEN $8 THEN 0 ELSE consecutive_failures END,
    last_error = CASE WHEN $8 THEN NULL ELSE last_error END,
    last_checked_at = CASE WHEN $8 THEN NULL ELSE last_checked_at END,
    last_updated_at = CASE WHEN $8 THEN NULL ELSE last_updated_at END,
    last_successful_check_at
    = CASE WHEN $8 THEN NULL ELSE last_successful_check_at END,
    revision = CASE WHEN $8 THEN NULL ELSE revision END,
    instance = CASE WHEN $8 THEN NULL ELSE instance END,
    check_started_at = CASE WHEN $7 THEN NULL ELSE check_started_at END,
    next_check_at = CASE
        WHEN $9 THEN now()
        WHEN $7 THEN now() + make_interval(mins => $5)
        ELSE next_check_at
    END
WHERE id = $1
",
    )
    .bind(id)
    .bind(name)
    .bind(url)
    .bind(&command.branch)
    .bind(command.interval_minutes)
    .bind(command.enabled)
    .bind(rescheduled)
    .bind(moved)
    .bind(due)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

async fn require_git(connection: &mut PgConnection, id: &str) -> Result<(), ApplicationError> {
    if id == LOCAL_SOURCE {
        return Err(invalid_request(
            "The local source cannot be changed this way",
        ));
    }
    let kind: Option<MappingSourceKind> =
        sqlx::query_scalar("SELECT kind FROM mapping_sources WHERE id = $1")
            .bind(id)
            .fetch_optional(connection)
            .await
            .map_err(database_error)?;
    if kind != Some(MappingSourceKind::Git) {
        return Err(invalid_request("mapping source does not exist"));
    }
    Ok(())
}
