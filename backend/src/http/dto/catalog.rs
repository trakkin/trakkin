use serde::Serialize;
use time::{OffsetDateTime, serde::rfc3339};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    models::catalog::{Item, Source},
    storage::catalog::{Page, Scan, ScanStatus},
};

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct SourceResponse {
    id: Uuid,
    connection_id: Uuid,
    display_name: String,
}

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct ItemResponse {
    key: String,
    title: String,
    references: Vec<String>,
    completed: bool,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct PageResponse {
    items: Vec<ItemResponse>,
    next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct ScanResponse {
    id: Uuid,
    status: ScanStatus,
    item_count: i32,
    #[serde(with = "rfc3339::option")]
    finished_at: Option<OffsetDateTime>,
    error: Option<String>,
}

impl From<Source> for SourceResponse {
    fn from(source: Source) -> Self {
        Self {
            id: source.id,
            connection_id: source.connection_id,
            display_name: source.display_name,
        }
    }
}

impl From<Item> for ItemResponse {
    fn from(item: Item) -> Self {
        Self {
            key: item.key,
            title: item.title,
            references: item.references,
            completed: item.completed,
        }
    }
}

impl From<Page> for PageResponse {
    fn from(page: Page) -> Self {
        Self {
            items: page.items.into_iter().map(Into::into).collect(),
            next_cursor: page.next_cursor,
        }
    }
}

impl From<Scan> for ScanResponse {
    fn from(scan: Scan) -> Self {
        Self {
            id: scan.id,
            status: scan.status,
            item_count: scan.item_count,
            finished_at: scan.finished_at,
            error: scan.error,
        }
    }
}
