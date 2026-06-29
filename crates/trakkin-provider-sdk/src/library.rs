use std::pin::Pin;

use tokio_stream::{Stream, StreamExt};
use tonic::{Request, Response, Status};

mod wire {
    tonic::include_proto!("trakkin.library.v1");
}

pub use wire::{
    Item, ListItemsRequest, ListItemsResponse,
    library_service_client::LibraryServiceClient,
    library_service_server::{LibraryService, LibraryServiceServer},
};

pub type ItemStream = Pin<Box<dyn Stream<Item = Result<Item, Status>> + Send>>;

#[tonic::async_trait]
pub trait LibraryProvider: Send + Sync + 'static {
    async fn list_items(&self) -> Result<ItemStream, Status>;
}

pub(crate) struct Service<T>(pub(crate) T);

#[tonic::async_trait]
impl<T: LibraryProvider> LibraryService for Service<T> {
    type ListItemsStream = Pin<Box<dyn Stream<Item = Result<ListItemsResponse, Status>> + Send>>;

    async fn list_items(
        &self,
        _: Request<ListItemsRequest>,
    ) -> Result<Response<Self::ListItemsStream>, Status> {
        let items = self.0.list_items().await?;
        Ok(Response::new(Box::pin(
            items.map(|item| Ok(ListItemsResponse { item: Some(item?) })),
        )))
    }
}
