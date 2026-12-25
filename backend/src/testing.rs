use std::sync::LazyLock;

#[cfg(feature = "embedded-database")]
use sqlx::PgPool;
use tracing::{Dispatch, Subscriber, subscriber::NoSubscriber};
#[cfg(feature = "embedded-database")]
use uuid::Uuid;

#[cfg(feature = "embedded-database")]
use crate::{
    models::auth::OWNER_ID,
    storage::connections::{ConnectionMasterKey, encrypt_secret},
};

#[cfg(feature = "embedded-database")]
#[path = "../tests/support/database.rs"]
mod database;

#[cfg(feature = "embedded-database")]
pub(crate) use database::prepared_directory;

/// Adds a connection with one encrypted `token`, and returns the IDs of both.
#[cfg(feature = "embedded-database")]
pub(crate) async fn add_credential(pool: &PgPool, key: [u8; 32], token: &[u8]) -> (Uuid, Uuid) {
    let connection = Uuid::new_v4();
    let secret = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO connections (
    id, user_id, provider_id, display_name, status, created_at, updated_at
) VALUES (
    $1, $2, 'fixture', 'Fixture', 'ready',
    CURRENT_TIMESTAMP, CURRENT_TIMESTAMP
)
",
    )
    .bind(connection)
    .bind(OWNER_ID)
    .execute(pool)
    .await
    .unwrap();
    let (nonce, ciphertext) =
        encrypt_secret(&ConnectionMasterKey::new(key), connection, "token", token).unwrap();
    sqlx::query(
        "INSERT INTO encrypted_secrets (
    id, nonce, ciphertext, encryption_version, created_at, updated_at
) VALUES ($1, $2, $3, 1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)
",
    )
    .bind(secret)
    .bind(nonce)
    .bind(ciphertext)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO connection_secret_bindings (
    connection_id, setting_key, secret_id, updated_at
) VALUES ($1, 'token', $2, CURRENT_TIMESTAMP)
",
    )
    .bind(connection)
    .bind(secret)
    .execute(pool)
    .await
    .unwrap();
    (connection, secret)
}

static INERT: LazyLock<[Dispatch; 2]> = LazyLock::new(|| {
    [
        Dispatch::new(NoSubscriber::new()),
        Dispatch::new(NoSubscriber::new()),
    ]
});

pub(crate) fn capture(subscriber: impl Subscriber + Send + Sync + 'static) -> Dispatch {
    LazyLock::force(&INERT);
    let dispatch = Dispatch::new(subscriber);
    tracing::callsite::rebuild_interest_cache();
    dispatch
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    use super::*;

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_call_site_first_reached_without_a_subscriber_still_reaches_a_capture() {
        let output = Shared::default();
        let writer = output.clone();
        let dispatch = capture(
            tracing_subscriber::fmt()
                .with_writer(move || writer.clone())
                .finish(),
        );
        let reach = || tracing::warn!(event.name = "testing.reached", "Reached");
        std::thread::spawn(reach).join().unwrap();
        tracing::dispatcher::with_default(&dispatch, reach);
        let logged = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
        assert!(logged.contains("testing.reached"), "{logged:?}");
    }
}
