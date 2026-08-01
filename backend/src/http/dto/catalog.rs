use serde::Serialize;
use time::{OffsetDateTime, serde::rfc3339};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    models::catalog::{ContentAddress, Extent, FieldValue, Item, Source},
    storage::catalog::{Entry, ItemDetail, Page, Scan, ScanStatus},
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
    addresses: Vec<String>,
    extents: Vec<Extent>,
    fields: Vec<FieldValue>,
}

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct EntryResponse {
    #[serde(flatten)]
    item: ItemResponse,
    #[doc = "Number of items directly inside this one."]
    children: i64,
}

#[derive(Serialize, ToSchema)]
pub(in crate::http) struct ItemDetailResponse {
    #[serde(flatten)]
    entry: EntryResponse,
    #[doc = "Items that contain this one, outermost first."]
    ancestors: Vec<ItemResponse>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(in crate::http) struct PageResponse {
    items: Vec<EntryResponse>,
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
        let locations = item.addresses.iter().map(ContentAddress::location);
        let mut addresses: Vec<_> = locations.map(str::to_owned).collect();
        addresses.dedup();
        Self {
            key: item.key,
            title: item.title,
            addresses,
            extents: item.extents,
            fields: item.state.unwrap_or_default().fields,
        }
    }
}

impl From<Entry> for EntryResponse {
    fn from(entry: Entry) -> Self {
        Self {
            item: entry.item.into(),
            children: entry.children,
        }
    }
}

impl From<ItemDetail> for ItemDetailResponse {
    fn from(detail: ItemDetail) -> Self {
        Self {
            entry: detail.entry.into(),
            ancestors: detail.ancestors.into_iter().map(Into::into).collect(),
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
