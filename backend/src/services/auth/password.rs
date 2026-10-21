use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use argon2::{Argon2, PasswordHasher, PasswordVerifier};
use tokio::sync::Semaphore;
use uuid::Uuid;

use super::{AuthService, invalid, username};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::auth::OWNER_ID,
    storage::auth::Login,
};

const MAX_PASSWORD_BYTES: usize = 1024;
const MIN_PASSWORD_CHARS: usize = 8;
static HASH_WORKERS: Semaphore = Semaphore::const_new(4);

#[derive(Default)]
pub(super) struct Attempts(Mutex<HashMap<String, (Instant, u8)>>);

impl Attempts {
    fn record(&self, key: &str) -> Result<(), ApplicationError> {
        let mut attempts = self.0.lock().expect("login attempts lock");
        attempts.retain(|_, (start, _)| start.elapsed() < Duration::from_secs(60));
        if attempts.len() >= 4096 && !attempts.contains_key(key) {
            return Err(limited());
        }
        let (_, count) = attempts
            .entry(key.to_owned())
            .or_insert_with(|| (Instant::now(), 0));
        if *count >= 10 {
            return Err(limited());
        }
        *count += 1;
        Ok(())
    }

    fn clear(&self, key: &str) {
        self.0.lock().expect("login attempts lock").remove(key);
    }
}

fn limited() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::LoginRateLimited,
        "Too many sign-in attempts. Try again in a minute.",
    )
}

async fn password_work<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApplicationError> {
    let permit = HASH_WORKERS.try_acquire().map_err(|_| limited())?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work()
    })
    .await
    .map_err(|_| ApplicationError::internal("Password processing failed"))
}

async fn hash_password(password: String) -> Result<String, ApplicationError> {
    if password.len() > MAX_PASSWORD_BYTES || password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(invalid(&format!(
            "Use a password of at least {MIN_PASSWORD_CHARS} characters and at most {MAX_PASSWORD_BYTES} bytes"
        )));
    }
    password_work(move || {
        Argon2::default()
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
    })
    .await?
    .map_err(|_| ApplicationError::internal("Password hashing failed"))
}

impl AuthService {
    pub(crate) async fn setup_password(
        &self,
        code: &str,
        name: &str,
        password: String,
    ) -> Result<Uuid, ApplicationError> {
        self.verify_setup(code).await?;
        self.create_owner(name, password).await
    }

    pub(super) async fn create_owner(
        &self,
        name: &str,
        password: String,
    ) -> Result<Uuid, ApplicationError> {
        let name = username(name)?;
        let hash = hash_password(password).await?;
        self.store
            .setup_owner(
                name,
                Login::Password {
                    username: &name.to_lowercase(),
                    hash: &hash,
                },
                None,
            )
            .await?;
        Ok(OWNER_ID)
    }

    pub(crate) async fn login(
        &self,
        name: &str,
        password: String,
    ) -> Result<Uuid, ApplicationError> {
        let denied = || {
            ApplicationError::new(
                ApplicationErrorCode::SignInRequired,
                "Incorrect username or password",
            )
        };
        let key = username(name)?.to_lowercase();
        if password.len() > MAX_PASSWORD_BYTES {
            return Err(denied());
        }
        self.attempts.record(&key)?;
        let account = self.store.password(&key).await?;
        let id = password_work(move || {
            let argon = Argon2::default();
            match account {
                Some((id, hash)) => argon
                    .verify_password(password.as_bytes(), hash.as_str())
                    .ok()
                    .map(|()| id),
                None => {
                    let _ = argon.hash_password(password.as_bytes());
                    None
                }
            }
        })
        .await?
        .ok_or_else(denied)?;
        self.attempts.clear(&key);
        Ok(id)
    }
}
