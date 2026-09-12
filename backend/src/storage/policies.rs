use sqlx::{FromRow, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::sync::{PolicySettings, Route},
};

#[derive(Clone)]
pub struct PolicyStore(PgPool);

#[derive(Debug, thiserror::Error)]
pub enum PolicyStoreError {
    #[error("policy storage failed: {0}")]
    Database(#[from] sqlx::Error),
    #[error("synchronization policy does not exist")]
    PolicyNotFound,
}

#[derive(Debug, FromRow)]
pub struct Policy {
    pub id: Uuid,
    pub display_name: String,
    #[sqlx(flatten)]
    pub route: Route,
    pub source_name: String,
    pub destination_name: String,
    pub interval_minutes: Option<i32>,
    pub requires_review: bool,
    pub next_run_at: Option<OffsetDateTime>,
}

impl From<PolicyStoreError> for ApplicationError {
    fn from(error: PolicyStoreError) -> Self {
        let code = match error {
            PolicyStoreError::Database(error) => {
                tracing::error!(%error, "policy storage failed");
                return Self::internal("policy storage failed");
            }
            PolicyStoreError::PolicyNotFound => ApplicationErrorCode::PolicyNotFound,
        };
        Self::new(code, error.to_string())
    }
}

impl PolicyStore {
    pub fn new(pool: PgPool) -> Self {
        Self(pool)
    }

    pub async fn list(&self) -> Result<Vec<Policy>, PolicyStoreError> {
        self.select(None).await
    }

    pub async fn policy(&self, id: Uuid) -> Result<Policy, PolicyStoreError> {
        let mut policies = self.select(Some(id)).await?;
        policies.pop().ok_or(PolicyStoreError::PolicyNotFound)
    }

    pub async fn create(&self, settings: &PolicySettings) -> Result<Policy, PolicyStoreError> {
        let id = sqlx::query_scalar(
            r#"
INSERT INTO sync_policies (
    display_name,
    source_id,
    destination_id,
    interval_minutes,
    requires_review,
    next_run_at
)
VALUES (
    $1,
    $2,
    $3,
    $4,
    $5,
    current_timestamp + make_interval(mins => $4)
)
RETURNING id
"#,
        )
        .bind(&settings.display_name)
        .bind(settings.route.source)
        .bind(settings.route.destination)
        .bind(settings.interval_minutes)
        .bind(settings.requires_review)
        .fetch_one(&self.0)
        .await?;
        self.policy(id).await
    }

    pub async fn update(
        &self,
        id: Uuid,
        settings: &PolicySettings,
    ) -> Result<Policy, PolicyStoreError> {
        sqlx::query(
            r#"
UPDATE sync_policies
SET
    display_name = $2,
    source_id = $3,
    destination_id = $4,
    interval_minutes = $5,
    requires_review = $6,
    next_run_at = current_timestamp + make_interval(mins => $5)
WHERE id = $1
"#,
        )
        .bind(id)
        .bind(&settings.display_name)
        .bind(settings.route.source)
        .bind(settings.route.destination)
        .bind(settings.interval_minutes)
        .bind(settings.requires_review)
        .execute(&self.0)
        .await?;
        self.policy(id).await
    }

    pub async fn delete(&self, id: Uuid) -> Result<(), PolicyStoreError> {
        let deleted = sqlx::query("DELETE FROM sync_policies WHERE id = $1")
            .bind(id)
            .execute(&self.0)
            .await?;
        if deleted.rows_affected() == 0 {
            return Err(PolicyStoreError::PolicyNotFound);
        }
        Ok(())
    }

    pub async fn claim_due(&self) -> Result<Vec<Uuid>, PolicyStoreError> {
        Ok(sqlx::query_scalar(
            r#"
UPDATE sync_policies
SET next_run_at = current_timestamp + make_interval(mins => interval_minutes)
WHERE next_run_at <= current_timestamp
RETURNING id
"#,
        )
        .fetch_all(&self.0)
        .await?)
    }

    async fn select(&self, id: Option<Uuid>) -> Result<Vec<Policy>, PolicyStoreError> {
        Ok(sqlx::query_as(
            r#"
SELECT
    policy.id,
    policy.display_name,
    policy.source_id,
    policy.destination_id,
    policy.interval_minutes,
    policy.requires_review,
    policy.next_run_at,
    source_connection.display_name
    || ' · ' || source.display_name AS source_name,
    destination_connection.display_name
    || ' · ' || destination.display_name AS destination_name
FROM sync_policies policy
INNER JOIN sources source ON source.id = policy.source_id
INNER JOIN connections source_connection
    ON source_connection.id = source.connection_id
INNER JOIN sources destination ON destination.id = policy.destination_id
INNER JOIN connections destination_connection
    ON destination_connection.id = destination.connection_id
WHERE $1::uuid IS NULL OR policy.id = $1
ORDER BY policy.created_at, policy.id
"#,
        )
        .bind(id)
        .fetch_all(&self.0)
        .await?)
    }
}
