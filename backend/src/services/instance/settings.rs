use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::{
    InstanceService,
    preferences::{Setting, SettingChange},
    unavailable,
};
use crate::{error::ApplicationError, services::auth::AuthService};

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Active settings and their sources.")]
pub(crate) struct InstanceSettings {
    options: Vec<Setting>,
    auth_managed: bool,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
#[schema(description = "Change a group of configuration options.")]
pub(crate) struct UpdateInstanceSettings {
    options: Vec<SettingChange>,
}

impl InstanceService {
    pub(crate) fn settings(&self) -> InstanceSettings {
        InstanceSettings {
            options: self.preferences.borrow().settings.clone(),
            auth_managed: self.auth_managed,
        }
    }

    pub(crate) async fn update(
        &self,
        actor: &str,
        input: UpdateInstanceSettings,
        auth: &AuthService,
    ) -> Result<InstanceSettings, ApplicationError> {
        let _guard = self.changes.lock().await;
        let mut tx = self.pool.begin().await.map_err(unavailable)?;
        let preferences = self
            .change_options(&mut tx, actor, auth, input.options)
            .await?;
        tx.commit().await.map_err(unavailable)?;
        self.preferences.send_replace(preferences);
        Ok(self.settings())
    }
}
