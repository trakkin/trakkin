use std::time::Duration;

use time::OffsetDateTime;
use tracing::Instrument;

use super::{ConnectionCoordinator, OpenConnection, coordinator::discovery_failure_message};
use crate::{
    adapters::contract::AdapterLauncher,
    storage::discovery::{ConnectionDiscoveryStore, DiscoveryError},
};

pub struct DiscoveryWorker<L: AdapterLauncher> {
    store: ConnectionDiscoveryStore,
    coordinator: ConnectionCoordinator<L>,
}

impl<L> DiscoveryWorker<L>
where
    L: AdapterLauncher,
{
    pub fn new(store: ConnectionDiscoveryStore, coordinator: ConnectionCoordinator<L>) -> Self {
        Self { store, coordinator }
    }

    pub async fn cycle(&self) -> Result<bool, DiscoveryError> {
        let Some(job) = self.store.claim().await? else {
            return Ok(false);
        };
        let span = tracing::info_span!("connection.discovery", discovery.id=%job.id, connection.id=%job.connection_id, request.id=tracing::field::Empty);
        if let Some(id) = job.request_id {
            span.record("request.id", id.to_string());
        }
        crate::runtime::diagnostics::with_request_id(job.request_id, async {
            let Ok(transition) = self.coordinator.transition(job.connection_id).await else {
                return Ok(false);
            };
            let opened = self
                .coordinator
                .open(
                    &transition,
                    OpenConnection {
                        discovery_id: job.id,
                        opened_at: OffsetDateTime::now_utc(),
                    },
                )
                .await;
            let error = opened.err().map(discovery_failure_message);
            while self.store.finish(job.id, error.as_deref()).await.is_err() {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            tracing::info!(succeeded = error.is_none(), "source discovery completed");
            Ok(true)
        })
        .instrument(span)
        .await
    }
}
