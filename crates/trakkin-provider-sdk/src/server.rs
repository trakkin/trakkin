use std::{error::Error, future::Future, io, net::Ipv4Addr, process::ExitCode};

use serde::de::DeserializeOwned;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader, stdin},
    net::TcpListener,
};
use tokio_stream::wrappers::TcpListenerStream;
use tonic::{service::interceptor::InterceptedService, transport::Server};

use crate::{
    Launch, LaunchToken, LibraryProvider,
    library::{LibraryServiceServer, Service},
};

pub async fn run_provider<S, T>(create: impl FnOnce(S) -> Result<T, Box<dyn Error>>) -> ExitCode
where
    S: DeserializeOwned,
    T: LibraryProvider,
{
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(io::stderr)
        .init();

    match run(create).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            tracing::error!(%error, "provider stopped");
            ExitCode::FAILURE
        }
    }
}

async fn run<S, T>(
    create: impl FnOnce(S) -> Result<T, Box<dyn Error>>,
) -> Result<(), Box<dyn Error>>
where
    S: DeserializeOwned,
    T: LibraryProvider,
{
    let mut input = BufReader::new(stdin());
    let mut line = String::new();
    input.read_line(&mut line).await?;
    let launch: Launch<S> = serde_json::from_str(&line)?;
    let token = LaunchToken::new(&launch.token)?;
    let provider = create(launch.settings)?;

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

pub async fn serve_provider<T: LibraryProvider>(
    listener: TcpListener,
    token: &LaunchToken,
    provider: T,
    stopped: impl Future<Output = ()>,
) -> Result<(), tonic::transport::Error> {
    Server::builder()
        .add_service(InterceptedService::new(
            LibraryServiceServer::new(Service(provider)),
            token.interceptor(),
        ))
        .serve_with_incoming_shutdown(TcpListenerStream::new(listener), stopped)
        .await
}
