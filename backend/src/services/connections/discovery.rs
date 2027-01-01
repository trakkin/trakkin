use std::time::Duration;

use tokio::time::sleep;
use tracing::Instrument;

use super::{ConnectionCoordinator, coordinator::discovery_failure};
use crate::{
    models::{
        connections::{ConnectionDiscovery, DiscoveryStatus},
        providers::ProviderLaunchResolver,
    },
    runtime::diagnostics::with_request_id,
    storage::{connections::ConnectionError, discovery::DiscoveryStore, providers::ProviderStore},
};

const POLL_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Clone)]
pub struct DiscoveryWorker<R = ProviderStore> {
    store: DiscoveryStore,
    coordinator: ConnectionCoordinator<R>,
}

impl<R: ProviderLaunchResolver> DiscoveryWorker<R> {
    pub fn new(store: DiscoveryStore, coordinator: ConnectionCoordinator<R>) -> Self {
        Self { store, coordinator }
    }

    pub async fn discover_next(&self) -> Result<bool, ConnectionError> {
        let Some(job) = self.store.claim_next().await? else {
            return Ok(false);
        };
        let span = tracing::info_span!(
            "connection.discovery",
            discovery.id = %job.id,
            connection.id = %job.connection_id,
            request.id = job.request_id.map(tracing::field::display),
        );
        with_request_id(job.request_id, self.discover(job))
            .instrument(span)
            .await
    }

    async fn discover(&self, job: ConnectionDiscovery) -> Result<bool, ConnectionError> {
        let transition = match self.coordinator.transition(job.connection_id).await {
            Ok(transition) => transition,
            Err(error) => {
                tracing::info!(%error, "library discovery postponed");
                return Ok(false);
            }
        };
        let Some(current) = until_answered(|| self.store.latest(job.connection_id)).await? else {
            return Ok(true);
        };
        let mut error = None;
        let started = is_active(&current, &job);
        if started {
            tokio::select! {
                opened = self.coordinator.open(&transition, job.id) => {
                    error = opened.err().map(discovery_failure);
                }
                () = self.cancelled(&job) => {}
            }
        }
        let finished = match until_answered(|| self.store.finish(job.id, error.as_ref())).await {
            Ok(finished) => finished,
            Err(ConnectionError::DiscoveryReplaced) => return Ok(true),
            Err(error) => return Err(error),
        };
        if finished.cancel_requested
            && started
            && let Err(error) = self.coordinator.stop(&transition).await
        {
            tracing::warn!(%error, "connection stop failed after a cancelled discovery");
        }
        tracing::info!(discovery.status = ?finished.status, "library discovery finished");
        Ok(true)
    }

    async fn cancelled(&self, job: &ConnectionDiscovery) {
        loop {
            sleep(POLL_INTERVAL).await;
            match until_answered(|| self.store.latest(job.connection_id)).await {
                Ok(Some(current)) if is_active(&current, job) => {}
                Ok(_) => return,
                Err(error) => {
                    tracing::warn!(%error, "checking for discovery cancellation failed");
                    return;
                }
            }
        }
    }
}

fn is_active(current: &ConnectionDiscovery, job: &ConnectionDiscovery) -> bool {
    current.id == job.id && current.status == DiscoveryStatus::Running && !current.cancel_requested
}

/// Repeats a step while the database can't be reached, so that no discovery stays unfinished.
async fn until_answered<T, F>(step: impl Fn() -> F) -> Result<T, ConnectionError>
where
    F: Future<Output = Result<T, ConnectionError>>,
{
    let mut reported = false;
    loop {
        match step().await {
            Err(ConnectionError::Database(error)) => {
                if !reported {
                    tracing::warn!(%error, "library discovery is waiting for the database");
                    reported = true;
                }
                sleep(POLL_INTERVAL).await;
            }
            result => return result,
        }
    }
}
