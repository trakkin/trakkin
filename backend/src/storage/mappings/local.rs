use std::io::ErrorKind;

use super::{
    ApplicationError, MappingStore, database_error, origins,
    records::{self, Entry},
    sha256,
};

const LOCAL_SOURCE: &str = "local";

impl MappingStore {
    pub async fn refresh_local(&self) -> Result<(), ApplicationError> {
        let text = match tokio::fs::read_to_string(&self.local).await {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            Err(error) => {
                return Err(ApplicationError::internal(format!(
                    "mappings.trk could not be read: {error}"
                )));
            }
        };
        let revision = sha256(text.as_bytes());
        let known: bool = sqlx::query_scalar(
            "SELECT EXISTS(
    SELECT 1 FROM mapping_sources WHERE id = 'local' AND revision = $1
)
",
        )
        .bind(&revision)
        .fetch_one(&self.pool)
        .await
        .map_err(database_error)?;
        if known {
            return Ok(());
        }
        if let Err(error) = self.import_local(&text).await {
            tracing::warn!(%error, "mappings.trk is invalid; retaining its last valid mappings");
            sqlx::query("UPDATE mapping_sources SET revision = $1 WHERE id = 'local'")
                .bind(&revision)
                .execute(&self.pool)
                .await
                .map_err(database_error)?;
        }
        Ok(())
    }

    async fn import_local(&self, text: &str) -> Result<(), ApplicationError> {
        let entries = records::read_document(text)?
            .iter()
            .map(|(record, meaning)| Entry::new(record, meaning))
            .collect::<Vec<_>>();
        let mut transaction = self.begin_write(None).await?;
        origins::prepare(&mut transaction).await?;
        origins::stage(&mut transaction, &entries).await?;
        origins::stage_unstaged_removals(&mut transaction, LOCAL_SOURCE).await?;
        origins::merge(&mut transaction, LOCAL_SOURCE).await?;
        sqlx::query(
            "UPDATE mapping_sources
SET revision = $1, last_updated_at = now()
WHERE id = 'local'
",
        )
        .bind(sha256(text.as_bytes()))
        .execute(&mut *transaction)
        .await
        .map_err(database_error)?;
        self.commit_write(transaction).await?;
        Ok(())
    }
}
