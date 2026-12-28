use sqlx::PgConnection;
use trakkin_mappings_corpus::ShardChange;

use super::{ApplicationError, database_error, git::Update, invalid_request};

#[derive(Default)]
pub(super) struct Batch {
    paths: Vec<String>,
    contents: Vec<Vec<u8>>,
    counts: Vec<i32>,
    members: Vec<i32>,
    digests: Vec<Vec<u8>>,
    starts: Vec<i32>,
    lengths: Vec<i32>,
    operators: Vec<&'static str>,
    roots: Vec<String>,
}

impl Batch {
    pub fn new(shards: Vec<ShardChange>) -> Self {
        let mut batch = Self::default();
        for shard in shards {
            batch.paths.push(shard.path);
            batch.counts.push(shard.records.len() as i32);
            let mut content = String::new();
            for (digest, record) in shard.records {
                if !content.is_empty() {
                    content.push('\n');
                }
                let start = content.len();
                content.push_str(&record.format());
                batch.members.push(batch.paths.len() as i32);
                batch.digests.push(digest.as_bytes().to_vec());
                batch.starts.push(start as i32);
                batch.lengths.push((content.len() - start) as i32);
                batch.operators.push(record.statement().operator.as_str());
                let roots = trakkin_mappings_corpus::indexed_references(&record)
                    .into_iter()
                    .map(|root| root.as_str())
                    .collect::<Vec<_>>();
                batch.roots.push(roots.join("\n"));
            }
            batch.contents.push(content.into_bytes());
        }
        batch
    }

    async fn stage(self, connection: &mut PgConnection) -> Result<(), ApplicationError> {
        sqlx::query(
            "INSERT INTO incoming_shards
             SELECT * FROM unnest($1::text[], $2::bytea[], $3::integer[])",
        )
        .bind(&self.paths)
        .bind(self.contents)
        .bind(self.counts)
        .execute(&mut *connection)
        .await
        .map_err(database_error)?;
        sqlx::query(
            r#"
INSERT INTO incoming_entries
SELECT ($1::text[])[member] AS path, digest, start_byte, bytes, operator, roots
FROM
    unnest(
        $2::integer[],
        $3::bytea[],
        $4::integer[],
        $5::integer[],
        $6::text[],
        $7::text[]
    )
        AS entry (member, digest, start_byte, bytes, operator, roots)
"#,
        )
        .bind(self.paths)
        .bind(self.members)
        .bind(self.digests)
        .bind(self.starts)
        .bind(self.lengths)
        .bind(self.operators)
        .bind(self.roots)
        .execute(connection)
        .await
        .map_err(database_error)?;
        Ok(())
    }
}

async fn prepare(connection: &mut PgConnection) -> Result<(), ApplicationError> {
    sqlx::query(
        "CREATE TEMP TABLE incoming_shards (
            path TEXT PRIMARY KEY, content BYTEA NOT NULL, records INTEGER NOT NULL
        ) ON COMMIT DROP",
    )
    .execute(&mut *connection)
    .await
    .map_err(database_error)?;
    sqlx::query(
        "CREATE TEMP TABLE incoming_entries (
            path TEXT,
            digest BYTEA,
            start_byte INTEGER,
            bytes INTEGER,
            operator TEXT,
            roots TEXT
        ) ON COMMIT DROP",
    )
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub(super) async fn stage(
    connection: &mut PgConnection,
    update: &mut Update,
) -> Result<(), ApplicationError> {
    prepare(connection).await?;
    while let Some(batch) = update.next().await? {
        batch.stage(connection).await?;
    }
    Ok(())
}

pub(super) async fn local(
    connection: &mut PgConnection,
    shards: Vec<ShardChange>,
) -> Result<(), ApplicationError> {
    prepare(connection).await?;
    Batch::new(shards).stage(connection).await?;
    replace(connection, crate::models::mappings::LOCAL_SOURCE, false).await
}

async fn replace(
    connection: &mut PgConnection,
    source: &str,
    complete: bool,
) -> Result<(), ApplicationError> {
    sqlx::query(
        "DELETE FROM mapping_shards b
         WHERE b.source_id = $1 AND ($2 OR b.path IN (SELECT path FROM incoming_shards))",
    )
    .bind(source)
    .bind(complete)
    .execute(&mut *connection)
    .await
    .map_err(database_error)?;
    sqlx::query(
        r#"
WITH inserted AS (
    INSERT INTO mapping_shards (source_id, path, records, content)
    SELECT $1 AS source_id, path, records, content
    FROM incoming_shards
    WHERE records > 0
    RETURNING id, path
),

added AS (
    INSERT INTO mapping_entries (
        shard_id, digest, start_byte, bytes, operator, root_list
    )
    SELECT b.id, e.digest, e.start_byte, e.bytes, e.operator, e.roots
    FROM incoming_entries e JOIN inserted b USING (path)
    ORDER BY mapping_bucket(e.digest), e.digest
    RETURNING bucket
)

INSERT INTO mapping_dirty
SELECT DISTINCT bucket FROM added ON CONFLICT DO NOTHING
"#,
    )
    .bind(source)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}

pub(super) async fn apply(
    connection: &mut PgConnection,
    source: &str,
    update: &Update,
) -> Result<(), ApplicationError> {
    let installed: Option<String> =
        sqlx::query_scalar("SELECT instance FROM mapping_sources WHERE id = $1")
            .bind(source)
            .fetch_one(&mut *connection)
            .await
            .map_err(database_error)?;
    if installed.is_some_and(|installed| installed != update.instance) {
        return Err(invalid_request(
            "The repository now holds a different corpus; add it as a new source",
        ));
    }
    replace(connection, source, update.complete).await?;
    if update.complete {
        // The first sync can start before autovacuum has seen the imported entries.
        sqlx::query("ANALYZE mapping_entries, mapping_shards, mapping_sources")
            .execute(&mut *connection)
            .await
            .map_err(database_error)?;
    }
    let duplicate: Option<Vec<u8>> = sqlx::query_scalar(
        r#"
SELECT digest FROM mapping_candidates
WHERE source_id = $1 AND bucket = ANY(ARRAY(SELECT bucket FROM mapping_dirty))
GROUP BY bucket, digest HAVING COUNT(*) > 1 LIMIT 1
"#,
    )
    .bind(source)
    .fetch_optional(&mut *connection)
    .await
    .map_err(database_error)?;
    if duplicate.is_some() {
        return Err(invalid_request("A mapping appears in more than one shard"));
    }
    sqlx::query(
        r#"
UPDATE mapping_sources
SET
    revision = $2, instance = $3, last_updated_at = now(),
    cached_records = (
        SELECT coalesce(sum(records), 0)
        FROM mapping_shards WHERE source_id = $1
    )
WHERE id = $1
"#,
    )
    .bind(source)
    .bind(&update.revision)
    .bind(&update.instance)
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}
