use std::time::Duration;

use time::OffsetDateTime;
use tracing::Instrument;

use super::{ConnectionCoordinator, OpenConnection, coordinator::discovery_failure};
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
    L::Error: crate::error::IntoApplicationError,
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
            let mut error = None;
            let current = loop {
                match self.store.get(job.connection_id).await {
                    Ok(current) => break current,
                    Err(_) => tokio::time::sleep(Duration::from_millis(250)).await,
                }
            };
            let cancelled = match current {
                Some(current) => {
                    current.id != job.id || current.status != "running" || current.cancel_requested
                }
                None => return Ok(true),
            };
            if !cancelled {
                let cancellation = async {
                    loop {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        match self.store.get(job.connection_id).await {
                            Ok(Some(current))
                                if current.id == job.id
                                    && current.status == "running"
                                    && !current.cancel_requested => {}
                            Ok(_) => break,
                            Err(_) => {}
                        }
                    }
                };
                tokio::select! {
                    result = self.coordinator.open(&transition, OpenConnection {
                        discovery_id: job.id,
                        opened_at: OffsetDateTime::now_utc(),
                    }) => {
                        if let Err(failure) = result { error = Some(discovery_failure(failure)); }
                    },
                    () = cancellation => {},
                }
            }
            let finished = loop {
                match self.store.finish(job.id, error.as_ref()).await {
                    Ok(finished) => break finished,
                    Err(DiscoveryError::NotFound) => return Ok(true),
                    Err(_) => tokio::time::sleep(Duration::from_millis(250)).await,
                }
            };
            if finished.cancel_requested && !cancelled {
                let _ = self
                    .coordinator
                    .stop(&transition, OffsetDateTime::now_utc())
                    .await;
            }
            tracing::info!(status=%finished.status,"source discovery completed");
            Ok(true)
        })
        .instrument(span)
        .await
    }
}
