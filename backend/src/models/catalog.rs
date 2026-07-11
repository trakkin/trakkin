use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, Eq, FromRow, PartialEq, Serialize)]
pub struct Item {
    #[sqlx(rename = "item_key")]
    pub key: String,
    pub title: String,
    #[sqlx(rename = "item_references")]
    pub references: Vec<String>,
    pub completed: bool,
}

#[derive(Clone, Debug, FromRow)]
pub struct Source {
    pub id: Uuid,
    pub connection_id: Uuid,
    #[sqlx(rename = "source_key")]
    pub key: String,
    pub display_name: String,
}
