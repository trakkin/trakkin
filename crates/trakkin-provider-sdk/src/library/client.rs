use std::time::Duration;

use tonic::{
    Request,
    codegen::{Body, Bytes, StdError},
    transport::Channel,
};

use super::*;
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
    ($method:ident, $request:ident, $response:ident => $output:ty $(, $field:ident: $ty:ty)*; $timeout:ident, $check:expr) => {
        pub async fn $method(&mut self, source: Key, request_id: impl Into<String>, $($field: $ty),*) -> std::result::Result<$output, ClientError> {
            use $response::Outcome;
            source.validate()?;
            let check=$check;
            let context = Context::with_timeout(request_id, self.$timeout)?;
            let mut request = Request::new($request { context: Some(context.into_wire()), source: Some(source), $($field),* });
            self.token.apply(&mut request);
            request.set_timeout(self.$timeout);
            let response = tokio::time::timeout(self.$timeout, self.client.$method(request))
                .await.map_err(|_| tonic::Status::deadline_exceeded("library deadline elapsed"))??.into_inner();
            match response.outcome {
                Some(Outcome::Result(value)) => Ok(check(value)?),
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

    method!(describe, DescribeRequest, describe_response => Profile; timeout, |profile| {validation::profile(&profile)?;Ok::<_, Failure>(profile)});
    method!(list_items, ListItemsRequest, list_items_response => ItemPage, cursor: Option<String>, limit: u32; bulk, {
        validation::page_request(cursor.as_deref(),limit)?;
        let previous=cursor.clone();
        move |page| {validation::item_page(&page,limit,previous.as_deref())?;Ok::<_, Failure>(page)}
    });
    method!(get_items, GetItemsRequest, get_items_response => Items, keys: Vec<String>; bulk, {
        validation::keys(&keys)?;
        let requested=keys.clone();
        move |result| {validation::item_results(&requested,&result)?;Ok::<_,Failure>(result)}
    });
    method!(lookup, LookupRequest, lookup_response => Matches, references: Vec<String>; bulk, {
        validation::references(&references)?;
        let requested=references.clone();
        move |result| {validation::matches(&requested,&result)?;Ok::<_,Failure>(result)}
    });
    method!(list_events, ListEventsRequest, list_events_response => EventPage, cursor: Option<String>, limit: u32, since: Option<crate::Timestamp>, replay_cursor: Option<String>; bulk, {
        validation::page_request(cursor.as_deref(),limit)?;
        validation::validate_cursor(replay_cursor.as_deref())?;
        let previous=cursor.clone();
        move |page:EventPage| {
            validation::event_page(&page,previous.as_deref(),limit)?;
            Ok::<_,Failure>(page)
        }
    });

    method!(get_event, GetEventRequest, get_event_response => Event, item:String, native_id:String; bulk, {
        validation::receipt_request(&item,&native_id)?;
        let requested=(item.clone(),native_id.clone());
        move |event| {validation::receipt(&requested.0,&requested.1,&event)?; Ok::<_,Failure>(event)}
    });

    pub async fn watch(
        &mut self,
        source: Key,
        cursor: Option<String>,
    ) -> std::result::Result<tonic::Streaming<WatchResponse>, ClientError> {
        source.validate()?;
        validation::validate_cursor(cursor.as_deref())?;
        let context = Context::with_timeout("watch", self.timeout)?;
        let mut request = Request::new(WatchRequest {
            context: Some(context.into_wire()),
            source: Some(source),
            cursor,
        });
        self.token.apply(&mut request);
        Ok(
            tokio::time::timeout(self.timeout, self.client.watch(request))
                .await
                .map_err(|_| tonic::Status::deadline_exceeded("library watch did not open"))??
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

    method!(write, WriteRequest, write_response => Writes, writes: Vec<Write>; mutation, {
        let keys=validation::writes(&writes)?;
        move |mut result| {validation::write_results(&keys,&mut result)?;Ok::<_,Failure>(result)}
    });
}
