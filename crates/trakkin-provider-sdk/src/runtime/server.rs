use std::{
    io::{self, Write},
    sync::Arc,
};

use tokio::net::TcpListener;
use tokio_stream::wrappers::TcpListenerStream;
use tonic::{service::interceptor::InterceptedService, transport::Server};

use super::{InvalidLaunchToken, LaunchToken};
use crate::{
    bootstrap::*,
    control::{ProviderControl, Service},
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

pub async fn serve_provider<T, W>(
    launch: &LaunchRequest,
    provider: T,
    mut ready_writer: W,
) -> Result<(), ServeError>
where
    T: ProviderControl + LibraryProvider,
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
    let authenticate = token.interceptor();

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
            ControlServiceServer::new(Service::new(Arc::clone(&provider))),
            authenticate.clone(),
        ))
        .add_service(InterceptedService::new(
            LibraryServiceServer::new(library::Service::new(provider))
                .max_encoding_message_size(library::MAXIMUM_MESSAGE_BYTES)
                .max_decoding_message_size(library::MAXIMUM_MESSAGE_BYTES),
            authenticate,
        ))
        .serve_with_incoming(TcpListenerStream::new(listener))
        .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_routes_are_scoped_to_provider_services() {
        for (path, route) in [
            (
                "/trakkin.control.v1.ControlService/OpenConnection",
                ("trakkin.control.v1.ControlService", "OpenConnection"),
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
                "/trakkin.control.v1.ControlServiceX/OpenConnection",
                ("Unknown", "Unknown"),
            ),
        ] {
            assert_eq!(rpc_route(path), route, "{path}");
        }
    }
}
