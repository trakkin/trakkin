use std::{net::SocketAddr, time::Duration};

use tonic::{
    codegen::http,
    transport::{Channel, Endpoint},
};
use tower::{Layer, ServiceExt, util::BoxCloneSyncService};
use tower_http::{classify::GrpcFailureClass, trace::TraceLayer};
use tracing::Span;

use super::ProviderProcessError;

pub type ProviderChannel = BoxCloneSyncService<
    http::Request<tonic::body::Body>,
    http::Response<tonic::body::Body>,
    tonic::transport::Error,
>;

pub(super) async fn connect(
    address: SocketAddr,
    deadline: Duration,
    provider_id: &str,
    process_instance_id: &str,
) -> Result<ProviderChannel, ProviderProcessError> {
    let channel = tokio::time::timeout(
        deadline,
        Endpoint::new(format!("http://{address}"))?.connect(),
    )
    .await
    .map_err(|_| ProviderProcessError::RpcTimeout("connect"))??;
    Ok(instrument_channel(
        channel,
        provider_id,
        process_instance_id,
    ))
}

pub(super) fn instrument_channel(
    channel: Channel,
    provider_id: &str,
    process_instance_id: &str,
) -> ProviderChannel {
    let provider_id = provider_id.to_owned();
    let process_instance_id = process_instance_id.to_owned();
    let layer = TraceLayer::new_for_grpc()
        .make_span_with(move |request: &http::Request<tonic::body::Body>| {
            tracing::info_span!(
                "provider.rpc",
                provider.id = %provider_id,
                process.instance.id = %process_instance_id,
                rpc.method = %request.uri().path()
            )
        })
        .on_request(())
        .on_response(())
        .on_body_chunk(())
        .on_eos(
            |_: Option<&http::HeaderMap>, duration: Duration, _: &Span| {
                tracing::debug!(
                    event.name = "provider.rpc_closed",
                    duration_ms = duration.as_secs_f64() * 1000.0,
                    "provider RPC stream closed"
                );
            },
        )
        .on_failure(|failure: GrpcFailureClass, duration: Duration, _: &Span| {
            tracing::warn!(
                event.name = "provider.rpc_failed",
                error = %failure,
                duration_ms = duration.as_secs_f64() * 1000.0,
                "provider RPC transport failed"
            );
        });
    BoxCloneSyncService::new(
        layer
            .layer(channel)
            .map_response(|response| response.map(tonic::body::Body::new)),
    )
}
