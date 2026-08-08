mod client;

use std::sync::Arc;

use tonic::{Request, Response, Status};

pub use crate::wire::trakkin::library::v1::{
    ContentAddress, CounterAddress, Extent, Field, FieldValue, Item, ItemPage, State, Value, Write,
    WriteResult, content_address, field, library_service_server::LibraryServiceServer, value,
    write_result,
};
use crate::{
    common::Failure,
    wire::{
        respond,
        trakkin::library::v1::{
            Items, ListItemsRequest, ListItemsResponse, LookupRequest, LookupResponse,
            WriteRequest, WriteResponse, library_service_server::LibraryService,
            list_items_response, lookup_response, write_response,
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

    // Changes nothing when the item no longer has the expected revision.
    async fn write(&self, _source: &str, _write: Write) -> Result<WriteResult, Failure> {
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

    pub fn counter(reference: impl Into<String>, axis: impl Into<String>) -> Self {
        Self {
            location: Some(content_address::Location::Counter(CounterAddress {
                reference: reference.into(),
                axis: axis.into(),
            })),
        }
    }
}

impl FieldValue {
    pub fn completed(completed: bool) -> Self {
        Self::new(field::Kind::Completed(()), value::Kind::Flag(completed))
    }

    pub fn progress(axis: impl Into<String>, count: u32) -> Self {
        Self::new(
            field::Kind::Progress(axis.into()),
            value::Kind::Count(count),
        )
    }

    fn new(field: field::Kind, value: value::Kind) -> Self {
        Self {
            field: Some(Field { kind: Some(field) }),
            value: Some(Value { kind: Some(value) }),
        }
    }
}

impl WriteResult {
    pub fn applied(item: Item) -> Self {
        Self {
            outcome: Some(write_result::Outcome::Applied(item)),
        }
    }

    pub fn unchanged(item: Item) -> Self {
        Self {
            outcome: Some(write_result::Outcome::Unchanged(item)),
        }
    }

    pub fn conflicted(item: Item) -> Self {
        Self {
            outcome: Some(write_result::Outcome::Conflicted(item)),
        }
    }

    pub fn rejected(failure: Failure) -> Self {
        Self {
            outcome: Some(write_result::Outcome::Rejected(failure.into())),
        }
    }

    // The request was sent, but nothing says whether it arrived.
    pub fn uncertain(failure: Failure) -> Self {
        Self {
            outcome: Some(write_result::Outcome::Uncertain(failure.into())),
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

    async fn write(
        &self,
        request: Request<WriteRequest>,
    ) -> Result<Response<WriteResponse>, Status> {
        let WriteRequest { source, write } = request.into_inner();
        let result = self.0.write(&source, write.unwrap_or_default()).await;
        respond!(WriteResponse, write_response, result)
    }
}
