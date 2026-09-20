use std::{io, panic};

use tracing_subscriber::{
    filter::{FilterFn, filter_fn},
    fmt,
    layer::SubscriberExt,
    util::SubscriberInitExt,
};
use uuid::Uuid;

tokio::task_local! {
    static REQUEST_ID: Option<Uuid>;
}

pub fn initialize() -> io::Result<()> {
    let level = std::env::var("TRAKKIN_APP_LOG_LEVEL").unwrap_or_else(|_| "info".into());
    tracing_subscriber::registry()
        .with(log_filter(&level)?)
        .with(fmt::layer().compact().with_writer(io::stderr))
        .try_init()
        .map_err(io::Error::other)?;
    install_panic_hook();
    tracing::info!(
        event.name = "runtime.logging_initialized",
        application.version = env!("CARGO_PKG_VERSION"),
        process.id = std::process::id(),
        runtime.os = std::env::consts::OS,
        runtime.arch = std::env::consts::ARCH,
        runtime.timezone_offset = %chrono::Local::now().offset(),
        logging.level = %level,
        "Diagnostic logging initialized"
    );
    Ok(())
}

pub(crate) fn log_filter(
    level: &str,
) -> io::Result<FilterFn<impl Fn(&tracing::Metadata<'_>) -> bool + use<>>> {
    let level = level.trim().to_ascii_lowercase();
    if !matches!(
        level.as_str(),
        "error" | "warn" | "info" | "debug" | "trace"
    ) {
        return Err(io::Error::other(
            "TRAKKIN_APP_LOG_LEVEL must be error, warn, info, debug, or trace",
        ));
    }
    let level: tracing::Level = level.parse().expect("validated logging level");
    Ok(filter_fn(move |metadata| {
        if metadata.target() == "trakkin" || metadata.target().starts_with("trakkin::") {
            metadata.is_span() || *metadata.level() <= level
        } else {
            *metadata.level() <= tracing::Level::WARN
        }
    }))
}

fn install_panic_hook() {
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        let message = panic
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| panic.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("non-string panic payload");
        let (file, line, column) = panic.location().map_or(("unknown", 0, 0), |location| {
            (location.file(), location.line(), location.column())
        });
        tracing::error!(
            panic.message = message,
            panic.file = file,
            panic.line = line,
            panic.column = column,
            "process panicked"
        );
        default_hook(panic);
    }));
}

pub fn request_id() -> Option<Uuid> {
    REQUEST_ID.try_with(|value| *value).ok().flatten()
}

pub async fn with_request_id<F: std::future::Future>(
    request_id: Option<Uuid>,
    future: F,
) -> F::Output {
    REQUEST_ID.scope(request_id, future).await
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tracing_subscriber::Layer;

    use super::*;

    #[test]
    fn normal_logs_keep_lifecycle_events_and_verbose_logs_still_exclude_dependency_noise() {
        for (level, verbose) in [("info", false), ("debug", true)] {
            let directory = tempfile::tempdir().unwrap();
            let path = directory.path().join("events.jsonl");
            let file = fs::File::create(&path).unwrap();
            let subscriber = tracing_subscriber::registry().with(
                fmt::layer()
                    .json()
                    .with_writer(move || file.try_clone().unwrap())
                    .with_filter(log_filter(level).unwrap()),
            );
            tracing::subscriber::with_default(subscriber, || {
                tracing::info!(target: "trakkin::worker", "Task completed");
                tracing::debug!(target: "trakkin::worker", "Technical detail");
                tracing::debug!(target: "sqlx::query", "private-query-values");
            });
            let logs = fs::read_to_string(path).unwrap();
            assert!(logs.contains("Task completed"));
            assert_eq!(logs.contains("Technical detail"), verbose);
            assert!(!logs.contains("private-query-values"));
        }
        assert!(log_filter("trace,sqlx=trace").is_err());
    }
}
