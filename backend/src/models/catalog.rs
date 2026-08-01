use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use crate::mappings::Selection;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Item {
    pub key: String,
    pub parent: Option<String>,
    pub title: String,
    pub order: Vec<i64>,
    pub addresses: Vec<ContentAddress>,
    pub completed: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContentAddress {
    Reference { reference: String },
    Selection { selection: String },
}

#[derive(Clone, Debug, FromRow)]
pub struct Source {
    pub id: Uuid,
    pub connection_id: Uuid,
    #[sqlx(rename = "source_key")]
    pub key: String,
    pub display_name: String,
}

impl ContentAddress {
    pub fn location(&self) -> &str {
        match self {
            Self::Reference { reference } => reference,
            Self::Selection { selection } => selection,
        }
    }

    pub fn selected(&self) -> Option<Selection> {
        match self {
            Self::Reference { reference } => Some(Selection::whole(reference)),
            Self::Selection { selection } => selection.parse().ok(),
        }
    }
}
