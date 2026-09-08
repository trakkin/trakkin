use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use super::catalog::{FieldValue, Item};

#[derive(Clone, Copy, Debug, FromRow)]
pub struct Route {
    #[sqlx(rename = "source_id")]
    pub source: Uuid,
    #[sqlx(rename = "destination_id")]
    pub destination: Uuid,
}

#[derive(Debug)]
pub struct PolicySettings {
    pub display_name: String,
    pub route: Route,
    pub interval_minutes: Option<i32>,
    pub requires_review: bool,
}

#[derive(Debug)]
pub struct Plan {
    pub changes: Vec<Change>,
    pub unmatched: Vec<Unmatched>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Change {
    pub destination: Item,
    pub ancestors: Vec<String>,
    pub fields: Vec<FieldValue>,
    pub contributors: Vec<Contributor>,
}

#[derive(Debug)]
pub enum WriteOutcome {
    Applied(Item),
    Unchanged(Item),
    Conflicted(Item),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct Contributor {
    pub key: String,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize, Eq, FromRow, PartialEq, Serialize, ToSchema)]
pub struct Unmatched {
    #[sqlx(rename = "item_key")]
    pub key: String,
    pub title: String,
    #[doc = "Completed items in or below this one that have no match."]
    pub count: i64,
}
