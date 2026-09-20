use sqlx::PgConnection;

use super::{ApplicationError, MAXIMUM_BATCH, database_error};

async fn select_claims(
    connection: &mut PgConnection,
    ids: &[String],
) -> Result<(), ApplicationError> {
    sqlx::query(
        "INSERT INTO mapping_claims (claim_id, source_id)
SELECT DISTINCT ON (origin.claim_id) origin.claim_id, origin.source_id
FROM mapping_origins origin
JOIN mapping_sources source ON source.id = origin.source_id
WHERE origin.claim_id = ANY($1)
ORDER BY
    origin.claim_id,
    source.priority
ON CONFLICT (
    claim_id) DO UPDATE SET source_id = excluded.source_id
WHERE mapping_claims.source_id <> excluded.source_id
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
        WHERE origin.claim_id = claim.claim_id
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
    connection: &mut PgConnection,
) -> Result<String, ApplicationError> {
    sqlx::query_scalar(
        "SELECT
    encode(
        sha256(
            convert_to(
                coalesce(
                    string_agg(
                        jsonb_build_array(
                            source_id, claim_id, semantic_revision
                        )::text,
                        chr(10) ORDER BY
                            claim_id COLLATE \"C\", source_id COLLATE \"C\"
                    ),
                    ''
                ),
                'UTF8'
            )
        ),
        'hex'
    )
FROM mapping_origins
",
    )
    .fetch_one(connection)
    .await
    .map_err(database_error)
}
