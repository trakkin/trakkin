use std::{path::Path, time::Duration};

use serde::Serialize;
use time::OffsetDateTime;
use utoipa::ToSchema;

use super::{DEFAULT_BIND, InstanceService, Network, VERSION};

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Server health and storage in bytes.")]
pub(crate) struct Overview {
    version: &'static str,
    uptime_seconds: i64,
    embedded: bool,
    database_bytes: Option<i64>,
    available_bytes: Option<u64>,
    total_bytes: Option<u64>,
    pending_restart: bool,
    workers: usize,
    running_workers: usize,
}

#[derive(sqlx::FromRow, Default)]
struct Maintenance {
    #[sqlx(flatten)]
    network: Network,
    database_bytes: Option<i64>,
}

impl InstanceService {
    pub(crate) async fn overview(&self, directory: &Path) -> Overview {
        #[cfg(unix)]
        let storage = {
            let directory = directory.to_path_buf();
            tokio::task::spawn_blocking(move || {
                let stats = rustix::fs::statvfs(directory).ok()?;
                Some((
                    stats.f_bavail * stats.f_frsize,
                    stats.f_blocks * stats.f_frsize,
                ))
            })
            .await
            .ok()
            .flatten()
        };
        #[cfg(not(unix))]
        let storage: Option<(u64, u64)> = None;
        let maintenance = sqlx::query_as::<_, Maintenance>(
            "SELECT
    public_url,
    bind_address,
    pg_database_size(current_database()) AS database_bytes
FROM instance_settings WHERE singleton",
        )
        .fetch_one(&self.pool);
        let status = tokio::time::timeout(Duration::from_secs(3), maintenance)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default();
        let pending_restart = status.database_bytes.is_some()
            && ((!self.url_managed
                && status.network.public_url.as_deref() != self.public_url.base())
                || (!self.bind_managed
                    && status
                        .network
                        .bind_address
                        .unwrap_or_else(|| DEFAULT_BIND.to_string())
                        != self.bind_address.to_string()));
        let now = OffsetDateTime::now_utc();
        Overview {
            version: VERSION,
            uptime_seconds: (now - self.started_at).whole_seconds().max(0),
            embedded: self.embedded,
            database_bytes: status.database_bytes,
            available_bytes: storage.map(|(available, _)| available),
            total_bytes: storage.map(|(_, total)| total),
            pending_restart,
            workers: self.workers.len(),
            running_workers: self
                .workers
                .iter()
                .filter(|worker| !worker.is_finished())
                .count(),
        }
    }
}
