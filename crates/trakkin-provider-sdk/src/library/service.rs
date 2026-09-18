use std::{future::Future, sync::Arc};

use tonic::{Request, Response, Status as RpcStatus};

use super::*;
use crate::codec::Wire;

pub struct Service<T> {
    provider: Arc<T>,
}

impl<T> Service<T> {
    pub fn new(provider: Arc<T>) -> Self {
        Self { provider }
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
