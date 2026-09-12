use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::mappings::Position;

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Item {
    pub key: String,
    pub parent: Option<String>,
    pub title: String,
    pub order: Vec<i64>,
    pub addresses: Vec<ContentAddress>,
    pub extents: Vec<Extent>,
    pub state: Option<State>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContentAddress {
    Reference { reference: String },
    Selection { selection: String },
    Counter(ProgressCounter),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProgressCounter {
    pub reference: String,
    pub axis: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct Extent {
    pub axis: String,
    pub count: u32,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct State {
    pub fields: Vec<FieldValue>,
    pub revision: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
pub struct FieldValue {
    pub field: Field,
    pub value: ItemValue,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Field {
    Completed,
    Progress { axis: String },
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum ItemValue {
    Flag(bool),
    Count(u32),
}

#[derive(Clone, Debug, FromRow)]
pub struct Source {
    pub id: Uuid,
    pub connection_id: Uuid,
    pub display_name: String,
}

#[derive(Clone, Debug, Eq, FromRow, PartialEq)]
pub struct SourceTarget {
    pub id: Uuid,
    pub connection: Uuid,
    pub provider: String,
    pub namespace: String,
    pub key: String,
    pub revision: i64,
}

impl Item {
    pub fn completed(&self) -> bool {
        self.value(&Field::Completed) == Some(&ItemValue::Flag(true))
    }

    pub fn progress(&self, axis: &str) -> u32 {
        let field = Field::Progress {
            axis: axis.to_owned(),
        };
        match self.value(&field) {
            Some(ItemValue::Count(count)) => *count,
            _ => 0,
        }
    }

    pub fn has_reached(&self, value: &FieldValue) -> bool {
        self.completed()
            || match (&value.field, &value.value) {
                (Field::Progress { axis }, ItemValue::Count(count)) => {
                    self.progress(axis) >= *count
                }
                (field, value) => self.value(field) == Some(value),
            }
    }

    pub fn revision(&self) -> Option<&str> {
        self.state.as_ref()?.revision.as_deref()
    }

    pub fn extent(&self, axis: &str) -> Option<u32> {
        self.extents
            .iter()
            .find(|extent| extent.axis == axis)
            .map(|extent| extent.count)
    }

    pub fn counters(&self) -> impl Iterator<Item = &ProgressCounter> {
        self.addresses.iter().filter_map(|address| match address {
            ContentAddress::Counter(counter) => Some(counter),
            _ => None,
        })
    }

    fn value(&self, field: &Field) -> Option<&ItemValue> {
        let fields = &self.state.as_ref()?.fields;
        fields
            .iter()
            .find(|value| value.field == *field)
            .map(|value| &value.value)
    }
}

impl ContentAddress {
    pub fn location(&self) -> &str {
        match self {
            Self::Reference { reference } => reference,
            Self::Selection { selection } => selection,
            Self::Counter(counter) => &counter.reference,
        }
    }

    pub fn root(&self) -> &str {
        let location = self.location();
        location
            .split_once("::")
            .map_or(location, |(reference, _)| reference.trim_end())
    }

    pub fn position(&self) -> Option<Position> {
        match self {
            Self::Reference { reference } => Position::reference(reference),
            Self::Selection { selection } => Position::selection(selection),
            Self::Counter(_) => None,
        }
    }
}
