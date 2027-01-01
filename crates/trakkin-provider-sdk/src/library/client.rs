use std::time::Duration;

use tonic::{
    Request, Streaming,
    body::Body as RequestBody,
    client::GrpcService,
    codegen::{Body, Bytes, StdError},
    transport::Channel,
};

use super::{
    CallbackRequest, CallbackResponse, Context, DescribeRequest, Event, EventPage, FollowRequest,
    FollowResponse, GetEventRequest, GetItemsRequest, ItemPage, Items, Key, ListEventsRequest,
    ListItemsRequest, LookupRequest, Matches, Profile, Write, WriteRequest, Writes,
    library_service_client::LibraryServiceClient, validation,
};
use crate::{
    ClientError, LaunchToken, Timestamp,
    client::{accept, authorized, await_response},
    codec::Wire,
    common::{MAX_MESSAGE_BYTES, checked, key},
    wire::trakkin::common::v1 as wire,
};

#[derive(Clone)]
pub struct Client<T = Channel> {
    client: LibraryServiceClient<T>,
    token: LaunchToken,
    timeout: Duration,
    bulk: Duration,
    mutation: Duration,
}

macro_rules! call {
    (
        $self:ident.$method:ident within $timeout:ident,
        $request:ident { $library:ident, $request_id:ident $(, $field:ident)* }
    ) => {{
        let message = $request {
            context: Some(context($request_id, $self.$timeout)?),
            library: Some(requested($library)?),
            $($field,)*
        };
        let request = authorized(message, &$self.token, $self.$timeout);
        await_response($self.$timeout, $self.client.$method(request)).await?
    }};
}

impl<T> Client<T>
where
    T: GrpcService<RequestBody>,
    T::Error: Into<StdError>,
    T::ResponseBody: Body<Data = Bytes> + Send + 'static,
    <T::ResponseBody as Body>::Error: Into<StdError> + Send,
{
    pub fn new(channel: T, token: LaunchToken, timeout: Duration) -> Self {
        Self {
            client: LibraryServiceClient::new(channel)
                .max_decoding_message_size(MAX_MESSAGE_BYTES)
                .max_encoding_message_size(MAX_MESSAGE_BYTES),
            token,
            timeout,
            bulk: timeout,
            mutation: timeout,
        }
    }

    pub fn with_budgets(mut self, bulk: Duration, mutation: Duration) -> Self {
        self.bulk = bulk;
        self.mutation = mutation;
        self
    }

    pub async fn describe(
        &mut self,
        library: Key,
        request_id: impl Into<String>,
    ) -> Result<Profile, ClientError> {
        let response = call!(self.describe within timeout, DescribeRequest { library, request_id });
        accept(response, |profile| checked(profile, validation::profile))
    }

    pub async fn list_items(
        &mut self,
        library: Key,
        request_id: impl Into<String>,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<ItemPage, ClientError> {
        validation::page_request(cursor.as_deref(), limit).map_err(ClientError::Request)?;
        let previous = cursor.clone();
        let response = call!(
            self.list_items within bulk,
            ListItemsRequest { library, request_id, cursor, limit }
        );
        accept(response, |page| {
            checked(page, |page| {
                validation::item_page(page, limit, previous.as_deref())
            })
        })
    }

    pub async fn get_items(
        &mut self,
        library: Key,
        request_id: impl Into<String>,
        keys: Vec<String>,
    ) -> Result<Items, ClientError> {
        validation::keys(&keys).map_err(ClientError::Request)?;
        let requested_keys = keys.clone();
        let response = call!(
            self.get_items within bulk,
            GetItemsRequest { library, request_id, keys }
        );
        accept(response, |items| {
            checked(items, |items| {
                validation::item_results(items, &requested_keys)
            })
        })
    }

    pub async fn lookup(
        &mut self,
        library: Key,
        request_id: impl Into<String>,
        references: Vec<String>,
    ) -> Result<Matches, ClientError> {
        validation::references(&references).map_err(ClientError::Request)?;
        let requested_references = references.clone();
        let response = call!(
            self.lookup within bulk,
            LookupRequest { library, request_id, references }
        );
        accept(response, |matches| {
            checked(matches, |matches| {
                validation::matches(matches, &requested_references)
            })
        })
    }

    pub async fn list_events(
        &mut self,
        library: Key,
        request_id: impl Into<String>,
        cursor: Option<String>,
        limit: u32,
        since: Option<Timestamp>,
        replay_cursor: Option<String>,
    ) -> Result<EventPage, ClientError> {
        validation::event_page_request(cursor.as_deref(), limit, since, replay_cursor.as_deref())
            .map_err(ClientError::Request)?;
        let previous = cursor.clone();
        let response = call!(
            self.list_events within bulk,
            ListEventsRequest { library, request_id, cursor, limit, since, replay_cursor }
        );
        accept(response, |page| {
            checked(page, |page| {
                validation::event_page(page, limit, previous.as_deref())
            })
        })
    }

    pub async fn get_event(
        &mut self,
        library: Key,
        request_id: impl Into<String>,
        item: String,
        native_id: String,
    ) -> Result<Event, ClientError> {
        validation::event_request(&item, &native_id).map_err(ClientError::Request)?;
        let (requested_item, requested_id) = (item.clone(), native_id.clone());
        let response = call!(
            self.get_event within bulk,
            GetEventRequest { library, request_id, item, native_id }
        );
        accept(response, |event| {
            checked(event, |event| {
                validation::requested_event(event, &requested_item, &requested_id)
            })
        })
    }

    pub async fn write(
        &mut self,
        library: Key,
        request_id: impl Into<String>,
        writes: Vec<Write>,
    ) -> Result<Writes, ClientError> {
        let keys = validation::writes(&writes).map_err(ClientError::Request)?;
        let response = call!(
            self.write within mutation,
            WriteRequest { library, request_id, writes }
        );
        accept(response, |writes| validation::write_results(writes, keys))
    }

    /// The timeout only covers opening the stream, which then stays open.
    pub async fn follow(
        &mut self,
        library: Key,
        request_id: impl Into<String>,
        cursor: Option<String>,
    ) -> Result<Streaming<FollowResponse>, ClientError> {
        validation::cursor(cursor.as_deref()).map_err(ClientError::Request)?;
        let mut request = Request::new(FollowRequest {
            context: Some(context(request_id, self.timeout)?),
            library: Some(requested(library)?),
            cursor,
        });
        self.token.apply(&mut request);
        Ok(await_response(self.timeout, self.client.follow(request)).await?)
    }

    pub async fn callback(
        &mut self,
        request_id: impl Into<String>,
        mut request: CallbackRequest,
    ) -> Result<CallbackResponse, ClientError> {
        validation::callback_request(&request).map_err(ClientError::Request)?;
        request.context = Some(context(request_id, self.timeout)?);
        let request = authorized(request, &self.token, self.timeout);
        let response = await_response(self.timeout, self.client.callback(request)).await?;
        checked(response, validation::callback_response).map_err(ClientError::Response)
    }
}

fn context(request_id: impl Into<String>, timeout: Duration) -> Result<wire::Context, ClientError> {
    Context::with_timeout(request_id, timeout)
        .map(Wire::into_wire)
        .map_err(ClientError::Request)
}

fn requested(library: Key) -> Result<Key, ClientError> {
    key(Some(&library), "library").map_err(ClientError::Request)?;
    Ok(library)
}
