use std::{env, error::Error, io, net::SocketAddr};

use tokio::{
    net::TcpListener,
    signal::{
        self,
        unix::{SignalKind, signal},
    },
};

const DEFAULT_ADDRESS: &str = "127.0.0.1:8725";

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt().init();

    let address: SocketAddr = env::var("TRAKKIN_APP_BIND")
        .unwrap_or_else(|_| DEFAULT_ADDRESS.to_owned())
        .parse()
        .map_err(|error| format!("TRAKKIN_APP_BIND: {error}"))?;
    let listener = TcpListener::bind(address).await?;
    tracing::info!(address = %listener.local_addr()?, "listening");

    axum::serve(listener, trakkin::http::router())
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
