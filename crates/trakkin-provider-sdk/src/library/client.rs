use std::time::Duration;

use tonic::transport::Channel;

use super::{Item, ItemPage};
use crate::{
    LaunchToken,
    common::ClientError,
    wire::{
        call,
        trakkin::library::v1::{
            CompleteItemRequest, ListItemsRequest, LookupRequest, complete_item_response,
            library_service_client::LibraryServiceClient, list_items_response, lookup_response,
        },
    },
};

#[derive(Clone)]
pub struct Client {
    client: LibraryServiceClient<Channel>,
    token: LaunchToken,
    timeout: Duration,
}

impl Client {
    pub fn new(channel: Channel, token: LaunchToken, timeout: Duration) -> Self {
        Self {
            client: LibraryServiceClient::new(channel),
            token,
            timeout,
        }
    }

    pub async fn list_items(
        &mut self,
        source: String,
        cursor: Option<String>,
    ) -> Result<ItemPage, ClientError> {
        call!(
            self,
            list_items,
            list_items_response,
            ListItemsRequest { source, cursor }
        )
    }

    pub async fn lookup(
        &mut self,
        source: String,
        references: Vec<String>,
    ) -> Result<Vec<Item>, ClientError> {
        let items = call!(
            self,
            lookup,
            lookup_response,
            LookupRequest { source, references }
        )?;
        Ok(items.items)
    }

    pub async fn complete_item(&mut self, source: String, key: String) -> Result<(), ClientError> {
        call!(
            self,
            complete_item,
            complete_item_response,
            CompleteItemRequest { source, key }
        )
    }
}
