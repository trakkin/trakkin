use sqlx::PgConnection;
use trakkin_mappings_corpus::ShardChange;

use super::{ApplicationError, MappingStore, database_error, install, invalid_request, records};
use crate::models::mappings::{DecideMapping, MappingStateSnapshot, SaveMapping, TargetMapping};

#[derive(sqlx::FromRow)]
struct Origin {
    canonical_record: String,
    rejected: bool,
    blocked: bool,
}

impl MappingStore {
    pub async fn save(
        &self,
        command: SaveMapping,
    ) -> Result<MappingStateSnapshot, ApplicationError> {
        let records = records::read_submission(&command.record)?;
        if records.len() != 1 && command.replaces.is_some() {
            return Err(invalid_request(
                "Submit one mapping when replacing a record",
            ));
        }
        let mut budget = records::submission_budget();
        let mut shards = Vec::with_capacity(records.len());
        for record in records {
            trakkin_mappings_language::evaluate(&record, &mut budget).map_err(|error| {
                invalid_request(&records::line_message(&command.record, &error))
            })?;
            let digest = record.assertion_id();
            shards.push(ShardChange {
                path: records::claim_id(&digest),
                records: vec![(digest, record)],
            });
        }
        let mut transaction = self
            .begin_write(Some(&command.expected_fingerprint))
            .await?;
        if let Some(previous) = command.replaces.as_deref()
            && previous != shards[0].path
        {
            if local_origin(&mut transaction, &shards[0].path)
                .await?
                .is_some()
            {
                return Err(invalid_request(
                    "The replacement already has a local record",
                ));
            }
            if local_origin(&mut transaction, previous).await?.is_some() {
                delete_local(&mut transaction, previous).await?;
            } else if self.selected(&mut transaction, previous).await?.is_none() {
                return Err(invalid_request("The mapping being replaced does not exist"));
            }
        }
        install::local(&mut transaction, shards).await?;
        mark_local_updated(&mut transaction).await?;
        self.commit_write(transaction).await
    }

    pub async fn decide(
        &self,
        command: DecideMapping,
    ) -> Result<MappingStateSnapshot, ApplicationError> {
        let mut transaction = self
            .begin_write(Some(&command.expected_fingerprint))
            .await?;
        let origin = self
            .selected(&mut transaction, &command.claim_id)
            .await?
            .ok_or_else(|| invalid_request("Mapping does not exist"))?;
        if command.rejected && !origin.rejected {
            let displaced = local_origin(&mut transaction, &command.claim_id).await?;
            let (record, _) = records::evaluate_stored(&origin.canonical_record)?;
            let shard = ShardChange {
                path: command.claim_id.clone(),
                records: vec![(record.assertion_id(), record)],
            };
            install::local(&mut transaction, vec![shard]).await?;
            sqlx::query(
                "UPDATE mapping_shards SET blocked = true, displaced_record = $2
                 WHERE source_id = 'local' AND path = $1",
            )
            .bind(&command.claim_id)
            .bind(displaced)
            .execute(&mut *transaction)
            .await
            .map_err(database_error)?;
        } else if !command.rejected && origin.blocked {
            discard_local(&mut transaction, &command.claim_id).await?;
        } else if command.rejected != origin.rejected {
            return Err(invalid_request(
                "An authored negative assertion must be edited or removed",
            ));
        } else {
            return super::projection::state(&mut transaction).await;
        }
        mark_local_updated(&mut transaction).await?;
        self.commit_write(transaction).await
    }

    pub async fn delete(
        &self,
        command: TargetMapping,
    ) -> Result<MappingStateSnapshot, ApplicationError> {
        let mut transaction = self
            .begin_write(Some(&command.expected_fingerprint))
            .await?;
        delete_local(&mut transaction, &command.claim_id).await?;
        mark_local_updated(&mut transaction).await?;
        self.commit_write(transaction).await
    }

    pub async fn revert(
        &self,
        command: TargetMapping,
    ) -> Result<MappingStateSnapshot, ApplicationError> {
        let mut transaction = self
            .begin_write(Some(&command.expected_fingerprint))
            .await?;
        discard_local(&mut transaction, &command.claim_id).await?;
        mark_local_updated(&mut transaction).await?;
        self.commit_write(transaction).await
    }

    pub async fn export_local(&self) -> Result<String, ApplicationError> {
        let mut transaction = self.begin_read().await?;
        let records: Vec<String> = sqlx::query_scalar(
            "SELECT convert_from(content, 'UTF8') FROM mapping_shards
WHERE source_id = 'local' AND NOT blocked
ORDER BY path
",
        )
        .fetch_all(&mut *transaction)
        .await
        .map_err(database_error)?;
        transaction.commit().await.map_err(database_error)?;
        Ok(records.join("\n"))
    }

    async fn selected(
        &self,
        connection: &mut PgConnection,
        id: &str,
    ) -> Result<Option<Origin>, ApplicationError> {
        let Some(digest) = records::decode(id) else {
            return Ok(None);
        };
        sqlx::query_as(
            r#"
SELECT
    convert_from(substr(b.content, c.start_byte + 1, c.bytes), 'UTF8')
        AS canonical_record,
    c.rejected, c.blocked
FROM mapping_candidates c
JOIN mapping_shards b ON b.id = c.shard_id
WHERE c.bucket = mapping_bucket($1) AND c.digest = $1 AND c.enabled
ORDER BY c.blocked DESC, c.priority LIMIT 1
"#,
        )
        .bind(digest.as_slice())
        .fetch_optional(connection)
        .await
        .map_err(database_error)
    }
}

async fn local_origin(
    connection: &mut PgConnection,
    id: &str,
) -> Result<Option<String>, ApplicationError> {
    sqlx::query_scalar(
        r#"
SELECT convert_from(content, 'UTF8') AS canonical_record
FROM mapping_shards
WHERE source_id = 'local' AND path = $1
"#,
    )
    .bind(id)
    .fetch_optional(connection)
    .await
    .map_err(database_error)
}

async fn discard_local(connection: &mut PgConnection, id: &str) -> Result<(), ApplicationError> {
    let displaced: Option<String> = sqlx::query_scalar(
        "SELECT displaced_record FROM mapping_shards
         WHERE source_id = 'local' AND path = $1 AND displaced_record IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await
    .map_err(database_error)?;
    if let Some(text) = displaced {
        let (record, _) = records::evaluate_stored(&text)?;
        let shard = ShardChange {
            path: id.to_owned(),
            records: vec![(record.assertion_id(), record)],
        };
        install::local(connection, vec![shard]).await
    } else {
        delete_local(connection, id).await
    }
}

async fn delete_local(connection: &mut PgConnection, id: &str) -> Result<(), ApplicationError> {
    if sqlx::query("DELETE FROM mapping_shards WHERE source_id = 'local' AND path = $1")
        .bind(id)
        .execute(connection)
        .await
        .map_err(database_error)?
        .rows_affected()
        == 0
    {
        return Err(invalid_request("Mapping has no editable local record"));
    }
    Ok(())
}

async fn mark_local_updated(connection: &mut PgConnection) -> Result<(), ApplicationError> {
    sqlx::query(
        "UPDATE mapping_sources
SET
    revision = gen_random_uuid()::text, last_updated_at = now(),
    cached_records
    = (SELECT count(*) FROM mapping_shards WHERE source_id = 'local')
WHERE id = 'local'
",
    )
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}
