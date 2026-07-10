use std::{pin::Pin, sync::Arc};

use tokio_stream::{Stream, StreamExt};
use tonic::{Request, Response, Status};

mod wire {
    tonic::include_proto!("trakkin.library.v1");
}

pub use wire::{
    CompleteItemRequest, CompleteItemResponse, Item, ListItemsRequest, ListItemsResponse,
    ListSourcesRequest, ListSourcesResponse, LookupRequest, LookupResponse, Source,
    library_service_client::LibraryServiceClient,
    library_service_server::{LibraryService, LibraryServiceServer},
};

pub type ItemStream = Pin<Box<dyn Stream<Item = Result<Item, Status>> + Send>>;

#[tonic::async_trait]
pub trait LibraryProvider: Send + Sync + 'static {
    async fn list_sources(&self) -> Result<Vec<Source>, Status>;

    async fn list_items(&self, source: &str) -> Result<ItemStream, Status>;

    // Finds titles that could be added to the library. References the provider doesn't know are ignored.
    async fn lookup(&self, _source: &str, _references: &[String]) -> Result<Vec<Item>, Status> {
        Ok(Vec::new())
    }

    async fn complete_item(&self, _source: &str, _key: &str) -> Result<(), Status> {
        Err(Status::unimplemented("this library is read-only"))
    }
}

pub(crate) struct Service<T>(pub(crate) Arc<T>);

#[tonic::async_trait]
impl<T: LibraryProvider> LibraryService for Service<T> {
    type ListItemsStream = Pin<Box<dyn Stream<Item = Result<ListItemsResponse, Status>> + Send>>;

    async fn list_sources(
        &self,
        _: Request<ListSourcesRequest>,
    ) -> Result<Response<ListSourcesResponse>, Status> {
        let sources = self.0.list_sources().await?;
        Ok(Response::new(ListSourcesResponse { sources }))
    }

    async fn list_items(
        &self,
        request: Request<ListItemsRequest>,
    ) -> Result<Response<Self::ListItemsStream>, Status> {
        let items = self.0.list_items(&request.get_ref().source).await?;
        Ok(Response::new(Box::pin(
            items.map(|item| Ok(ListItemsResponse { item: Some(item?) })),
        )))
    }

    async fn lookup(
        &self,
        request: Request<LookupRequest>,
    ) -> Result<Response<LookupResponse>, Status> {
        let LookupRequest { source, references } = request.into_inner();
        let items = self.0.lookup(&source, &references).await?;
        Ok(Response::new(LookupResponse { items }))
    }

    async fn complete_item(
        &self,
        request: Request<CompleteItemRequest>,
    ) -> Result<Response<CompleteItemResponse>, Status> {
        let CompleteItemRequest { source, key } = request.into_inner();
        self.0.complete_item(&source, &key).await?;
        Ok(Response::new(CompleteItemResponse {}))
    }
}
