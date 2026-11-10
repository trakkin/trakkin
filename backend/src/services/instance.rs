mod preferences;
mod settings;

use std::sync::Arc;

use sqlx::PgPool;
use tokio::sync::{Mutex, watch};
use trakkin_web::PublicUrl;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    storage::audit::{self, AuditEvent},
};

pub(crate) use preferences::Preferences;
pub(crate) use settings::{InstanceSettings, UpdateInstanceSettings};

#[derive(Clone)]
pub struct InstanceService {
    pool: PgPool,
    pub(crate) preferences: watch::Sender<Preferences>,
    changes: Arc<Mutex<()>>,
    pub(crate) public_url: PublicUrl,
    auth_managed: bool,
}

fn invalid(message: &str) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::InvalidRequest, message)
}

fn managed(variable: &str) -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::AccessDenied,
        format!("Managed by {variable}"),
    )
}

fn unavailable(_: sqlx::Error) -> ApplicationError {
    ApplicationError::internal("Instance settings are unavailable")
}

impl InstanceService {
    pub(crate) async fn start(
        pool: PgPool,
        public_url: PublicUrl,
    ) -> Result<Self, ApplicationError> {
        Ok(Self {
            preferences: Preferences::load(&pool).await?,
            changes: Arc::default(),
            pool,
            public_url,
            auth_managed: std::env::var_os("TRAKKIN_APP_AUTH_ENABLED").is_some(),
        })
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
        let mut conn = self.pool.acquire().await.map_err(unavailable)?;
        event.insert(&mut conn, None, None).await
    }
}
