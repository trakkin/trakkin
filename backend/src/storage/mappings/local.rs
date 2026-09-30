use sqlx::{FromRow, PgConnection};

use super::{
    ApplicationError, MappingStore, database_error, invalid_request, origins,
    records::{self, Entry},
};
use crate::models::mappings::{
    DecideMapping, LOCAL_SOURCE, MappingStateSnapshot, SaveMapping, TargetMapping,
};

#[derive(FromRow)]
struct Origin {
    source_id: String,
    canonical_record: String,
    rejected: bool,
    blocked: bool,
    displaced_record: Option<String>,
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
        let entries = records
            .iter()
            .map(|record| {
                let meaning =
                    trakkin_mappings_language::evaluate(record, &mut budget).map_err(|error| {
                        invalid_request(&records::line_message(&command.record, &error))
                    })?;
                Ok(Entry::new(record, &meaning))
            })
            .collect::<Result<Vec<_>, ApplicationError>>()?;
        let mut transaction = self
            .begin_write(Some(&command.expected_fingerprint))
            .await?;
        if let Some(previous) = command.replaces.as_deref()
            && previous != entries[0].claim_id
        {
            if local_origin(&mut transaction, &entries[0].claim_id)
                .await?
                .is_some()
            {
                return Err(invalid_request(
                    "The replacement already has a local record",
                ));
            }
            if local_origin(&mut transaction, previous).await?.is_some() {
                delete_local(&mut transaction, previous).await?;
            } else if !claim_exists(&mut transaction, previous).await? {
                return Err(invalid_request("The mapping being replaced does not exist"));
            }
        }
        origins::upsert(&mut transaction, LOCAL_SOURCE, &entries).await?;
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
        let selected: Option<Origin> = sqlx::query_as(
            "SELECT
    origin.source_id,
    origin.canonical_record,
    origin.rejected,
    origin.blocked,
    origin.displaced_record
FROM mapping_claims claim
JOIN mapping_origins origin USING (source_id, claim_id)
WHERE claim.claim_id = $1
",
        )
        .bind(&command.claim_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(database_error)?;
        let origin = selected.ok_or_else(|| invalid_request("Mapping does not exist"))?;
        let local = origin.source_id == LOCAL_SOURCE;
        if command.rejected && !origin.rejected {
            let displaced = if local {
                Some(origin.canonical_record.clone())
            } else {
                local_origin(&mut transaction, &command.claim_id)
                    .await?
                    .map(|local| local.canonical_record)
            };
            let (record, meaning) = records::evaluate_stored(&origin.canonical_record)?;
            let exclusion = Entry::exclusion(&record, &meaning, displaced);
            origins::upsert(&mut transaction, LOCAL_SOURCE, &[exclusion]).await?;
        } else if !command.rejected && origin.blocked {
            discard_local(&mut transaction, &command.claim_id, origin.displaced_record).await?;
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
        let origin = local_origin(&mut transaction, &command.claim_id)
            .await?
            .ok_or_else(|| invalid_request("Mapping has no editable local record"))?;
        discard_local(&mut transaction, &command.claim_id, origin.displaced_record).await?;
        mark_local_updated(&mut transaction).await?;
        self.commit_write(transaction).await
    }

    pub async fn export_local(&self) -> Result<String, ApplicationError> {
        let mut transaction = self.begin_read().await?;
        let records: Vec<String> = sqlx::query_scalar(
            "SELECT canonical_record
FROM mapping_origins
WHERE source_id = 'local' AND NOT blocked
ORDER BY claim_id
",
        )
        .fetch_all(&mut *transaction)
        .await
        .map_err(database_error)?;
        transaction.commit().await.map_err(database_error)?;
        Ok(records.join("\n"))
    }
}

async fn local_origin(
    connection: &mut PgConnection,
    id: &str,
) -> Result<Option<Origin>, ApplicationError> {
    sqlx::query_as(
        "SELECT source_id, canonical_record, rejected, blocked, displaced_record
FROM mapping_origins
WHERE source_id = 'local' AND claim_id = $1
",
    )
    .bind(id)
    .fetch_optional(connection)
    .await
    .map_err(database_error)
}

async fn claim_exists(connection: &mut PgConnection, id: &str) -> Result<bool, ApplicationError> {
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM mapping_claims WHERE claim_id = $1)")
        .bind(id)
        .fetch_one(connection)
        .await
        .map_err(database_error)
}

async fn discard_local(
    connection: &mut PgConnection,
    id: &str,
    displaced: Option<String>,
) -> Result<(), ApplicationError> {
    match displaced {
        Some(text) => {
            let (record, meaning) = records::evaluate_stored(&text)?;
            origins::upsert(connection, LOCAL_SOURCE, &[Entry::new(&record, &meaning)]).await
        }
        None => delete_local(connection, id).await,
    }
}

async fn delete_local(connection: &mut PgConnection, id: &str) -> Result<(), ApplicationError> {
    if origins::remove(connection, LOCAL_SOURCE, &[id.to_owned()]).await? == 0 {
        return Err(invalid_request("Mapping has no editable local record"));
    }
    Ok(())
}

async fn mark_local_updated(connection: &mut PgConnection) -> Result<(), ApplicationError> {
    sqlx::query(
        "UPDATE mapping_sources
SET revision = gen_random_uuid()::text, last_updated_at = now()
WHERE id = 'local'
",
    )
    .execute(connection)
    .await
    .map_err(database_error)?;
    Ok(())
}
