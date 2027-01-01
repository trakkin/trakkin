use std::{
    io,
    sync::{Arc, LazyLock, Mutex},
};

#[cfg(feature = "embedded-database")]
use sqlx::PgPool;
use tracing::{Dispatch, subscriber::NoSubscriber};
use tracing_subscriber::{fmt, layer::SubscriberExt};
#[cfg(feature = "embedded-database")]
use uuid::Uuid;

#[cfg(feature = "embedded-database")]
use crate::{
    models::auth::ADMIN_ID,
    storage::connections::{ConnectionMasterKey, encrypt_secret},
};

#[path = "../tests/support/builders.rs"]
mod builders;
#[cfg(feature = "embedded-database")]
#[path = "../tests/support/connections.rs"]
pub(crate) mod connections;
#[cfg(feature = "embedded-database")]
#[path = "../tests/support/database.rs"]
mod database;
#[cfg(feature = "embedded-database")]
#[expect(dead_code, reason = "The unit tests don't install programs.")]
#[path = "../tests/support/providers.rs"]
pub(crate) mod providers;

pub(crate) use builders::*;
#[cfg(feature = "embedded-database")]
pub(crate) use database::{TestDatabase, prepared_directory};

#[derive(Clone, Default)]
pub(crate) struct CapturedLogs(Arc<Mutex<Vec<u8>>>);

// Keep multiple dispatchers alive so call sites cannot cache one subscriber's filter.
static INERT: LazyLock<[Dispatch; 2]> = LazyLock::new(|| {
    [
        Dispatch::new(NoSubscriber::new()),
        Dispatch::new(NoSubscriber::new()),
    ]
});

impl io::Write for CapturedLogs {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl CapturedLogs {
    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    pub(crate) fn records(&self) -> Vec<serde_json::Value> {
        self.text()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

pub(crate) fn capture_logs(level: &str) -> (Dispatch, CapturedLogs) {
    LazyLock::force(&INERT);
    let logs = CapturedLogs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::registry()
        .with(crate::runtime::diagnostics::log_filter(level).unwrap())
        .with(
            fmt::layer()
                .json()
                .with_ansi(false)
                .with_writer(move || writer.clone()),
        );
    let dispatch = Dispatch::new(subscriber);
    tracing::callsite::rebuild_interest_cache();
    (dispatch, logs)
}

/// Stores a token for a new connection and returns both IDs.
#[cfg(feature = "embedded-database")]
pub(crate) async fn add_credential(pool: &PgPool, key: [u8; 32], token: &[u8]) -> (Uuid, Uuid) {
    let (connection, secret) = (Uuid::new_v4(), Uuid::new_v4());
    connections::seed(pool, ADMIN_ID, connection, "fixture", "ready").await;
    let key = ConnectionMasterKey::new(key);
    let (nonce, ciphertext) = encrypt_secret(&key, connection, "token", token).unwrap();
    sqlx::query(
        r#"
WITH secret AS (
    INSERT INTO encrypted_secrets (
        id, nonce, ciphertext, encryption_version, created_at, updated_at
    ) VALUES ($2, $3, $4, 1, current_timestamp, current_timestamp)
)

INSERT INTO connection_secret_bindings (
    connection_id, setting_key, secret_id, updated_at
) VALUES ($1, 'token', $2, current_timestamp)
"#,
    )
    .bind(connection)
    .bind(secret)
    .bind(nonce)
    .bind(ciphertext)
    .execute(pool)
    .await
    .unwrap();
    (connection, secret)
}
