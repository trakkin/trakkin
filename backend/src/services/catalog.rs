use std::{collections::BTreeSet, sync::Arc};

use trakkin_provider_sdk::library::MAXIMUM_PAGE_SIZE;

use crate::{
    adapters::provider::library::Gateway,
    error::{ApplicationError, ApplicationErrorCode},
    storage::catalog::{CatalogStore, Scan},
};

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
                .gateway
                .list_items(&target, cursor, MAXIMUM_PAGE_SIZE)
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
}

pub(crate) fn provider_error(error: crate::adapters::provider::library::Error) -> ApplicationError {
    use trakkin_provider_sdk::library::ClientError;

    use crate::{
        adapters::provider::{AdapterProcessError, library::Error},
        error::IntoApplicationError,
    };
    match error {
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
