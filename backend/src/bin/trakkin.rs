use std::{env, error::Error, io, net::SocketAddr, path::PathBuf, sync::Arc};

use tokio::{
    net::TcpListener,
    signal::{
        self,
        unix::{SignalKind, signal},
    },
};
use trakkin::{Application, Configuration, http};

const DEFAULT_ADDRESS: &str = "127.0.0.1:8725";
const DEFAULT_DATA_DIRECTORY: &str = ".trakkin";
const DEFAULT_PROVIDER_DIRECTORY: &str = "providers";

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
    let provider_directory = env::var_os("TRAKKIN_APP_PROVIDER_DIR").map_or_else(
        || data_directory.join(DEFAULT_PROVIDER_DIRECTORY),
        PathBuf::from,
    );
    let listener = TcpListener::bind(address).await?;
    let application = Arc::new(
        Application::start(Configuration {
            data_directory,
            database_url: env::var("TRAKKIN_APP_DATABASE_URL").ok(),
            provider_directory,
        })
        .await?,
    );
    tracing::info!(address = %listener.local_addr()?, "listening");

    let served = axum::serve(listener, http::router(application.clone()))
        .with_graceful_shutdown(stop_signal()?)
        .await;
    if let Some(application) = Arc::into_inner(application) {
        application.shutdown().await?;
    }
    Ok(served?)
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
