use std::{future::Future, pin::Pin, sync::Arc};

use futures_util::StreamExt;
use tokio::time::{Instant, timeout_at};
use tokio_stream::Stream;
use tokio_util::sync::CancellationToken;
use tonic::{Request, Response, Status as RpcStatus};

use super::{
    CallbackRequest, CallbackResponse, Context, DescribeRequest, DescribeResponse, Failure,
    FailureKind, FollowRequest, FollowResponse, GetEventRequest, GetEventResponse, GetItemsRequest,
    GetItemsResponse, Key, LibraryProvider, ListEventsRequest, ListEventsResponse,
    ListItemsRequest, ListItemsResponse, LookupRequest, LookupResponse, Result, WriteRequest,
    WriteResponse, library_service_server::LibraryService, validation,
};
use crate::{
    codec::{RpcResult, required, respond},
    common::{DEADLINE, ValidationError},
    wire::trakkin::common::v1 as wire,
};

pub struct Service<T> {
    provider: Arc<T>,
    shutdown: CancellationToken,
}

impl<T> Service<T> {
    pub fn new(provider: Arc<T>) -> Self {
        Self::with_shutdown(provider, CancellationToken::new())
    }

    pub(crate) fn with_shutdown(provider: Arc<T>, shutdown: CancellationToken) -> Self {
        Self { provider, shutdown }
    }
}

#[tonic::async_trait]
impl<T: LibraryProvider> LibraryService for Service<T> {
    type FollowStream =
        Pin<Box<dyn Stream<Item = std::result::Result<FollowResponse, RpcStatus>> + Send>>;

    async fn describe(&self, request: Request<DescribeRequest>) -> RpcResult<DescribeResponse> {
        let DescribeRequest { context, library } = request.into_inner();
        let result = with_deadline(context, library, |library| async move {
            let profile = self.provider.describe(library).await?;
            validation::profile(&profile)?;
            Ok(profile)
        });
        respond(result.await)
    }

    async fn list_items(&self, request: Request<ListItemsRequest>) -> RpcResult<ListItemsResponse> {
        let ListItemsRequest {
            context,
            library,
            cursor,
            limit,
        } = request.into_inner();
        let result = with_deadline(context, library, |library| async move {
            validation::page_request(cursor.as_deref(), limit).map_err(rejected)?;
            let page = self
                .provider
                .list_items(library, cursor.clone(), limit)
                .await?;
            validation::item_page(&page, limit, cursor.as_deref())?;
            Ok(page)
        });
        respond(result.await)
    }

    async fn get_items(&self, request: Request<GetItemsRequest>) -> RpcResult<GetItemsResponse> {
        let GetItemsRequest {
            context,
            library,
            keys,
        } = request.into_inner();
        let result = with_deadline(context, library, |library| async move {
            validation::keys(&keys).map_err(rejected)?;
            let items = self.provider.get_items(library, keys.clone()).await?;
            validation::item_results(&items, &keys)?;
            Ok(items)
        });
        respond(result.await)
    }

    async fn lookup(&self, request: Request<LookupRequest>) -> RpcResult<LookupResponse> {
        let LookupRequest {
            context,
            library,
            references,
        } = request.into_inner();
        let result = with_deadline(context, library, |library| async move {
            validation::references(&references).map_err(rejected)?;
            let matches = self.provider.lookup(library, references.clone()).await?;
            validation::matches(&matches, &references)?;
            Ok(matches)
        });
        respond(result.await)
    }

    async fn list_events(
        &self,
        request: Request<ListEventsRequest>,
    ) -> RpcResult<ListEventsResponse> {
        let ListEventsRequest {
            context,
            library,
            cursor,
            limit,
            since,
            replay_cursor,
        } = request.into_inner();
        let result = with_deadline(context, library, |library| async move {
            validation::event_page_request(
                cursor.as_deref(),
                limit,
                since,
                replay_cursor.as_deref(),
            )
            .map_err(rejected)?;
            let page = self
                .provider
                .list_events(library, cursor.clone(), limit, since, replay_cursor)
                .await?;
            validation::event_page(&page, limit, cursor.as_deref())?;
            Ok(page)
        });
        respond(result.await)
    }

    async fn get_event(&self, request: Request<GetEventRequest>) -> RpcResult<GetEventResponse> {
        let GetEventRequest {
            context,
            library,
            item,
            native_id,
        } = request.into_inner();
        let result = with_deadline(context, library, |library| async move {
            validation::event_request(&item, &native_id).map_err(rejected)?;
            let event = self
                .provider
                .get_event(library, item.clone(), native_id.clone())
                .await?;
            validation::requested_event(&event, &item, &native_id)?;
            Ok(event)
        });
        respond(result.await)
    }

    async fn write(&self, request: Request<WriteRequest>) -> RpcResult<WriteResponse> {
        let WriteRequest {
            context,
            library,
            writes,
        } = request.into_inner();
        let result = with_deadline(context, library, |library| async move {
            let keys = validation::writes(&writes).map_err(rejected)?;
            let writes = self.provider.write(library, writes).await?;
            Ok(validation::write_results(writes, keys)?)
        });
        respond(result.await)
    }

    async fn follow(&self, request: Request<FollowRequest>) -> RpcResult<Self::FollowStream> {
        let FollowRequest {
            context,
            library,
            cursor,
        } = request.into_inner();
        let expected = library.clone();
        let opening = with_deadline(context, library, |library| async move {
            validation::cursor(cursor.as_deref()).map_err(rejected)?;
            self.provider.follow(library, cursor).await
        });
        let signals = self
            .shutdown
            .run_until_cancelled(opening)
            .await
            .ok_or_else(|| RpcStatus::unavailable("provider is shutting down"))?
            .map_err(status)?;
        let responses = signals
            .map(move |signal| {
                let signal = signal.map_err(status)?;
                validation::followed_signal(&signal, expected.as_ref())
                    .map_err(|error| status(error.into()))?;
                Ok(FollowResponse {
                    signal: Some(signal),
                })
            })
            .take_until(self.shutdown.clone().cancelled_owned());
        Ok(Response::new(Box::pin(responses)))
    }

    async fn callback(&self, request: Request<CallbackRequest>) -> RpcResult<CallbackResponse> {
        let request = request.into_inner();
        let deadline = deadline(request.context.clone()).map_err(status)?;
        validation::callback_request(&request)
            .map_err(|error| RpcStatus::resource_exhausted(error.to_string()))?;
        let call = DEADLINE.scope(deadline, self.provider.callback(request));
        let response = timeout_at(deadline, call)
            .await
            .map_err(|_| RpcStatus::deadline_exceeded("callback timed out"))?
            .map_err(status)?;
        validation::callback_response(&response).map_err(|error| status(error.into()))?;
        Ok(Response::new(response))
    }
}

async fn with_deadline<T, R>(
    context: Option<wire::Context>,
    library: Option<Key>,
    call: impl FnOnce(Key) -> R,
) -> Result<T>
where
    R: Future<Output = Result<T>>,
{
    let deadline = deadline(context)?;
    let library = library.ok_or_else(|| rejected(ValidationError::Missing("library")))?;
    library.validate().map_err(rejected)?;
    timeout_at(deadline, DEADLINE.scope(deadline, call(library)))
        .await
        .map_err(|_| {
            Failure::new(
                FailureKind::Unavailable,
                "The provider didn't answer in time.",
            )
        })?
}

fn deadline(context: Option<wire::Context>) -> Result<Instant> {
    let remaining = required::<Context>(context)
        .and_then(|context| context.remaining())
        .map_err(rejected)?;
    Instant::now()
        .checked_add(remaining)
        .ok_or_else(|| rejected(ValidationError::Invalid("request deadline")))
}

fn rejected(error: ValidationError) -> Failure {
    Failure::invalid(error.to_string())
}

fn status(failure: Failure) -> RpcStatus {
    match failure.kind {
        FailureKind::Unsupported => RpcStatus::unimplemented(failure.message),
        FailureKind::InvalidInput => RpcStatus::invalid_argument(failure.message),
        FailureKind::Permission => RpcStatus::permission_denied(failure.message),
        FailureKind::InvalidData => RpcStatus::data_loss(failure.message),
        _ => RpcStatus::unavailable(failure.message),
    }
}
