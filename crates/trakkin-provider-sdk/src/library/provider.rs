use std::pin::Pin;

use tokio_stream::Stream;

use super::{
    CallbackRequest, CallbackResponse, Event, EventPage, Failure, ItemPage, Items, Key, Matches,
    Profile, Result, Signal, Write, Writes,
};
use crate::Timestamp;

pub type SignalStream = Pin<Box<dyn Stream<Item = Result<Signal>> + Send>>;

/// What Trakkin asks of a provider to read, follow and change a library.
#[tonic::async_trait]
pub trait LibraryProvider: Send + Sync + 'static {
    async fn describe(&self, _library: Key) -> Result<Profile> {
        Err(Failure::unsupported())
    }

    async fn list_items(
        &self,
        _library: Key,
        _cursor: Option<String>,
        _limit: u32,
    ) -> Result<ItemPage> {
        Err(Failure::unsupported())
    }

    async fn get_items(&self, _library: Key, _keys: Vec<String>) -> Result<Items> {
        Err(Failure::unsupported())
    }

    async fn lookup(&self, _library: Key, _references: Vec<String>) -> Result<Matches> {
        Err(Failure::unsupported())
    }

    async fn list_events(
        &self,
        _library: Key,
        _cursor: Option<String>,
        _limit: u32,
        _since: Option<Timestamp>,
        _replay_cursor: Option<String>,
    ) -> Result<EventPage> {
        Err(Failure::unsupported())
    }

    async fn get_event(&self, _library: Key, _item: String, _native_id: String) -> Result<Event> {
        Err(Failure::unsupported())
    }

    async fn write(&self, _library: Key, _writes: Vec<Write>) -> Result<Writes> {
        Err(Failure::unsupported())
    }

    async fn follow(&self, _library: Key, _cursor: Option<String>) -> Result<SignalStream> {
        Err(Failure::unsupported())
    }

    async fn callback(&self, _request: CallbackRequest) -> Result<CallbackResponse> {
        Err(Failure::unsupported())
    }
}
