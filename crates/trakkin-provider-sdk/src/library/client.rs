use std::time::Duration;

use tonic::{
    Request,
    codegen::{Body, Bytes, StdError},
    transport::Channel,
};

use super::{additions::Additions, *};
use crate::{LaunchToken, codec::Wire};

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error(transparent)]
    Provider(#[from] Failure),
    #[error(transparent)]
    Transport(#[from] tonic::Status),
}

#[derive(Clone)]
pub struct Client<T = Channel> {
    client: library_service_client::LibraryServiceClient<T>,
    token: LaunchToken,
    timeout: Duration,
    bulk: Duration,
    mutation: Duration,
}

macro_rules! method {
    (
        $method:ident, $request:ident, $response:ident, $timeout:ident,
        ($($field:ident: $ty:ty),*) -> $output:ty, $validate:expr
    ) => {
        pub async fn $method(
            &mut self,
            source: Key,
            request_id: impl Into<String>,
            $($field: $ty),*
        ) -> std::result::Result<$output, ClientError> {
            use $response::Outcome;

            source.validate()?;
            let validate = $validate;
            let timeout = self.$timeout;
            let context = Context::with_timeout(request_id, timeout)?;
            let mut request = Request::new($request {
                context: Some(context.into_wire()),
                source: Some(source),
                $($field),*
            });
            self.token.apply(&mut request);
            request.set_timeout(timeout);
            let response = tokio::time::timeout(timeout, self.client.$method(request))
                .await
                .map_err(|_| tonic::Status::deadline_exceeded("library deadline elapsed"))??
                .into_inner();
            match response.outcome {
                Some(Outcome::Result(mut value)) => {
                    value.drop_unknown();
                    validate(&mut value)?;
                    Ok(value)
                }
                Some(Outcome::Failure(failure)) => Err(Failure::from_wire(failure)?.into()),
                None => Err(tonic::Status::data_loss("missing library outcome").into()),
            }
        }
    };
}

impl<T> Client<T>
where
    T: tonic::client::GrpcService<tonic::body::Body>,
    T::Error: Into<StdError>,
    T::ResponseBody: Body<Data = Bytes> + Send + 'static,
    <T::ResponseBody as Body>::Error: Into<StdError> + Send,
{
    pub fn new(channel: T, token: LaunchToken, timeout: Duration) -> Self {
        let client = library_service_client::LibraryServiceClient::new(channel)
            .max_decoding_message_size(MAXIMUM_MESSAGE_BYTES)
            .max_encoding_message_size(MAXIMUM_MESSAGE_BYTES);
        Self {
            client,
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

    method!(describe, DescribeRequest, describe_response, timeout,
        () -> Profile, validation::profile
    );

    method!(list_items, ListItemsRequest, list_items_response, bulk,
        (cursor: Option<String>, limit: u32) -> ItemPage, {
            validation::page_request(cursor.as_deref(), limit)?;
            let previous = cursor.clone();
            move |page: &ItemPage| validation::item_page(page, limit, previous.as_deref())
        }
    );

    method!(get_items, GetItemsRequest, get_items_response, bulk, (keys: Vec<String>) -> Items, {
        validation::keys(&keys)?;
        let requested = keys.clone();
        move |items: &Items| validation::item_results(&requested, items)
    });

    method!(lookup, LookupRequest, lookup_response, bulk, (references: Vec<String>) -> Matches, {
        validation::references(&references)?;
        let requested = references.clone();
        move |matches: &Matches| validation::matches(&requested, matches)
    });

    method!(list_events, ListEventsRequest, list_events_response, bulk,
        (cursor: Option<String>, limit: u32, since: Option<crate::Timestamp>, replay_cursor: Option<String>) -> EventPage, {
            validation::page_request(cursor.as_deref(), limit)?;
            validation::validate_cursor(replay_cursor.as_deref())?;
            let previous = cursor.clone();
            move |page: &EventPage| validation::event_page(page, previous.as_deref(), limit)
        }
    );

    method!(get_event, GetEventRequest, get_event_response, bulk,
        (item: String, native_id: String) -> Event, {
            validation::receipt_request(&item, &native_id)?;
            let requested_item = item.clone();
            let requested_id = native_id.clone();
            move |event: &Event| validation::receipt(&requested_item, &requested_id, event)
        }
    );

    pub async fn follow(
        &mut self,
        source: Key,
        cursor: Option<String>,
    ) -> std::result::Result<tonic::Streaming<FollowResponse>, ClientError> {
        source.validate()?;
        validation::validate_cursor(cursor.as_deref())?;
        let context = Context::with_timeout("follow", self.timeout)?;
        let mut request = Request::new(FollowRequest {
            context: Some(context.into_wire()),
            source: Some(source),
            cursor,
        });
        self.token.apply(&mut request);
        Ok(
            tokio::time::timeout(self.timeout, self.client.follow(request))
                .await
                .map_err(|_| {
                    tonic::Status::deadline_exceeded("library follow stream did not open")
                })??
                .into_inner(),
        )
    }

    pub async fn callback(
        &mut self,
        mut request: CallbackRequest,
    ) -> std::result::Result<CallbackResponse, ClientError> {
        request.context = Some(Context::with_timeout("callback", self.timeout)?.into_wire());
        let mut request = Request::new(request);
        self.token.apply(&mut request);
        request.set_timeout(self.timeout);
        let response = tokio::time::timeout(self.timeout, self.client.callback(request))
            .await
            .map_err(|_| tonic::Status::deadline_exceeded("callback deadline elapsed"))??
            .into_inner();
        if !(200..=599).contains(&response.status)
            || response.headers.len() > 128
            || response.signals.len() > MAXIMUM_PAGE_SIZE as usize
        {
            return Err(tonic::Status::data_loss("invalid callback reply").into());
        }
        response.signals.iter().try_for_each(validation::signal)?;
        Ok(response)
    }

    method!(write, WriteRequest, write_response, mutation, (writes: Vec<Write>) -> Writes, {
        let keys = validation::writes(&writes)?;
        move |result: &mut Writes| validation::write_results(&keys, result)
    });
}
