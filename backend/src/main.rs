use std::{env, error::Error, io, net::SocketAddr, path::PathBuf, sync::Arc};

use tokio::{
    net::TcpListener,
    signal::{
        self,
        unix::{SignalKind, signal},
    },
};
use trakkin::{connections::Connections, http};

const DEFAULT_ADDRESS: &str = "127.0.0.1:8725";
const DEFAULT_DATA_DIRECTORY: &str = ".trakkin";

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt().init();

    let address: SocketAddr = env::var("TRAKKIN_APP_BIND")
        .unwrap_or_else(|_| DEFAULT_ADDRESS.to_owned())
        .parse()
        .map_err(|error| format!("TRAKKIN_APP_BIND: {error}"))?;
    let data_directory: PathBuf = env::var_os("TRAKKIN_APP_DATA_DIR")
        .unwrap_or_else(|| DEFAULT_DATA_DIRECTORY.into())
        .into();
    let connections = Arc::new(Connections::load(&data_directory)?);

    let listener = TcpListener::bind(address).await?;
    tracing::info!(address = %listener.local_addr()?, "listening");

    axum::serve(listener, http::router(connections))
        .with_graceful_shutdown(stop_signal()?)
        .await?;
    Ok(())
}

fn stop_signal() -> io::Result<impl Future<Output = ()>> {
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = signal::ctrl_c() => {}
            _ = terminate.recv() => {}
        }
    })
}
