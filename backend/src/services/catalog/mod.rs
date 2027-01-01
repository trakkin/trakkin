mod following;

use std::{collections::BTreeSet, sync::Arc, time::Duration};

use futures_util::StreamExt;
use trakkin_provider_sdk::library::MAX_PAGE_SIZE;
use uuid::Uuid;

use crate::{
    adapters::provider::library::{
        Callback, ChangeSignal, Gateway, ItemPage, ItemResult, LibraryTarget,
    },
    error::{ApplicationError, ApplicationErrorCode},
    models::catalog::Profile,
    storage::catalog::{CatalogStore, Scan, ScanStatus},
};

const MAX_PAGES: usize = 10_000;
const MAX_WAITS: usize = 3;
const MAX_WAIT: Duration = Duration::from_secs(120);

// Providers may need a request for each of these, so batches stay small.
const BATCH_SIZE: u32 = 70;

#[derive(Clone)]
pub struct CatalogService {
    pub store: CatalogStore,
    pub gateway: Arc<dyn Gateway>,
}

impl CatalogService {
    pub async fn profile(&self, target: &LibraryTarget) -> Result<Profile, ApplicationError> {
        let profile = self
            .gateway
            .describe(target)
            .await
            .map_err(provider_error)?;
        self.store.observe_profile(target, &profile).await?;
        Ok(profile)
    }

    pub async fn scan_next(&self) -> Result<bool, ApplicationError> {
        let Some(scan) = self.store.claim().await? else {
            return Ok(false);
        };
        if let Err(error) = self.scan(&scan).await {
            self.store.fail(scan.id, &error).await?;
        }
        Ok(true)
    }

    pub(crate) async fn scan(&self, scan: &Scan) -> Result<(), ApplicationError> {
        let target = self.store.target(scan.library_id).await?;
        let profile = self.profile(&target).await?;
        let mut seen = BTreeSet::new();
        let mut cursor = None;
        let mut keys = BTreeSet::new();
        for _ in 0..MAX_PAGES {
            let page = self.list_page(&target, cursor).await?;
            let status = match (page.complete, &page.cursor) {
                (true, None) => Some(ScanStatus::Complete),
                (false, None) => Some(ScanStatus::Partial),
                (false, Some(cursor)) if seen.insert(cursor.clone()) => None,
                _ => {
                    return Err(ApplicationError::new(
                        ApplicationErrorCode::InvalidProviderData,
                        "provider returned invalid pagination",
                    ));
                }
            };
            if page.items.len() > MAX_PAGE_SIZE as usize
                || page.items.iter().any(|item| !keys.insert(item.key.clone()))
            {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::InvalidProviderData,
                    "Catalog page exceeded its limit or repeated an item; absence not established",
                ));
            }
            let mut items = page.items;
            for item in &mut items {
                profile.apply_to(item);
            }
            self.store
                .put_page(
                    &target,
                    scan.id,
                    &items,
                    &[],
                    status.filter(|status| *status != ScanStatus::Complete),
                )
                .await?;
            if let Some(status) = status {
                if status == ScanStatus::Complete {
                    let confirmed = self.confirm_unseen(&target, scan.id, &profile).await?;
                    self.store
                        .put_page(
                            &target,
                            scan.id,
                            &[],
                            &[],
                            Some(if confirmed {
                                ScanStatus::Complete
                            } else {
                                ScanStatus::Partial
                            }),
                        )
                        .await?;
                }
                if let Err(error) = self.collect_history(&target, &profile, scan.id).await {
                    let reason = match error.message.as_str() {
                        "history cursor did not advance" => {
                            "History cursor did not advance. Last completed checkpoint retained."
                        }
                        _ => {
                            "History refresh failed. The next scan will resume from the last saved page."
                        }
                    };
                    let delay = error
                        .background_retry_seconds()
                        .unwrap_or_default()
                        .max(900);
                    self.store
                        .history_retry(scan.id, Some(reason), delay)
                        .await?;
                    tracing::debug!(library.id = %target.id, reason, "catalog history could not be refreshed");
                }
                return Ok(());
            }
            cursor = page.cursor;
        }
        Err(ApplicationError::new(
            ApplicationErrorCode::InvalidProviderData,
            "catalog exceeded the scan page limit",
        ))
    }

    async fn list_page(
        &self,
        target: &LibraryTarget,
        cursor: Option<String>,
    ) -> Result<ItemPage, ApplicationError> {
        // Release the worker on early throttling. Later pages may be expensive to replay.
        let limit = if cursor.is_none() {
            Duration::from_secs(5)
        } else {
            MAX_WAIT
        };
        let mut waits = 0;
        loop {
            let error = match self
                .gateway
                .list_items(target, cursor.clone(), MAX_PAGE_SIZE)
                .await
            {
                Ok(page) => return Ok(page),
                Err(error) => error,
            };
            let Some(delay) = error
                .retry_after()
                .filter(|delay| waits < MAX_WAITS && *delay <= limit)
            else {
                return Err(provider_error(error));
            };
            waits += 1;
            tracing::debug!(library.id = %target.id, ?delay, "library scan is waiting for the provider");
            tokio::time::sleep(delay).await;
        }
    }

    async fn confirm_unseen(
        &self,
        target: &LibraryTarget,
        scan: Uuid,
        profile: &Profile,
    ) -> Result<bool, ApplicationError> {
        let mut after = None;
        let mut complete = true;
        for _ in 0..MAX_PAGES {
            let keys = self
                .store
                .unseen_items(target.id, scan, after.as_deref(), BATCH_SIZE)
                .await?;
            let Some(last) = keys.last() else {
                return Ok(complete);
            };
            if after.is_none() {
                self.store.confirming(scan).await?;
            }
            after = Some(last.clone());
            let mut outcomes = match self.gateway.get_items(target, keys.clone()).await {
                Ok(outcomes) => outcomes,
                Err(error) => {
                    tracing::debug!(library.id = %target.id, %error, "unseen catalog items could not be confirmed");
                    return Ok(false);
                }
            };
            let mut found = Vec::new();
            let mut absent = Vec::new();
            for key in keys {
                match outcomes.remove(&key) {
                    Some(ItemResult::Found(mut item)) if item.key == key => {
                        profile.apply_to(&mut item);
                        found.push(*item);
                    }
                    Some(ItemResult::Absent) => absent.push(key),
                    _ => complete = false,
                }
            }
            self.store
                .put_page(target, scan, &found, &absent, None)
                .await?;
        }
        Ok(false)
    }

    async fn collect_history(
        &self,
        target: &LibraryTarget,
        profile: &Profile,
        scan: Uuid,
    ) -> Result<(), ApplicationError> {
        if !profile.list_events {
            return Ok(());
        }
        let mut checkpoint = self.store.history_cursor(target).await?;
        let mut seen = BTreeSet::new();
        if let Some(cursor) = &checkpoint.cursor {
            seen.insert(cursor.clone());
        }
        for _ in 0..128 {
            let page = self
                .gateway
                .list_events(
                    target,
                    checkpoint.cursor.clone(),
                    BATCH_SIZE,
                    None,
                    checkpoint.replay_cursor.clone(),
                )
                .await
                .map_err(provider_error)?;
            if page
                .cursor
                .as_ref()
                .is_some_and(|next| !seen.insert(next.clone()))
            {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::InvalidProviderData,
                    "history cursor did not advance",
                ));
            }
            checkpoint = self
                .store
                .save_history_page(target, checkpoint, page)
                .await?;
            if checkpoint.cursor.is_none() {
                return Ok(());
            }
        }
        self.store.history_retry(scan, None, 300).await?;
        Ok(())
    }

    async fn follow_library(
        &self,
        user_id: Uuid,
        library_id: Uuid,
    ) -> Result<(), ApplicationError> {
        let target = self.target(user_id, library_id).await?;
        let profile = self.profile(&target).await?;
        if profile.follow.is_none() {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderUnsupported,
                "Library uses periodic scans",
            ));
        }
        let mut events = self.gateway.follow(&target).await.map_err(provider_error)?;
        while let Some(signal) = events.next().await {
            self.signal(&target, signal.map_err(provider_error)?)
                .await?;
        }
        Ok(())
    }

    pub async fn callback(&self, key: Uuid, callback: Callback) -> Result<u16, ApplicationError> {
        let libraries = self.store.callback_libraries(key).await?;
        let Some(target) = libraries.first() else {
            return Ok(404);
        };
        let (status, signals) = self
            .gateway
            .callback(target, callback)
            .await
            .map_err(provider_error)?;
        if (200..300).contains(&status) {
            for signal in signals {
                if let Some(target) = libraries
                    .iter()
                    .find(|target| target.namespace == signal.namespace && target.key == signal.key)
                {
                    self.signal(target, signal).await?;
                }
            }
        }
        Ok(status)
    }

    async fn signal(
        &self,
        target: &LibraryTarget,
        signal: ChangeSignal,
    ) -> Result<(), ApplicationError> {
        if signal.namespace != target.namespace || signal.key != target.key {
            return Ok(());
        }
        if !signal.events.is_empty() {
            self.store.record_events(target, &signal.events).await?;
        }
        let complete = if signal.items.is_empty() {
            true
        } else {
            match self.refresh_items(target, signal.items).await {
                Ok(complete) => complete,
                Err(error) => {
                    tracing::debug!(library.id = %target.id, %error, "item refresh deferred to a scan");
                    false
                }
            }
        };
        if signal.rescan || !complete {
            self.store.queue_signal(target).await?;
        }
        Ok(())
    }

    async fn refresh_items(
        &self,
        target: &LibraryTarget,
        keys: Vec<String>,
    ) -> Result<bool, ApplicationError> {
        let profile = self.profile(target).await?;
        let mut items = self
            .gateway
            .get_items(target, keys.clone())
            .await
            .map_err(provider_error)?;
        let mut complete = true;
        for key in keys {
            match items.remove(&key) {
                Some(ItemResult::Found(mut item)) if item.key == key => {
                    profile.apply_to(&mut item);
                    self.store.record(target, &item).await?;
                }
                Some(ItemResult::Absent) => self.store.retire(target, &key).await?,
                _ => complete = false,
            }
        }
        Ok(complete)
    }

    pub async fn target(
        &self,
        user_id: Uuid,
        library_id: Uuid,
    ) -> Result<LibraryTarget, ApplicationError> {
        self.store.require_ownership(user_id, library_id).await?;
        Ok(self.store.target(library_id).await?)
    }
}

pub(crate) fn provider_error(
    error: crate::adapters::provider::library::GatewayError,
) -> ApplicationError {
    use trakkin_provider_sdk::{ClientError, common::Failure};

    use crate::adapters::provider::{ProviderProcessError, library::GatewayError};
    match error {
        GatewayError::Random(error) => error.into(),
        GatewayError::Call(ClientError::Request(error)) => {
            Failure::invalid(error.to_string()).into()
        }
        GatewayError::Call(ClientError::Response(error)) => Failure::from(error).into(),
        GatewayError::Call(ClientError::Provider(failure)) => failure.into(),
        GatewayError::Call(ClientError::Transport(status)) => {
            ProviderProcessError::Rpc(status).into()
        }
        GatewayError::Admission(_) => ApplicationError::new(
            ApplicationErrorCode::ProviderUnavailable,
            "Provider session unavailable",
        ),
        GatewayError::Invalid(message) => {
            ApplicationError::new(ApplicationErrorCode::InvalidProviderData, message)
        }
    }
}
