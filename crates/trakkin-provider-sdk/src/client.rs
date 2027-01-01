use std::{future::Future, time::Duration};

use tonic::{Request, Response, Status};

use crate::{
    LaunchToken,
    codec::Outcome,
    common::{Failure, ValidationError},
};

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("invalid provider request: {0}")]
    Request(ValidationError),
    #[error("invalid provider response: {0}")]
    Response(ValidationError),
    #[error(transparent)]
    Provider(#[from] Failure),
    #[error(transparent)]
    Transport(#[from] Status),
}

/// A provider built with a newer SDK can send values that this one doesn't know.
/// Dropping them keeps the rest of its answer usable. Providers still validate their own output.
pub(crate) trait Additions {
    fn drop_unknown(&mut self) {}
}

impl Additions for () {}

pub(crate) fn authorized<T>(message: T, token: &LaunchToken, timeout: Duration) -> Request<T> {
    let mut request = Request::new(message);
    token.apply(&mut request);
    request.set_timeout(timeout);
    request
}

pub(crate) async fn await_response<T>(
    timeout: Duration,
    call: impl Future<Output = Result<Response<T>, Status>>,
) -> Result<T, Status> {
    let response = tokio::time::timeout(timeout, call)
        .await
        .map_err(|_| Status::deadline_exceeded("the provider didn't respond in time"))??;
    Ok(response.into_inner())
}

pub(crate) fn accept<R, T>(
    response: R,
    decode: impl FnOnce(R::Payload) -> Result<T, ValidationError>,
) -> Result<T, ClientError>
where
    R: Outcome<Payload: Additions>,
{
    let mut payload = response.unpack().map_err(ClientError::Response)??;
    payload.drop_unknown();
    decode(payload).map_err(ClientError::Response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_pending_call_expires_as_a_transport_failure() {
        let call = std::future::pending::<Result<Response<()>, Status>>();
        let status = await_response(Duration::from_millis(1), call)
            .await
            .unwrap_err();
        assert_eq!(status.code(), tonic::Code::DeadlineExceeded);
    }
}
