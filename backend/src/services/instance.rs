mod overview;
mod preferences;
mod settings;
mod updates;

use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
};

use sqlx::PgPool;
use time::OffsetDateTime;
use tokio::sync::{Mutex, Notify, watch};
use trakkin_web::PublicUrl;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    storage::audit::{self, AuditEvent},
};

pub(crate) use overview::Overview;
pub(crate) use preferences::Preferences;
use settings::Network;
pub(crate) use settings::{InstanceSettings, UpdateInstanceSettings};
pub(crate) use updates::Release;

const VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const DEFAULT_BIND: SocketAddr =
    SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 8725);

#[derive(Clone)]
pub struct InstanceService {
    pub(crate) pool: PgPool,
    pub(crate) preferences: watch::Sender<Preferences>,
    pub(crate) backups_available: bool,
    pub(crate) backup_requested: Arc<Notify>,
    changes: Arc<Mutex<()>>,
    release_check: Arc<Mutex<()>>,
    pub(crate) workers: Vec<tokio::task::AbortHandle>,
    pub(crate) public_url: PublicUrl,
    pub(crate) bind_address: SocketAddr,
    url_managed: bool,
    bind_managed: bool,
    public_url_required: bool,
    auth_managed: bool,
    embedded: bool,
    started_at: OffsetDateTime,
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
        bind_address: Option<SocketAddr>,
        public_url_required: bool,
        embedded: bool,
        started_at: OffsetDateTime,
    ) -> Result<Self, ApplicationError> {
        let saved = Network::load(&pool).await?;
        let url_managed = public_url.configured().is_some();
        let public_url = if url_managed {
            public_url
        } else {
            settings::validate_url(saved.public_url.as_deref(), public_url_required)?
        };
        let bind_managed = bind_address.is_some();
        let bind_address = match (bind_address, saved.bind_address) {
            (Some(address), _) => address,
            (None, Some(address)) => settings::validate_bind(&address)?,
            (None, None) => DEFAULT_BIND,
        };
        Ok(Self {
            preferences: Preferences::load(&pool).await?,
            changes: Arc::default(),
            backup_requested: Arc::default(),
            release_check: Arc::default(),
            backups_available: embedded && std::env::var_os("TRAKKIN_APP_MASTER_KEY").is_none(),
            pool,
            workers: Vec::new(),
            public_url,
            bind_address,
            url_managed,
            bind_managed,
            public_url_required,
            auth_managed: std::env::var_os("TRAKKIN_APP_AUTH_ENABLED").is_some(),
            embedded,
            started_at,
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
