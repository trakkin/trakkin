use std::collections::BTreeMap;

use serde::Serialize;
use utoipa::ToSchema;

pub(crate) type Values = BTreeMap<String, String>;

#[derive(Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A configuration field with its environment variable, effective value and source."
)]
pub(crate) struct Setting {
    pub variable: String,
    pub default_value: String,
    pub value: String,
    pub source: SettingSource,
}

#[derive(Clone, Copy, Serialize, ToSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
#[schema(description = "The environment overrides application settings and defaults.")]
pub(crate) enum SettingSource {
    Default,
    Application,
    Environment,
}

#[derive(Clone)]
pub(crate) struct Preferences {
    pub password_enabled: bool,
    pub allow_registration: bool,
    pub lifetime: Option<i64>,
    pub idle: Option<i64>,
    pub update_interval: Option<i64>,
    pub recovery_days: i32,
    pub settings: Vec<Setting>,
}
