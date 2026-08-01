mod client;

use std::sync::Arc;

use tonic::{Request, Response, Status};

pub use crate::wire::trakkin::library::v1::{
    ContentAddress, Item, ItemPage, content_address, library_service_server::LibraryServiceServer,
};
use crate::{
    common::Failure,
    wire::{
        respond,
        trakkin::library::v1::{
            CompleteItemRequest, CompleteItemResponse, Items, ListItemsRequest, ListItemsResponse,
            LookupRequest, LookupResponse, complete_item_response,
            library_service_server::LibraryService, list_items_response, lookup_response,
        },
    },
};
pub use client::Client;

#[tonic::async_trait]
pub trait LibraryProvider: Send + Sync + 'static {
    async fn list_items(&self, source: &str, cursor: Option<String>) -> Result<ItemPage, Failure>;

    // Finds titles that could be added to the library. References the provider doesn't know are ignored.
    async fn lookup(&self, _source: &str, _references: &[String]) -> Result<Vec<Item>, Failure> {
        Ok(Vec::new())
    }

    async fn complete_item(&self, _source: &str, _key: &str) -> Result<(), Failure> {
        Err(Failure::unsupported())
    }
}

impl ContentAddress {
    pub fn reference(reference: impl Into<String>) -> Self {
        Self {
            location: Some(content_address::Location::Reference(reference.into())),
        }
    }

    // A selection is written as in a mapping, such as `com.thetvdb://series/1 :: episode(season=1, episode=3)`.
    pub fn selection(selection: impl Into<String>) -> Self {
        Self {
            location: Some(content_address::Location::Selection(selection.into())),
        }
    }
}

pub(crate) struct Service<T>(pub(crate) Arc<T>);

#[tonic::async_trait]
impl<T: LibraryProvider> LibraryService for Service<T> {
    async fn list_items(
        &self,
        request: Request<ListItemsRequest>,
    ) -> Result<Response<ListItemsResponse>, Status> {
        let ListItemsRequest { source, cursor } = request.into_inner();
        let page = self.0.list_items(&source, cursor).await;
        respond!(ListItemsResponse, list_items_response, page)
    }

    async fn lookup(
        &self,
        request: Request<LookupRequest>,
    ) -> Result<Response<LookupResponse>, Status> {
        let LookupRequest { source, references } = request.into_inner();
        let items = self.0.lookup(&source, &references).await;
        let items = items.map(|items| Items { items });
        respond!(LookupResponse, lookup_response, items)
    }

    async fn complete_item(
        &self,
        request: Request<CompleteItemRequest>,
    ) -> Result<Response<CompleteItemResponse>, Status> {
        let CompleteItemRequest { source, key } = request.into_inner();
        let completed = self.0.complete_item(&source, &key).await;
        respond!(CompleteItemResponse, complete_item_response, completed)
    }
}
