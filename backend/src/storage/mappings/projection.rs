use sqlx::PgConnection;

use super::database_error;
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::mappings::MappingStateSnapshot,
};

impl MappingStateSnapshot {
    pub(super) fn check_fingerprint(&self, expected: Option<&str>) -> Result<(), ApplicationError> {
        if expected.is_some_and(|expected| expected != self.fingerprint) {
            return Err(ApplicationError::new(
                ApplicationErrorCode::MappingsChanged,
                "Mapping records changed; refresh before continuing",
            ));
        }
        Ok(())
    }
}

pub(super) async fn state(
    connection: &mut PgConnection,
) -> Result<MappingStateSnapshot, ApplicationError> {
    let (fingerprint, evaluation_revision, records, rejected): (String, String, i64, i64) =
        sqlx::query_as("SELECT fingerprint, revision, records, rejected FROM mapping_evaluation")
            .fetch_one(connection)
            .await
            .map_err(database_error)?;
    Ok(MappingStateSnapshot {
        fingerprint,
        evaluation_revision,
        records: records as u64,
        active: (records - rejected) as u64,
        rejected: rejected as u64,
    })
}

pub(super) async fn refresh(
    connection: &mut PgConnection,
) -> Result<(String, i64, i64), ApplicationError> {
    let dirty: Vec<i16> = sqlx::query_scalar("DELETE FROM mapping_dirty RETURNING bucket")
        .fetch_all(&mut *connection)
        .await
        .map_err(database_error)?;
    if !dirty.is_empty() {
        sqlx::query("DELETE FROM mapping_buckets WHERE bucket = ANY($1)")
            .bind(&dirty)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        sqlx::query(
            r#"
INSERT INTO mapping_buckets (bucket, revision, records, rejected)
SELECT
    c.bucket,
    sha256(string_agg(
        c.digest || convert_to(c.source_id || c.blocked::text, 'UTF8'),
        ''::bytea ORDER BY c.digest, c.source_id
    )) AS revision,
    count(DISTINCT c.digest) FILTER (WHERE c.enabled) AS records,
    count(DISTINCT c.digest) FILTER (WHERE c.enabled AND c.rejected) AS rejected
FROM mapping_candidates c WHERE c.bucket = any($1)
GROUP BY c.bucket
"#,
        )
        .bind(dirty)
        .execute(&mut *connection)
        .await
        .map_err(database_error)?;
    }
    sqlx::query_as(
        r#"
SELECT
    encode(
        sha256(
            coalesce(string_agg(revision, ''::bytea ORDER BY bucket), ''::bytea)
        ),
        'hex'
    ) AS meaning,
    coalesce(sum(records), 0)::bigint AS records,
    coalesce(sum(rejected), 0)::bigint AS rejected
FROM mapping_buckets
"#,
    )
    .fetch_one(connection)
    .await
    .map_err(database_error)
}
