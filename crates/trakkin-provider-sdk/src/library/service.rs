use std::{future::Future, pin::Pin, sync::Arc};

use futures_util::StreamExt;
use tokio_stream::Stream;
use tokio_util::sync::CancellationToken;
use tonic::{Request, Response, Status as RpcStatus};

use super::*;
use crate::codec::Wire;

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

tokio::task_local! {
    static DEADLINE: tokio::time::Instant;
}

pub fn remaining_budget() -> Option<std::time::Duration> {
    DEADLINE
        .try_with(|end| end.saturating_duration_since(tokio::time::Instant::now()))
        .ok()
}

pub fn require_budget(minimum: std::time::Duration) -> Result<()> {
    if remaining_budget().is_some_and(|left| left < minimum) {
        return Err(Failure::new(
            FailureKind::Unavailable,
            "Insufficient time for another native mutation",
        ));
    }
    Ok(())
}

async fn with_deadline<T, R>(
    context: Option<<Context as Wire>::Proto>,
    source: Option<Key>,
    call: impl FnOnce(Key) -> R,
) -> Result<T>
where
    R: Future<Output = Result<T>>,
{
    let context = crate::codec::required::<Context>(context)?;
    let source = source.ok_or_else(|| Failure::invalid("missing source key"))?;
    source.validate()?;
    let deadline = tokio::time::Instant::now()
        .checked_add(context.remaining()?)
        .ok_or_else(|| Failure::invalid("invalid library deadline"))?;
    tokio::time::timeout_at(deadline, DEADLINE.scope(deadline, call(source)))
        .await
        .map_err(|_| Failure::new(FailureKind::Unavailable, "library request timed out"))?
}

macro_rules! response {
    ($ty:ident, $module:ident, $result:expr) => {{
        use $module::Outcome;
        let outcome = match $result {
            Ok(value) => Outcome::Result(value),
            Err(failure) => Outcome::Failure(failure.into_wire()),
        };
        Ok(Response::new($ty {
            outcome: Some(outcome),
        }))
    }};
}

#[tonic::async_trait]
impl<T: LibraryProvider> library_service_server::LibraryService for Service<T> {
    async fn describe(
        &self,
        request: Request<DescribeRequest>,
    ) -> std::result::Result<Response<DescribeResponse>, RpcStatus> {
        let request = request.into_inner();
        let result = with_deadline(request.context, request.source, |source| async move {
            let profile = self.provider.describe(source).await?;
            validation::profile(&profile)?;
            Ok(profile)
        })
        .await;
        response!(DescribeResponse, describe_response, result)
    }

    async fn list_items(
        &self,
        request: Request<ListItemsRequest>,
    ) -> std::result::Result<Response<ListItemsResponse>, RpcStatus> {
        let ListItemsRequest {
            context,
            source,
            cursor,
            limit,
        } = request.into_inner();
        let result = with_deadline(context, source, |source| async move {
            validation::page_request(cursor.as_deref(), limit)?;
            let page = self
                .provider
                .list_items(source, cursor.clone(), limit)
                .await?;
            validation::item_page(&page, limit, cursor.as_deref())?;
            Ok(page)
        })
        .await;
        response!(ListItemsResponse, list_items_response, result)
    }

    async fn get_items(
        &self,
        request: Request<GetItemsRequest>,
    ) -> std::result::Result<Response<GetItemsResponse>, RpcStatus> {
        let GetItemsRequest {
            context,
            source,
            keys,
        } = request.into_inner();
        let result = with_deadline(context, source, |source| async move {
            validation::keys(&keys)?;
            let items = self.provider.get_items(source, keys.clone()).await?;
            validation::item_results(&keys, &items)?;
            Ok(items)
        })
        .await;
        response!(GetItemsResponse, get_items_response, result)
    }

    async fn lookup(
        &self,
        request: Request<LookupRequest>,
    ) -> std::result::Result<Response<LookupResponse>, RpcStatus> {
        let LookupRequest {
            context,
            source,
            references,
        } = request.into_inner();
        let result = with_deadline(context, source, |source| async move {
            validation::references(&references)?;
            let matches = self.provider.lookup(source, references.clone()).await?;
            validation::matches(&references, &matches)?;
            Ok(matches)
        })
        .await;
        response!(LookupResponse, lookup_response, result)
    }

    async fn get_event(
        &self,
        request: Request<GetEventRequest>,
    ) -> std::result::Result<Response<GetEventResponse>, RpcStatus> {
        let GetEventRequest {
            context,
            source,
            item,
            native_id,
        } = request.into_inner();
        let result = with_deadline(context, source, |source| async move {
            validation::receipt_request(&item, &native_id)?;
            let event = self
                .provider
                .get_event(source, item.clone(), native_id.clone())
                .await?;
            validation::receipt(&item, &native_id, &event)?;
            Ok(event)
        })
        .await;
        response!(GetEventResponse, get_event_response, result)
    }

    async fn list_events(
        &self,
        request: Request<ListEventsRequest>,
    ) -> std::result::Result<Response<ListEventsResponse>, RpcStatus> {
        let ListEventsRequest {
            context,
            source,
            cursor,
            limit,
            since,
            replay_cursor,
        } = request.into_inner();
        let result = with_deadline(context, source, |source| async move {
            validation::page_request(cursor.as_deref(), limit)?;
            if let Some(since) = since {
                crate::common::time::timestamp_milliseconds(since)?;
            }
            validation::validate_cursor(replay_cursor.as_deref())?;
            let page = self
                .provider
                .list_events(source, cursor.clone(), limit, since, replay_cursor)
                .await?;
            validation::event_page(&page, cursor.as_deref(), limit)?;
            Ok(page)
        })
        .await;
        response!(ListEventsResponse, list_events_response, result)
    }

    type FollowStream =
        Pin<Box<dyn Stream<Item = std::result::Result<FollowResponse, RpcStatus>> + Send>>;

    async fn follow(
        &self,
        request: Request<FollowRequest>,
    ) -> std::result::Result<Response<Self::FollowStream>, RpcStatus> {
        let FollowRequest {
            context,
            source,
            cursor,
        } = request.into_inner();
        let expected = source.clone();
        let stream = self
            .shutdown
            .run_until_cancelled(with_deadline(context, source, |source| async move {
                validation::validate_cursor(cursor.as_deref())?;
                self.provider.follow(source, cursor).await
            }))
            .await
            .ok_or_else(|| RpcStatus::unavailable("provider is shutting down"))?
            .map_err(status)?;
        let stream = stream
            .map(move |signal| {
                let signal = signal.map_err(status)?;
                if signal.source != expected {
                    return Err(RpcStatus::data_loss("signal belongs to another source"));
                }
                validation::signal(&signal).map_err(status)?;
                Ok(FollowResponse {
                    signal: Some(signal),
                })
            })
            .take_until(self.shutdown.clone().cancelled_owned());
        Ok(Response::new(Box::pin(stream)))
    }

    async fn callback(
        &self,
        request: Request<CallbackRequest>,
    ) -> std::result::Result<Response<CallbackResponse>, RpcStatus> {
        let request = request.into_inner();
        let context = crate::codec::required::<Context>(request.context.clone()).map_err(status)?;
        if request.body.len() > 3 * 1024 * 1024 || request.headers.len() > 128 {
            return Err(RpcStatus::resource_exhausted("callback is too large"));
        }
        let response = tokio::time::timeout(
            context.remaining().map_err(status)?,
            self.provider.callback(request),
        )
        .await
        .map_err(|_| RpcStatus::deadline_exceeded("callback deadline elapsed"))?
        .map_err(status)?;
        if !(100..=599).contains(&response.status) || response.headers.len() > 128 {
            return Err(RpcStatus::data_loss("invalid callback response"));
        }
        for signal in &response.signals {
            validation::signal(signal).map_err(status)?;
        }
        Ok(Response::new(response))
    }

    async fn write(
        &self,
        request: Request<WriteRequest>,
    ) -> std::result::Result<Response<WriteResponse>, RpcStatus> {
        let WriteRequest {
            context,
            source,
            writes,
        } = request.into_inner();
        let result = with_deadline(context, source, |source| async move {
            let keys = validation::writes(&writes)?;
            let mut result = self.provider.write(source, writes).await?;
            validation::write_results(&keys, &mut result)?;
            Ok(result)
        })
        .await;
        response!(WriteResponse, write_response, result)
    }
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
