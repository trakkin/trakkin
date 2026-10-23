use sqlx::PgPool;
use trakkin_web::PublicUrl;

use crate::{
    error::ApplicationError,
    storage::audit::{self, AuditEvent},
};

#[derive(Clone)]
pub struct InstanceService {
    pool: PgPool,
    pub(crate) public_url: PublicUrl,
}

impl InstanceService {
    pub(crate) fn new(pool: PgPool, public_url: PublicUrl) -> Self {
        Self { pool, public_url }
    }

    pub fn root_path(&self) -> String {
        self.public_url.path("/")
    }

    pub(crate) async fn history(
        &self,
        query: audit::AuditQuery,
    ) -> Result<Vec<AuditEvent>, ApplicationError> {
        audit::history(&self.pool, query).await
    }

    pub(crate) async fn record(&self, event: audit::Event<'_>) -> Result<(), ApplicationError> {
        let mut conn = self.pool.acquire().await.map_err(|_| {
            ApplicationError::internal("Could not record the administrative action")
        })?;
        event.insert(&mut conn).await
    }
}
