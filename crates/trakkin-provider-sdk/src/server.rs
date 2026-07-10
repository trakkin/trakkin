use std::{error::Error, future::Future, io, net::Ipv4Addr, process::ExitCode, sync::Arc};

use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader, stdin},
    net::TcpListener,
};
use tokio_stream::wrappers::TcpListenerStream;
use tonic::{service::interceptor::InterceptedService, transport::Server};

use crate::{
    Launch, LaunchToken, LibraryProvider, ProviderControl,
    control::{self, ControlServiceServer},
    library::{self, LibraryServiceServer},
};

pub async fn run_provider(provider: impl ProviderControl + LibraryProvider) -> ExitCode {
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(io::stderr)
        .init();

    match run(provider).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "provider stopped");
            ExitCode::FAILURE
        }
    }
}

async fn run(provider: impl ProviderControl + LibraryProvider) -> Result<(), Box<dyn Error>> {
    let mut input = BufReader::new(stdin());
    let mut line = String::new();
    input.read_line(&mut line).await?;
    let launch: Launch = serde_json::from_str(&line)?;
    let token = LaunchToken::new(&launch.token)?;

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    println!("{}", listener.local_addr()?);
    // The host keeps standard input open for as long as it needs the provider.
    serve_provider(listener, &token, provider, async move {
        let mut rest = Vec::new();
        let _ = input.read_to_end(&mut rest).await;
    })
    .await?;
    Ok(())
}

pub async fn serve_provider(
    listener: TcpListener,
    token: &LaunchToken,
    provider: impl ProviderControl + LibraryProvider,
    stopped: impl Future<Output = ()>,
) -> Result<(), tonic::transport::Error> {
    let provider = Arc::new(provider);
    Server::builder()
        .add_service(InterceptedService::new(
            ControlServiceServer::new(control::Service(provider.clone())),
            token.interceptor(),
        ))
        .add_service(InterceptedService::new(
            LibraryServiceServer::new(library::Service(provider)),
            token.interceptor(),
        ))
        .serve_with_incoming_shutdown(TcpListenerStream::new(listener), stopped)
        .await
}
