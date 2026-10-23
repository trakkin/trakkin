use std::{collections::BTreeSet, sync::Arc};

use trakkin_provider_sdk::library::MAXIMUM_PAGE_SIZE;
use uuid::Uuid;

use crate::{
    adapters::provider::library::{Gateway, ItemResult, SourceTarget},
    error::{ApplicationError, ApplicationErrorCode},
    models::catalog::Profile,
    storage::catalog::{CatalogStore, Scan, ScanStatus},
};

const MAXIMUM_PAGES: usize = 10_000;

// Providers may need a request for each of these, so batches stay small.
const BATCH_SIZE: u32 = 70;

#[derive(Clone)]
pub struct CatalogService {
    pub store: CatalogStore,
    pub gateway: Arc<dyn Gateway>,
}

impl CatalogService {
    pub async fn profile(&self, target: &SourceTarget) -> Result<Profile, ApplicationError> {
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
            self.store.fail(scan.id, &error.message).await?;
        }
        Ok(true)
    }

    pub(crate) async fn scan(&self, scan: &Scan) -> Result<(), ApplicationError> {
        let target = self.store.target(scan.source_id).await?;
        let profile = self.profile(&target).await.ok();
        let mut seen = BTreeSet::new();
        let mut cursor = None;
        let mut keys = BTreeSet::new();
        for _ in 0..MAXIMUM_PAGES {
            let page = self
                .gateway
                .list_items(&target, cursor, MAXIMUM_PAGE_SIZE)
                .await
                .map_err(provider_error)?;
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
            if page.items.len() > MAXIMUM_PAGE_SIZE as usize
                || page.items.iter().any(|item| !keys.insert(item.key.clone()))
            {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::InvalidProviderData,
                    "Catalog page exceeded its limit or repeated an item; absence not established",
                ));
            }
            let mut items = page.items;
            if let Some(profile) = &profile {
                for item in &mut items {
                    profile.apply_to(item);
                }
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
                    let confirmed = self
                        .confirm_unseen(&target, scan.id, profile.as_ref())
                        .await?;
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
                return Ok(());
            }
            cursor = page.cursor;
        }
        Err(ApplicationError::new(
            ApplicationErrorCode::InvalidProviderData,
            "catalog exceeded the scan page limit",
        ))
    }

    async fn confirm_unseen(
        &self,
        target: &SourceTarget,
        scan: Uuid,
        profile: Option<&Profile>,
    ) -> Result<bool, ApplicationError> {
        let mut after = None;
        let mut complete = true;
        for _ in 0..MAXIMUM_PAGES {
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
                    tracing::debug!(source = %target.id, %error, "unseen catalog items could not be confirmed");
                    return Ok(false);
                }
            };
            let mut found = Vec::new();
            let mut absent = Vec::new();
            for key in keys {
                match outcomes.remove(&key) {
                    Some(ItemResult::Found(mut item)) if item.key == key => {
                        if let Some(profile) = profile {
                            profile.apply_to(&mut item);
                        }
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

    pub async fn target(
        &self,
        user_id: Uuid,
        source: Uuid,
    ) -> Result<SourceTarget, ApplicationError> {
        self.store.owns(user_id, source).await?;
        Ok(self.store.target(source).await?)
    }
}

pub(crate) fn provider_error(error: crate::adapters::provider::library::Error) -> ApplicationError {
    use trakkin_provider_sdk::library::ClientError;

    use crate::{
        adapters::provider::{AdapterProcessError, library::Error},
        error::IntoApplicationError,
    };
    match error {
        Error::Random(error) => error.into(),
        Error::Call(ClientError::Provider(failure)) => failure.into_application_error(),
        Error::Call(ClientError::Transport(status)) => {
            AdapterProcessError::Rpc(status).into_application_error()
        }
        Error::Admission(_) => ApplicationError::new(
            ApplicationErrorCode::ProviderUnavailable,
            "Provider session unavailable",
        ),
        Error::Invalid(message) => {
            ApplicationError::new(ApplicationErrorCode::InvalidProviderData, message)
        }
    }
}
