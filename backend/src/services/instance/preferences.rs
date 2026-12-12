use std::{collections::BTreeMap, env, path::Path};

use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool, types::Json};
use time::OffsetDateTime;
use tokio::sync::watch;
use utoipa::ToSchema;

use super::{InstanceService, invalid, managed, unavailable};
use crate::{
    error::ApplicationError,
    models::{auth::OWNER_ID, schedule::Schedule},
    services::auth::AuthService,
    storage::audit,
};

const DEFAULTS: &[(&str, &str)] = &[
    ("PASSWORD_ENABLED", "true"),
    ("OIDC_ALLOW_REGISTRATION", "true"),
    ("SESSION_LIFETIME", "24h"),
    ("IDLE_TIMEOUT", "never"),
    ("UPDATE_CHECKS_ENABLED", "true"),
    ("UPDATE_CHECK_INTERVAL", "24h"),
    ("RECOVERY_RETENTION_DAYS", "30"),
    ("BACKUP_ENABLED", "false"),
    ("BACKUP_SCHEDULE", "0 3 * * *"),
    ("BACKUP_DESTINATION", ""),
    ("BACKUP_RETENTION_COUNT", "7"),
    ("BACKUP_RETENTION_DAYS", "30"),
    ("BACKUP_RECIPIENT", ""),
];

type Values = BTreeMap<String, String>;

#[derive(Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A configuration field with its environment variable, effective value and source."
)]
pub(crate) struct Setting {
    variable: String,
    default_value: String,
    value: String,
    source: SettingSource,
}

#[derive(Clone, Copy, Serialize, ToSchema, PartialEq)]
#[serde(rename_all = "camelCase")]
#[schema(description = "The environment overrides application settings and defaults.")]
enum SettingSource {
    Default,
    Application,
    Environment,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(
    description = "Assign a configuration field by environment variable name. A null value restores the default."
)]
pub(crate) struct SettingChange {
    variable: String,
    value: Option<String>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct BackupOptions {
    pub enabled: bool,
    pub schedule: Schedule,
    pub destination: String,
    pub retain_count: u32,
    pub retain_days: u32,
    pub recipient: String,
}

#[derive(Clone)]
pub(crate) struct Preferences {
    pub password_enabled: bool,
    pub allow_registration: bool,
    pub lifetime: Option<i64>,
    pub idle: Option<i64>,
    pub update_interval: Option<i64>,
    pub recovery_days: i32,
    pub backup: BackupOptions,
    pub settings: Vec<Setting>,
}

fn seconds(value: &str) -> Option<i64> {
    let (number, unit) = value.split_at_checked(value.len().checked_sub(1)?)?;
    let multiplier = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86400,
        "w" => 604800,
        "y" => 31536000,
        _ => return None,
    };
    let value = number.parse::<i64>().ok()?.checked_mul(multiplier)?;
    (value > 0 && value <= 253402300799 - OffsetDateTime::now_utc().unix_timestamp())
        .then_some(value)
}

impl BackupOptions {
    pub(crate) fn next_run(&self, now: OffsetDateTime) -> Option<OffsetDateTime> {
        if !self.enabled {
            return None;
        }
        self.schedule.next(now).ok().flatten()
    }
}

impl Preferences {
    pub async fn load(pool: &PgPool) -> Result<watch::Sender<Self>, ApplicationError> {
        let values: Json<Values> =
            sqlx::query_scalar("SELECT options FROM instance_settings WHERE singleton")
                .fetch_one(pool)
                .await
                .map_err(unavailable)?;
        Ok(watch::channel(Self::parse(&values)?).0)
    }

    fn parse(saved: &Values) -> Result<Self, ApplicationError> {
        let mut settings = Vec::new();
        let mut values = BTreeMap::new();
        for &(key, default) in DEFAULTS {
            let variable = format!("TRAKKIN_APP_{key}");
            let (value, source) = match env::var(&variable) {
                Ok(value) => (value, SettingSource::Environment),
                Err(env::VarError::NotPresent) => match saved.get(&variable) {
                    Some(value) => (value.clone(), SettingSource::Application),
                    None => (default.to_owned(), SettingSource::Default),
                },
                Err(_) => return Err(invalid(&format!("{variable} must be UTF-8"))),
            };
            values.insert(key, value.clone());
            settings.push(Setting {
                variable,
                default_value: default.to_owned(),
                value,
                source,
            });
        }
        let boolean = |key: &str| {
            values[key]
                .parse::<bool>()
                .map_err(|_| invalid(&format!("TRAKKIN_APP_{key} expects true or false")))
        };
        let duration = |key: &str| {
            seconds(&values[key]).ok_or_else(|| {
                invalid(&format!(
                    "TRAKKIN_APP_{key} expects a duration such as 30m, 24h or 7d"
                ))
            })
        };
        let timeout = |key: &str| {
            if values[key] == "never" {
                Ok(None)
            } else {
                duration(key).map(Some)
            }
        };
        let interval = duration("UPDATE_CHECK_INTERVAL")?;
        if interval < 60 {
            return Err(invalid("Update checks must be at least a minute apart"));
        }
        let count = |key: &str| {
            values[key]
                .parse::<u32>()
                .map_err(|_| invalid(&format!("TRAKKIN_APP_{key} expects a non-negative integer")))
        };
        let backup = BackupOptions {
            enabled: boolean("BACKUP_ENABLED")?,
            schedule: Schedule::Cron {
                expression: values["BACKUP_SCHEDULE"].clone(),
            },
            destination: values["BACKUP_DESTINATION"].clone(),
            retain_count: count("BACKUP_RETENTION_COUNT")?,
            retain_days: count("BACKUP_RETENTION_DAYS")?,
            recipient: values["BACKUP_RECIPIENT"].clone(),
        };
        backup
            .schedule
            .next(OffsetDateTime::now_utc())
            .map_err(|_| invalid("Use a five-field UTC cron schedule"))?;
        if (!backup.destination.is_empty() || backup.enabled)
            && !Path::new(&backup.destination).is_absolute()
        {
            return Err(invalid(
                "Use an absolute backup directory outside the data directory",
            ));
        }
        if !backup.recipient.is_empty() && backup.recipient.parse::<age::pq::Recipient>().is_err() {
            return Err(invalid(
                "Enter an age public recipient starting with age1pq1",
            ));
        }
        Ok(Self {
            password_enabled: boolean("PASSWORD_ENABLED")?,
            allow_registration: boolean("OIDC_ALLOW_REGISTRATION")?,
            lifetime: timeout("SESSION_LIFETIME")?,
            idle: timeout("IDLE_TIMEOUT")?,
            update_interval: boolean("UPDATE_CHECKS_ENABLED")?.then_some(interval),
            recovery_days: i32::try_from(count("RECOVERY_RETENTION_DAYS")?)
                .ok()
                .filter(|d| *d > 0)
                .ok_or_else(|| invalid("Recovery retention must be a positive number of days"))?,
            backup,
            settings,
        })
    }
}

impl InstanceService {
    pub(super) async fn change_options(
        &self,
        connection: &mut PgConnection,
        actor: &str,
        auth: &AuthService,
        changes: Vec<SettingChange>,
        directory: &Path,
    ) -> Result<Preferences, ApplicationError> {
        let Json(mut saved): Json<Values> =
            sqlx::query_scalar("SELECT options FROM instance_settings WHERE singleton")
                .fetch_one(&mut *connection)
                .await
                .map_err(unavailable)?;
        let before = Preferences::parse(&saved)?;
        let mut auth_changed = false;
        for change in changes {
            let name = &change.variable;
            let setting = before
                .settings
                .iter()
                .find(|s| s.variable == *name)
                .ok_or_else(|| invalid("Unknown configuration field"))?;
            if setting.source == SettingSource::Environment {
                return Err(managed(name));
            }
            if name.starts_with("TRAKKIN_APP_BACKUP_") && !self.backups_available {
                return Err(invalid("This instance requires externally managed backups"));
            }
            auth_changed |= matches!(
                name.as_str(),
                "TRAKKIN_APP_PASSWORD_ENABLED"
                    | "TRAKKIN_APP_OIDC_ALLOW_REGISTRATION"
                    | "TRAKKIN_APP_SESSION_LIFETIME"
                    | "TRAKKIN_APP_IDLE_TIMEOUT"
            );
            match change.value.as_deref().map(str::trim) {
                Some(value) if value != setting.default_value => {
                    saved.insert(change.variable, value.to_owned());
                }
                _ => {
                    saved.remove(name);
                }
            }
        }
        let after = Preferences::parse(&saved)?;
        if auth_changed && auth.disabled().await? {
            return Err(invalid("Authentication is disabled"));
        }
        if !after.password_enabled
            && auth_changed
            && !auth.sign_in_settings(OWNER_ID).await?.owner_linked
        {
            return Err(invalid(
                "Sign in with OpenID Connect before turning off password sign-in.",
            ));
        }
        if (!before.backup.enabled && after.backup.enabled
            || before.backup.destination != after.backup.destination)
            && !after.backup.destination.is_empty()
        {
            crate::runtime::backup::destination(directory, &after.backup.destination).await?;
        }
        for (old, new) in before.settings.iter().zip(&after.settings) {
            if old.value != new.value || old.source != new.source {
                audit::change(
                    connection,
                    actor,
                    "Changed configuration",
                    &new.variable,
                    Some(&old.value),
                    Some(&new.value),
                )
                .await?;
            }
        }
        sqlx::query("UPDATE instance_settings SET options = $1 WHERE singleton")
            .bind(Json(saved))
            .execute(&mut *connection)
            .await
            .map_err(unavailable)?;
        Ok(after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_support_long_lifetimes_and_reject_overflow() {
        assert_eq!(seconds("5y"), Some(157680000));
        assert_eq!(seconds("30m"), Some(1800));
        for bad in ["0h", "-2h", "", "100", "😀", "9999999999999999999y"] {
            assert_eq!(seconds(bad), None);
        }
    }
}
