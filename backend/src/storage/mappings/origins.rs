use sqlx::PgConnection;

use super::{ApplicationError, MAXIMUM_BATCH, database_error, json_error, records::Entry};

const MAXIMUM_STAGED_BYTES: usize = 8 * 1024 * 1024;

pub(super) async fn rebuild(
    connection: &mut PgConnection,
    source: &str,
) -> Result<(), ApplicationError> {
    let mut after = String::new();
    loop {
        let rows = sqlx::query_as::<_, (String, String)>(
            "SELECT claim_id, canonical_record
FROM mapping_origins
WHERE source_id = $1 AND claim_id > $2
ORDER BY claim_id LIMIT 128",
        )
        .bind(source)
        .bind(&after)
        .fetch_all(&mut *connection)
        .await
        .map_err(database_error)?;
        if rows.is_empty() {
            return Ok(());
        }
        let mut entries = Vec::with_capacity(rows.len());
        for (id, text) in rows {
            let (record, meaning) = super::records::evaluate_stored(&text)?;
            let entry = Entry::new(&record, &meaning);
            if id != entry.claim_id {
                return Err(super::invalid_request(
                    "Mapping identity changed during re-evaluation",
                ));
            }
            after = id;
            entries.push(entry);
        }
        prepare(connection).await?;
        stage(connection, &entries).await?;
        sqlx::query("INSERT INTO written_origins (claim_id) SELECT claim_id FROM staged_origins")
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
        merge(connection, source).await?;
    }
}

pub(super) async fn prepare(connection: &mut PgConnection) -> Result<(), ApplicationError> {
    for statement in [
        "CREATE TEMP TABLE IF NOT EXISTS staged_origins (
    claim_id TEXT PRIMARY KEY,
    record_revision TEXT NOT NULL,
    canonical_statement TEXT NOT NULL,
    canonical_record TEXT NOT NULL,
    operator TEXT NOT NULL,
    metadata TEXT [] NOT NULL,
    semantic_revision TEXT NOT NULL,
    endpoints TEXT [] NOT NULL
) ON COMMIT DROP
",
        "CREATE TEMP TABLE IF NOT EXISTS staged_removals (
    claim_id TEXT PRIMARY KEY
) ON COMMIT DROP
",
        "CREATE TEMP TABLE IF NOT EXISTS written_origins (
    claim_id TEXT PRIMARY KEY
) ON COMMIT DROP
",
    ] {
        sqlx::query(statement)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
    }
    Ok(())
}

pub(super) async fn stage(
    connection: &mut PgConnection,
    entries: &[Entry],
) -> Result<(), ApplicationError> {
    let mut remaining = entries;
    while !remaining.is_empty() {
        let mut bytes = 0;
        let length = remaining
            .iter()
            .take(MAXIMUM_BATCH)
            .take_while(|entry| {
                bytes += entry.size_hint();
                bytes <= MAXIMUM_STAGED_BYTES
            })
            .count()
            .max(1);
        let (batch, rest) = remaining.split_at(length);
        sqlx::query(
            "INSERT INTO staged_origins
SELECT * FROM jsonb_populate_recordset(NULL::staged_origins, $1)
",
        )
        .bind(serde_json::to_value(batch).map_err(json_error)?)
        .execute(&mut *connection)
        .await
        .map_err(database_error)?;
        remaining = rest;
    }
    Ok(())
}

pub(super) async fn stage_removals(
    connection: &mut PgConnection,
    claims: &[String],
) -> Result<(), ApplicationError> {
    sqlx::query(
        "INSERT INTO staged_removals (claim_id)
SELECT UNNEST($1::TEXT[])
ON CONFLICT DO NOTHING
",
    )
    .bind(claims)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub(super) async fn stage_unstaged_removals(
    connection: &mut PgConnection,
    source: &str,
) -> Result<(), ApplicationError> {
    sqlx::query(
        "INSERT INTO staged_removals (claim_id)
SELECT origin.claim_id
FROM mapping_origins AS origin
WHERE
    origin.source_id = $1
    AND NOT EXISTS (
        SELECT 1 FROM staged_origins AS staged
        WHERE staged.claim_id = origin.claim_id
    )
ON CONFLICT DO NOTHING
",
    )
    .bind(source)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub(super) async fn merge(
    connection: &mut PgConnection,
    source: &str,
) -> Result<(), ApplicationError> {
    for statement in [
        "WITH removed AS (
    DELETE FROM mapping_origins AS origin
    USING staged_removals AS removal
    WHERE
        origin.source_id = $1
        AND origin.claim_id = removal.claim_id
        AND NOT EXISTS (
            SELECT 1 FROM staged_origins AS staged
            WHERE staged.claim_id = removal.claim_id
        )
    RETURNING origin.claim_id
)

INSERT INTO mapping_invalidations (claim_id)
SELECT claim_id FROM removed
ON CONFLICT DO NOTHING
",
        "WITH written AS (
    INSERT INTO mapping_origins (
        source_id,
        claim_id,
        record_revision,
        canonical_statement,
        canonical_record,
        operator,
        metadata,
        semantic_revision
    )
    SELECT
        $1,
        claim_id,
        record_revision,
        canonical_statement,
        canonical_record,
        operator,
        metadata,
        semantic_revision
    FROM staged_origins
    ORDER BY claim_id
    ON CONFLICT (source_id, claim_id) DO UPDATE SET
        record_revision = excluded.record_revision,
        canonical_statement = excluded.canonical_statement,
        canonical_record = excluded.canonical_record,
        operator = excluded.operator,
        metadata = excluded.metadata,
        semantic_revision = excluded.semantic_revision
    WHERE (
        mapping_origins.record_revision,
        mapping_origins.semantic_revision
    ) IS DISTINCT FROM (
        excluded.record_revision,
        excluded.semantic_revision
    )
    RETURNING claim_id
),

invalidated AS (
    INSERT INTO mapping_invalidations (claim_id)
    SELECT claim_id FROM written
    ON CONFLICT DO NOTHING
)

INSERT INTO written_origins (claim_id)
SELECT claim_id FROM written
ON CONFLICT DO NOTHING
",
        "DELETE FROM mapping_endpoints AS endpoint
USING written_origins AS written
WHERE endpoint.source_id = $1 AND endpoint.claim_id = written.claim_id
",
        "INSERT INTO mapping_endpoints (source_id, claim_id, reference)
SELECT $1, staged.claim_id, UNNEST(staged.endpoints)
FROM staged_origins AS staged
INNER JOIN written_origins USING (claim_id)
ORDER BY staged.claim_id
",
    ] {
        sqlx::query(statement)
            .bind(source)
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
    }
    sqlx::query("TRUNCATE staged_origins, staged_removals, written_origins")
        .execute(connection)
        .await
        .map_err(database_error)?;
    Ok(())
}
