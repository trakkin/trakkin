use std::{
    net::{Ipv4Addr, SocketAddr},
    path::Path,
};

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use trakkin_web::PublicUrl;
use utoipa::ToSchema;

use super::{
    DEFAULT_BIND, InstanceService, invalid, managed,
    preferences::{Setting, SettingChange},
    unavailable,
};
use crate::{error::ApplicationError, services::auth::AuthService, storage::audit};

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Active and pending settings, their sources and backup capabilities.")]
pub(crate) struct InstanceSettings {
    active_public_url: Option<String>,
    public_url: Option<String>,
    public_url_managed: bool,
    public_url_required: bool,
    active_bind_address: String,
    bind_address: Option<String>,
    bind_address_managed: bool,
    default_bind_address: String,
    options: Vec<Setting>,
    embedded: bool,
    backups_available: bool,
    auth_managed: bool,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "Change a network setting or a group of configuration options. Null resets a setting."
)]
pub(crate) enum UpdateInstanceSettings {
    PublicUrl(Option<String>),
    BindAddress(Option<String>),
    Options(Vec<SettingChange>),
}

#[derive(sqlx::FromRow, Default)]
pub(super) struct Network {
    pub(super) public_url: Option<String>,
    pub(super) bind_address: Option<String>,
}

impl Network {
    pub(super) async fn load(pool: &PgPool) -> Result<Self, ApplicationError> {
        sqlx::query_as("SELECT public_url, bind_address FROM instance_settings WHERE singleton")
            .fetch_one(pool)
            .await
            .map_err(unavailable)
    }
}

pub(super) fn validate_url(
    value: Option<&str>,
    required: bool,
) -> Result<PublicUrl, ApplicationError> {
    match value {
        Some(value) => PublicUrl::parse(value)
            .ok_or_else(|| invalid("Enter an HTTP or HTTPS URL with an optional path prefix")),
        None if required => Err(invalid(
            "OpenID Connect requires a public URL. Set TRAKKIN_APP_PUBLIC_URL or save a public URL in Configuration.",
        )),
        None => Ok(PublicUrl::default()),
    }
}

pub(super) fn validate_bind(value: &str) -> Result<SocketAddr, ApplicationError> {
    value
        .parse::<SocketAddr>()
        .ok()
        .filter(|addr| {
            addr.port() > 0 && !addr.ip().is_multicast() && addr.ip() != Ipv4Addr::BROADCAST
        })
        .ok_or_else(|| invalid("Enter a local IP address and a port from 1 to 65535"))
}

impl InstanceService {
    fn settings(&self, saved: Network) -> InstanceSettings {
        let active_public_url = self.public_url.base().map(str::to_owned);
        let active_bind_address = self.bind_address.to_string();
        InstanceSettings {
            public_url: if self.url_managed {
                active_public_url.clone()
            } else {
                saved.public_url
            },
            active_public_url,
            public_url_managed: self.url_managed,
            public_url_required: self.public_url_required,
            bind_address: if self.bind_managed {
                Some(active_bind_address.clone())
            } else {
                saved.bind_address
            },
            active_bind_address,
            bind_address_managed: self.bind_managed,
            default_bind_address: DEFAULT_BIND.to_string(),
            options: self.preferences.borrow().settings.clone(),
            embedded: self.embedded,
            backups_available: self.backups_available,
            auth_managed: self.auth_managed,
        }
    }

    pub(crate) async fn get(&self) -> Result<InstanceSettings, ApplicationError> {
        Ok(self.settings(Network::load(&self.pool).await?))
    }

    pub(crate) async fn update(
        &self,
        actor: &str,
        input: UpdateInstanceSettings,
        auth: &AuthService,
        directory: &Path,
    ) -> Result<InstanceSettings, ApplicationError> {
        let _guard = self.changes.lock().await;
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let mut saved: Network = sqlx::query_as(
            "SELECT public_url, bind_address FROM instance_settings
WHERE singleton FOR UPDATE",
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(unavailable)?;
        let (field, value, action, variable) = match input {
            UpdateInstanceSettings::Options(changes) => {
                let preferences = self
                    .change_options(&mut tx, actor, auth, changes, directory)
                    .await?;
                tx.commit().await.map_err(unavailable)?;
                self.preferences.send_replace(preferences);
                return Ok(self.settings(saved));
            }
            UpdateInstanceSettings::PublicUrl(value) => {
                if self.url_managed {
                    return Err(managed("TRAKKIN_APP_PUBLIC_URL"));
                }
                let url = validate_url(value.as_deref(), self.public_url_required)?;
                (
                    &mut saved.public_url,
                    url.base().map(str::to_owned),
                    "Changed public URL",
                    "TRAKKIN_APP_PUBLIC_URL",
                )
            }
            UpdateInstanceSettings::BindAddress(value) => {
                if self.bind_managed {
                    return Err(managed("TRAKKIN_APP_BIND"));
                }
                let address = value.as_deref().map(validate_bind).transpose()?;
                (
                    &mut saved.bind_address,
                    address.map(|a| a.to_string()),
                    "Changed bind address",
                    "TRAKKIN_APP_BIND",
                )
            }
        };
        if *field != value {
            audit::change(
                &mut tx,
                actor,
                action,
                variable,
                field.as_deref(),
                value.as_deref(),
            )
            .await?;
            *field = value;
            sqlx::query(
                "UPDATE instance_settings SET public_url = $1, bind_address = $2
WHERE singleton",
            )
            .bind(&saved.public_url)
            .bind(&saved.bind_address)
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
        }
        tx.commit().await.map_err(unavailable)?;
        Ok(self.settings(saved))
    }
}
