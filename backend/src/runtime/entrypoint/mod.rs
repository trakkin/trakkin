mod configuration;
mod healthcheck;
mod offline;

use std::{env, future::IntoFuture, io, path::Path, pin::pin, process::ExitCode, time::Duration};

use thiserror::Error;
use time::OffsetDateTime;
use tokio::{net::TcpListener, sync::oneshot, time::timeout};
use tracing::{debug, error, info, warn};

use super::{
    backup::BackupError,
    diagnostics,
    host::{Host, HostError},
    key_rotation::KeyRotationError,
};
use crate::http;
#[cfg(not(feature = "embedded-database"))]
use crate::storage::database::DatabaseError;
use configuration::{Configuration, ConfigurationError};
pub(super) use healthcheck::LISTENER;
use offline::Command;

const HTTP_SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_secs(5);

#[derive(Debug, Error)]
enum MainError {
    #[error("healthcheck failed: {0}")]
    Healthcheck(#[source] io::Error),
    #[error(transparent)]
    KeyRotation(#[from] KeyRotationError),
    #[error(transparent)]
    Backup(#[from] BackupError),
    #[error(transparent)]
    Configuration(#[from] ConfigurationError),
    #[error(transparent)]
    Host(#[from] HostError),
    #[error("logging initialization failed: {0}")]
    Logging(#[source] io::Error),
    #[error("HTTP server failed: {0}")]
    Server(#[from] io::Error),
}

pub async fn run_from_environment() -> ExitCode {
    let result = match Command::parse(&env::args_os().skip(1).collect::<Vec<_>>()) {
        Ok(command) => command.execute().await,
        Err(error) => Err(error.into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if !matches!(&error, MainError::Host(_) | MainError::Server(_)) {
                eprintln!("trakkin failed during {}: {error}", error.stage());
            }
            ExitCode::FAILURE
        }
    }
}

async fn run(restore: bool) -> Result<(), MainError> {
    let configuration = Configuration::load(restore)?;
    let logging_directory = configuration.data_directory.clone();
    let _logging = tokio::task::spawn_blocking(move || diagnostics::initialize(&logging_directory))
        .await
        .map_err(|error| MainError::Logging(io::Error::other(error)))?
        .map_err(MainError::Logging)?;
    let database_mode = if configuration.database_url.is_some() {
        "external"
    } else {
        "embedded"
    };
    debug!(
        database.mode = database_mode,
        "loaded runtime configuration"
    );
    info!(
        version = env!("CARGO_PKG_VERSION"),
        database.mode = database_mode,
        "starting Trakkin"
    );
    let result = run_configured(configuration).await;
    match &result {
        Ok(()) => info!("Trakkin stopped"),
        Err(error) => error!(
            error.stage = error.stage(),
            error.message = %error,
            "Trakkin stopped with an error"
        ),
    }
    result
}

async fn run_configured(configuration: Configuration) -> Result<(), MainError> {
    let started_at = OffsetDateTime::now_utc();
    let host = match configuration.database_url.as_deref() {
        Some(database_url) => Host::connect(database_url, started_at).await?,
        None => start_embedded_host(&configuration.data_directory, started_at).await?,
    };
    if configuration.restore {
        let restore = host.prepare_restore(&configuration.data_directory).await;
        let shutdown = host.shutdown().await;
        restore?;
        shutdown?;
        info!(
            "Restore complete. Restart Trakkin and refresh your provider sources before reconnecting."
        );
        return Ok(());
    }
    let (listener, instance) = match async {
        let mut instance = host
            .instance(
                &configuration.data_directory,
                configuration.public_url,
                configuration.bind_address,
                &configuration.auth,
            )
            .await?;
        let listener = TcpListener::bind(instance.bind_address).await?;
        instance.bind_address = listener.local_addr()?;
        if configuration
            .bind_address
            .is_none_or(|address| address.port() == 0)
        {
            healthcheck::publish(&configuration.data_directory, instance.bind_address)?;
        }
        Ok::<_, MainError>((listener, instance))
    }
    .await
    {
        Ok(bound) => bound,
        Err(error) => {
            error!(startup.stage = "listener_bind", "Trakkin startup failed");
            let _ = host.shutdown().await.inspect_err(|error| {
                tracing::error!(%error, "database cleanup after startup failure failed");
            });
            return Err(error);
        }
    };
    info!(bind.address = %instance.bind_address, startup.stage = "listener_bound", "HTTP listener bound");
    let mut runtime = host
        .into_runtime(
            &configuration.data_directory,
            configuration.provider_runtime_directory.path(),
            configuration.connection_master_key,
            configuration.auth,
            instance,
        )
        .await
        .inspect_err(|_| {
            error!(
                startup.stage = "runtime_initialize",
                "Trakkin startup failed"
            );
        })?;
    let router = http::router(runtime.application(), configuration.data_directory);
    info!(startup.stage = "server_started", "HTTP server started");
    let (server, worker_failure) = {
        let (stop_server, server_shutdown) = oneshot::channel();
        let mut server = pin!(
            axum::serve(listener, router)
                .with_graceful_shutdown(async {
                    let _ = server_shutdown.await;
                })
                .into_future()
        );
        tokio::select! {
            result = &mut server => (result, None),
            failure = async {
                tokio::select! {
                    () = shutdown_signal() => None,
                    error = runtime.wait_for_worker_failure() => Some(error),
                }
            } => {
                if let Some(error) = &failure {
                    error!(%error, "stopping host after a background worker failed");
                }
                runtime.begin_shutdown();
                let _ = stop_server.send(());
                let drained = timeout(HTTP_SHUTDOWN_GRACE_PERIOD, server).await.unwrap_or_else(|_| {
                    warn!(shutdown.stage = "http_server", "HTTP drain deadline exceeded");
                    Ok(())
                });
                (drained, failure)
            }
        }
    };
    let shutdown = runtime.shutdown().await;
    if server.is_err() {
        error!(
            shutdown.stage = "http_server",
            "HTTP server stopped with an error"
        );
    }
    if shutdown.is_err() {
        error!(shutdown.stage = "host_runtime", "host shutdown failed");
    }
    if let Some(error) = worker_failure {
        return Err(HostError::from(error).into());
    }
    server?;
    shutdown?;
    Ok(())
}

#[cfg(feature = "embedded-database")]
async fn start_embedded_host(
    data_directory: &Path,
    started_at: OffsetDateTime,
) -> Result<Host, HostError> {
    Host::start(data_directory, started_at).await
}

#[cfg(not(feature = "embedded-database"))]
async fn start_embedded_host(
    _data_directory: &Path,
    _started_at: OffsetDateTime,
) -> Result<Host, HostError> {
    Err(DatabaseError::EmbeddedDatabaseDisabled.into())
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        let terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate());
        match terminate {
            Ok(mut terminate) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = terminate.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

impl MainError {
    fn stage(&self) -> &'static str {
        match self {
            Self::Healthcheck(_) => "healthcheck",
            Self::KeyRotation(_) => "key_rotation",
            Self::Backup(_) => "backup",
            Self::Configuration(_) => "configuration",
            Self::Host(_) => "host_runtime",
            Self::Logging(_) => "logging",
            Self::Server(_) => "http_server",
        }
    }
}
