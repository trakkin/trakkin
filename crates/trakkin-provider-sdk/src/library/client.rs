use std::time::Duration;

use tonic::transport::Channel;

use super::{FieldValue, Item, ItemPage};
use crate::{
    LaunchToken,
    common::ClientError,
    wire::{
        call,
        trakkin::library::v1::{
            ListItemsRequest, LookupRequest, WriteRequest,
            library_service_client::LibraryServiceClient, list_items_response, lookup_response,
            write_response,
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

    pub async fn write(
        &mut self,
        source: String,
        item: String,
        fields: Vec<FieldValue>,
    ) -> Result<Item, ClientError> {
        call!(
            self,
            write,
            write_response,
            WriteRequest {
                source,
                item,
                fields
            }
        )
    }
}
