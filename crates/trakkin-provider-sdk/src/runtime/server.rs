use std::{
    io::{self, Write},
    sync::Arc,
};

use tokio::net::TcpListener;
use tokio_stream::wrappers::TcpListenerStream;
use tokio_util::sync::CancellationToken;
use tonic::{
    Request, Status,
    service::{Interceptor, interceptor::InterceptedService},
    transport::Server,
};

use super::{InvalidLaunchToken, LaunchToken};
use crate::{
    bootstrap::{
        BOOTSTRAP_VERSION, LaunchMessageError, LaunchRequest, ReadyMessage, write_ready_message,
    },
    common::MAX_MESSAGE_BYTES,
    control::{self, ControlProvider, MAX_RESPONSE_BYTES},
    library::{
        self, LibraryProvider,
        library_service_server::{self, LibraryServiceServer},
    },
    wire::trakkin::control::v1::control_service_server::{self, ControlServiceServer},
};

const SERVICES: [&str; 2] = [
    control_service_server::SERVICE_NAME,
    library_service_server::SERVICE_NAME,
];

#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error(transparent)]
    Launch(#[from] LaunchMessageError),
    #[error(transparent)]
    Token(#[from] InvalidLaunchToken),
    #[error("provider listener failed: {0}")]
    Io(#[from] io::Error),
    #[error("provider gRPC server failed: {0}")]
    Transport(#[from] tonic::transport::Error),
}

pub async fn serve_provider<T, W>(
    launch: &LaunchRequest,
    provider: T,
    mut ready_writer: W,
) -> Result<(), ServeError>
where
    T: ControlProvider + LibraryProvider,
    W: Write,
{
    let bind_address = launch.validate()?;
    let token = LaunchToken::new(&launch.launch_token)?;
    let listener = TcpListener::bind(bind_address).await?;
    let address = listener.local_addr()?;
    let ready = ReadyMessage {
        bootstrap_version: BOOTSTRAP_VERSION,
        process_instance_id: launch.process_instance_id.clone(),
        address: address.to_string(),
        launch_token: launch.launch_token.clone(),
    };
    write_ready_message(&mut ready_writer, &ready)?;
    drop(ready_writer);
    let provider = Arc::new(provider);
    let stopping = CancellationToken::new();
    let admission = admission(&token, stopping.clone());
    let _cancel_on_drop = stopping.clone().drop_guard();

    Server::builder()
        .trace_fn(|request| {
            let (service, method) = rpc_route(request.uri().path());
            tracing::info_span!(
                "provider.rpc",
                rpc.system = "grpc",
                rpc.service = service,
                rpc.method = method
            )
        })
        .add_service(InterceptedService::new(
            ControlServiceServer::new(control::Service::with_shutdown(
                Arc::clone(&provider),
                &launch.process_instance_id,
                stopping.clone(),
            ))
            .max_encoding_message_size(MAX_RESPONSE_BYTES),
            admission.clone(),
        ))
        .add_service(InterceptedService::new(
            LibraryServiceServer::new(library::Service::with_shutdown(provider, stopping.clone()))
                .max_encoding_message_size(MAX_MESSAGE_BYTES)
                .max_decoding_message_size(MAX_MESSAGE_BYTES),
            admission,
        ))
        .serve_with_incoming_shutdown(TcpListenerStream::new(listener), stopping.cancelled_owned())
        .await?;

    Ok(())
}

fn rpc_route(path: &str) -> (&'static str, &str) {
    SERVICES
        .into_iter()
        .find_map(|service| {
            let method = path
                .strip_prefix('/')?
                .strip_prefix(service)?
                .strip_prefix('/')?;
            (!method.is_empty() && !method.contains('/')).then_some((service, method))
        })
        .unwrap_or(("Unknown", "Unknown"))
}

fn shutting_down_status() -> Status {
    Status::unavailable("provider is shutting down")
}

fn admission(token: &LaunchToken, shutdown: CancellationToken) -> impl Interceptor + Clone + use<> {
    let mut authenticate = token.interceptor();
    move |request: Request<()>| {
        let request = authenticate.call(request)?;
        if shutdown.is_cancelled() {
            return Err(shutting_down_status());
        }
        Ok(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admission_authenticates_before_rejecting_requests_during_shutdown() {
        let token = LaunchToken::new("launch-token").unwrap();
        let stopping = CancellationToken::new();
        let mut admit = admission(&token, stopping.clone());
        let mut request = Request::new(());
        token.apply(&mut request);
        assert!(admit.call(request).is_ok());

        stopping.cancel();
        assert_eq!(
            admit.call(Request::new(())).unwrap_err().code(),
            tonic::Code::Unauthenticated
        );
        let mut request = Request::new(());
        token.apply(&mut request);
        assert_eq!(
            admit.call(request).unwrap_err().code(),
            tonic::Code::Unavailable
        );
    }

    #[test]
    fn rpc_routes_are_scoped_to_provider_services() {
        for (path, route) in [
            (
                "/trakkin.control.v1.ControlService/ReadImage",
                ("trakkin.control.v1.ControlService", "ReadImage"),
            ),
            (
                "/trakkin.control.v1.ControlService/FutureMethod",
                ("trakkin.control.v1.ControlService", "FutureMethod"),
            ),
            ("/arbitrary/service/secret-value", ("Unknown", "Unknown")),
            (
                "/trakkin.control.v1.ControlService/Nested/Method",
                ("Unknown", "Unknown"),
            ),
            (
                "/trakkin.control.v1.ControlService/",
                ("Unknown", "Unknown"),
            ),
            (
                "/trakkin.control.v1.ControlServiceX/Health",
                ("Unknown", "Unknown"),
            ),
        ] {
            assert_eq!(rpc_route(path), route, "{path}");
        }
    }
}
