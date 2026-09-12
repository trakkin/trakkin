use std::sync::Arc;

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
    async fn list_items(
        &self,
        request: Request<ListItemsRequest>,
    ) -> std::result::Result<Response<ListItemsResponse>, RpcStatus> {
        let ListItemsRequest { source, cursor } = request.into_inner();
        let result = self
            .provider
            .list_items(source.unwrap_or_default(), cursor)
            .await;
        response!(ListItemsResponse, list_items_response, result)
    }

    async fn lookup(
        &self,
        request: Request<LookupRequest>,
    ) -> std::result::Result<Response<LookupResponse>, RpcStatus> {
        let LookupRequest { source, references } = request.into_inner();
        let result = self
            .provider
            .lookup(source.unwrap_or_default(), references)
            .await
            .map(|items| Items { items });
        response!(LookupResponse, lookup_response, result)
    }

    async fn write(
        &self,
        request: Request<WriteRequest>,
    ) -> std::result::Result<Response<WriteResponse>, RpcStatus> {
        let WriteRequest { source, write } = request.into_inner();
        let result = self
            .provider
            .write(source.unwrap_or_default(), write.unwrap_or_default())
            .await;
        response!(WriteResponse, write_response, result)
    }
}
