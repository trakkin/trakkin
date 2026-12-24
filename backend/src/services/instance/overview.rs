use std::{path::Path, time::Duration};

use serde::Serialize;
use time::OffsetDateTime;
use utoipa::ToSchema;

use super::{DEFAULT_BIND, InstanceService, Network, Release, VERSION};

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Server health and storage in bytes. Times are in Unix seconds.")]
pub(crate) struct Overview {
    version: &'static str,
    uptime_seconds: i64,
    embedded: bool,
    database_bytes: Option<i64>,
    available_bytes: Option<u64>,
    total_bytes: Option<u64>,
    latest_release: Option<Release>,
    release_checked_at: Option<i64>,
    release_check_failed: bool,
    pending_restart: bool,
    attention: Vec<String>,
    workers: usize,
    running_workers: usize,
}

#[derive(sqlx::FromRow, Default)]
struct Maintenance {
    #[sqlx(flatten)]
    network: Network,
    database_bytes: Option<i64>,
    attention: Vec<String>,
    release_version: Option<String>,
    release_checked_at: Option<OffsetDateTime>,
    release_check_failed: bool,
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
    pg_database_size(current_database()) AS database_bytes,
    array(
        SELECT title FROM notifications
        WHERE
            user_id IS NULL AND resolved_at IS NULL AND dismissed_at IS NULL
            AND severity IN ('warning', 'error')
        ORDER BY updated_at DESC LIMIT 8
    ) AS attention,
    release_version,
    release_checked_at,
    release_check_failed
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
        Overview {
            version: VERSION,
            uptime_seconds: (OffsetDateTime::now_utc() - self.started_at)
                .whole_seconds()
                .max(0),
            embedded: self.embedded,
            database_bytes: status.database_bytes,
            available_bytes: storage.map(|(available, _)| available),
            total_bytes: storage.map(|(_, total)| total),
            latest_release: status
                .release_version
                .as_deref()
                .and_then(|v| Release::from_version(v).ok()),
            release_checked_at: status.release_checked_at.map(|v| v.unix_timestamp()),
            release_check_failed: status.release_check_failed,
            attention: status.attention,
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
