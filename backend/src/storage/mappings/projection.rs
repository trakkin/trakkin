use sqlx::{PgConnection, Postgres, Transaction};

use super::{MAXIMUM_BATCH, database_error, json_error, load_configuration, sha256};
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
    let configuration = load_configuration(connection).await?;
    snapshot(connection, &configuration).await
}

pub(super) async fn snapshot(
    connection: &mut PgConnection,
    configuration: &[super::SourceConfiguration],
) -> Result<MappingStateSnapshot, ApplicationError> {
    let fingerprint =
        sha256(&serde_json::to_vec(&(super::FORMAT, configuration)).map_err(json_error)?);
    let (records, rejected, evaluation_revision): (i64, i64, String) = sqlx::query_as(
        r#"
SELECT records, rejected, revision
FROM mapping_statistics JOIN mapping_evaluation USING (singleton)
"#,
    )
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

async fn select_claims(
    connection: &mut PgConnection,
    ids: &[String],
) -> Result<(), ApplicationError> {
    sqlx::query(
        "INSERT INTO mapping_claims (claim_id, source_id, rejected)
SELECT DISTINCT ON (origin.claim_id)
    origin.claim_id, origin.source_id, origin.rejected
FROM mapping_origins origin
JOIN mapping_sources source ON source.id = origin.source_id
WHERE origin.claim_id = ANY($1) AND source.enabled
ORDER BY
    origin.claim_id,
    origin.blocked DESC,
    source.priority, source.id ON CONFLICT (
    claim_id
) DO UPDATE SET
    source_id
    = excluded.source_id,
    rejected
    = excluded.rejected
WHERE mapping_claims.source_id IS DISTINCT FROM excluded.source_id
OR mapping_claims.rejected IS DISTINCT FROM excluded.rejected
",
    )
    .bind(ids)
    .execute(&mut *connection)
    .await
    .map_err(database_error)?;
    sqlx::query(
        "DELETE FROM mapping_claims claim
WHERE
    claim.claim_id = ANY($1)
    AND NOT EXISTS (
        SELECT 1
        FROM mapping_origins origin
        JOIN mapping_sources source ON source.id = origin.source_id
        WHERE origin.claim_id = claim.claim_id AND source.enabled
    )
",
    )
    .bind(ids)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub(super) async fn refresh(connection: &mut PgConnection) -> Result<(), ApplicationError> {
    let mut after = String::new();
    let mut touched = 0usize;
    loop {
        let ids: Vec<String> = sqlx::query_scalar(
            r#"
SELECT claim_id FROM mapping_invalidations
WHERE claim_id > $1
ORDER BY claim_id LIMIT $2
"#,
        )
        .bind(&after)
        .bind(MAXIMUM_BATCH as i64)
        .fetch_all(&mut *connection)
        .await
        .map_err(database_error)?;
        if ids.is_empty() {
            break;
        }
        touched += ids.len();
        select_claims(connection, &ids).await?;
        after = ids.last().expect("nonempty projection page").clone();
    }
    if touched > 0 {
        sqlx::query("DELETE FROM mapping_invalidations")
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
    }
    if touched > 10_000 {
        sqlx::query(
            "ANALYZE mapping_claims
",
        )
        .execute(connection)
        .await
        .map_err(database_error)?;
    }
    Ok(())
}

pub(super) async fn semantic_revision(
    transaction: &mut Transaction<'_, Postgres>,
) -> Result<String, ApplicationError> {
    let connection = &mut **transaction;
    sqlx::query(
        "INSERT INTO mapping_semantic_buckets (prefix, revision)
SELECT
    dirty.prefix,
    encode(sha256(convert_to(string_agg(
        jsonb_build_array(
            origin.source_id, origin.claim_id,
            origin.semantic_revision, origin.rejected
        )::text,
        chr(10) ORDER BY
            origin.claim_id COLLATE \"C\", origin.source_id COLLATE \"C\"
    ), 'UTF8')), 'hex') AS revision
FROM mapping_semantic_dirty dirty JOIN mapping_origins origin
    ON
        origin.claim_id >= 'v1:' || dirty.prefix
        AND origin.claim_id < 'v1:' || dirty.prefix || 'g'
GROUP BY dirty.prefix
ON CONFLICT (prefix) DO UPDATE SET revision = excluded.revision;
",
    )
    .execute(&mut *connection)
    .await
    .map_err(database_error)?;
    sqlx::query(
        "DELETE FROM mapping_semantic_buckets
WHERE prefix IN (
    SELECT dirty.prefix FROM mapping_semantic_dirty dirty
    WHERE NOT EXISTS (
        SELECT 1 FROM mapping_origins origin
        WHERE
            origin.claim_id >= 'v1:' || dirty.prefix
            AND origin.claim_id < 'v1:' || dirty.prefix || 'g'
    )
);
",
    )
    .execute(&mut *connection)
    .await
    .map_err(database_error)?;
    sqlx::query("DELETE FROM mapping_semantic_dirty;")
        .execute(&mut *connection)
        .await
        .map_err(database_error)?;
    sqlx::query_scalar(
        "SELECT
    encode(
        sha256(
            convert_to(
                coalesce(
                    string_agg(prefix || revision, '' ORDER BY prefix), ''
                ),
                'UTF8'
            )
        ),
        'hex'
    )
FROM mapping_semantic_buckets
",
    )
    .fetch_one(connection)
    .await
    .map_err(database_error)
}
