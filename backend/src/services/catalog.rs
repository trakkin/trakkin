use std::{collections::BTreeSet, sync::Arc, time::Duration};

use trakkin_provider_sdk::library::ClientError;

use crate::{
    adapters::provider::{
        AdapterProcessError,
        library::{Error, Gateway, ItemPage, SourceTarget},
    },
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    storage::catalog::{CatalogStore, Scan},
};

const MAXIMUM_WAITS: usize = 3;
const MAXIMUM_WAIT: Duration = Duration::from_secs(120);

#[derive(Clone)]
pub struct CatalogService {
    pub store: CatalogStore,
    pub gateway: Arc<dyn Gateway>,
}

impl CatalogService {
    pub async fn scan_next(&self) -> Result<bool, ApplicationError> {
        let Some(scan) = self.store.claim().await? else {
            return Ok(false);
        };
        match self.read(&scan).await {
            Ok(()) => self.store.complete(&scan).await?,
            Err(error) => self.store.fail(&scan, &error.message).await?,
        }
        Ok(true)
    }

    async fn read(&self, scan: &Scan) -> Result<(), ApplicationError> {
        let target = self.store.target(scan.source_id).await?;
        let mut cursors = BTreeSet::new();
        let mut cursor = None;
        loop {
            let page = self
                .read_page(&target, cursor)
                .await
                .map_err(provider_error)?;
            self.store.record_page(scan, &page.items).await?;
            cursor = page.cursor;
            match &cursor {
                None => return Ok(()),
                Some(cursor) if !cursors.insert(cursor.clone()) => {
                    return Err(ApplicationError::new(
                        ApplicationErrorCode::InvalidProviderData,
                        "the provider repeated a page",
                    ));
                }
                Some(_) => {}
            }
        }
    }

    async fn read_page(
        &self,
        target: &SourceTarget,
        cursor: Option<String>,
    ) -> Result<ItemPage, Error> {
        let mut waits = 0;
        loop {
            let result = self.gateway.list_items(target, cursor.clone()).await;
            let Err(Error::Call(ClientError::Provider(failure))) = &result else {
                return result;
            };
            let Some(delay) = failure.retry.delay() else {
                return result;
            };
            if waits == MAXIMUM_WAITS || delay > MAXIMUM_WAIT {
                return result;
            }
            waits += 1;
            tracing::info!(source = %target.id, ?delay, "waiting before reading on");
            tokio::time::sleep(delay).await;
        }
    }
}

pub(crate) fn provider_error(error: Error) -> ApplicationError {
    match error {
        Error::Call(ClientError::Provider(failure)) => failure.into_application_error(),
        Error::Call(ClientError::Transport(status)) => {
            AdapterProcessError::Rpc(status).into_application_error()
        }
        Error::Admission(_) => ApplicationError::new(
            ApplicationErrorCode::ProviderUnavailable,
            "Provider session unavailable",
        ),
        Error::Uncertain(_) => {
            ApplicationError::new(ApplicationErrorCode::ProviderUnavailable, error.to_string())
        }
        Error::Invalid(message) => {
            ApplicationError::new(ApplicationErrorCode::InvalidProviderData, message)
        }
    }
}
