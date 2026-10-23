use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, types::Json};
use uuid::Uuid;

use super::{CatalogStore, Error};
use crate::models::catalog::Item;

const MAX_PAGE_SIZE: u32 = 100;

#[derive(Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct Browse {
    #[doc = "Raw parent item key, without the hex encoding used in item paths. Omit to start at the root."]
    pub parent: Option<String>,
    #[doc = "Case-insensitive substring of the item title, at any level."]
    pub search: Option<String>,
    #[doc = "Maximum items per page. Defaults to 60."]
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    #[doc = "Continue with `nextCursor` from the same library, branch and search."]
    pub cursor: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub entries: Vec<Entry>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    #[sqlx(json, rename = "document")]
    pub item: Item,
    pub has_children: bool,
}

#[derive(Deserialize, Serialize)]
struct Cursor {
    scope: String,
    order: Vec<i64>,
    key: String,
}

impl Browse {
    fn page_size(&self) -> Result<u32, Error> {
        let limit = self.limit.unwrap_or(60);
        if !(1..=MAX_PAGE_SIZE).contains(&limit) {
            return Err(Error::Invalid(format!(
                "limit must be between 1 and {MAX_PAGE_SIZE}"
            )));
        }
        Ok(limit)
    }

    fn scope(&self, source: Uuid) -> String {
        let scope = (source, &self.parent, &self.search);
        hex::encode(Sha256::digest(
            serde_json::to_vec(&scope).expect("catalog scope serializes"),
        ))
    }
}

impl CatalogStore {
    pub async fn item(&self, user_id: Uuid, source: Uuid, key: &str) -> Result<Item, Error> {
        self.owns(user_id, source).await?;
        let Json(item) = sqlx::query_scalar(
            r#"
SELECT document
FROM catalog_items
WHERE
    source_id = $1
    AND item_key = $2
    AND removed_at IS NULL
"#,
        )
        .bind(source)
        .bind(key)
        .fetch_optional(&self.0)
        .await?
        .ok_or(Error::Unavailable)?;
        Ok(item)
    }

    pub async fn browse(&self, user_id: Uuid, source: Uuid, browse: Browse) -> Result<Page, Error> {
        self.owns(user_id, source).await?;
        let limit = browse.page_size()?;
        let scope = browse.scope(source);
        let (order, key) = browse
            .cursor
            .as_deref()
            .map(|text| decode_cursor(text, &scope))
            .transpose()?
            .unzip();
        let mut entries: Vec<Entry> = sqlx::query_as(
            r#"
SELECT
    item.document,
    EXISTS(
        SELECT 1
        FROM catalog_items child
        WHERE
            child.source_id = item.source_id
            AND child.parent_key = item.item_key
            AND child.tracked
            AND child.removed_at IS NULL
    ) AS has_children
FROM catalog_items item
WHERE
    item.source_id = $1
    AND CASE
        WHEN $3::text IS NULL THEN item.parent_key IS NOT DISTINCT FROM $2
        ELSE STRPOS(LOWER(item.title), LOWER($3)) > 0
    END
    AND item.tracked
    AND item.removed_at IS NULL
    AND ($4::bigint[] IS NULL OR (item.sort_order, item.item_key) > ($4, $5))
ORDER BY item.sort_order, item.item_key
LIMIT $6
"#,
        )
        .bind(source)
        .bind(browse.parent)
        .bind(browse.search.filter(|search| !search.is_empty()))
        .bind(order)
        .bind(key)
        .bind(i64::from(limit) + 1)
        .fetch_all(&self.0)
        .await?;
        let next_cursor = if entries.len() > limit as usize {
            entries.truncate(limit as usize);
            entries
                .last()
                .map(|entry| encode_cursor(scope, &entry.item))
        } else {
            None
        };
        Ok(Page {
            entries,
            next_cursor,
        })
    }
}

fn encode_cursor(scope: String, item: &Item) -> String {
    let cursor = Cursor {
        scope,
        order: item.order.clone(),
        key: item.key.clone(),
    };
    hex::encode(serde_json::to_vec(&cursor).expect("cursor serializes"))
}

fn decode_cursor(text: &str, scope: &str) -> Result<(Vec<i64>, String), Error> {
    let invalid = || Error::Invalid("invalid cursor".into());
    if text.len() > 32_768 {
        return Err(invalid());
    }
    let bytes = hex::decode(text).map_err(|_| invalid())?;
    let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if cursor.scope != scope {
        return Err(Error::Invalid("cursor belongs to another query".into()));
    }
    Ok((cursor.order, cursor.key))
}
