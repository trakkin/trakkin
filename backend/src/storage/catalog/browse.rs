use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{FromRow, PgConnection, types::Json};
use uuid::Uuid;

use super::{CatalogError, CatalogStore, search};
use crate::models::catalog::Item;

const MAX_ANCESTORS: usize = 32;
const MAX_PAGE_SIZE: u32 = 100;

#[derive(Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct Browse {
    /// Raw parent item key, without the hex encoding used in item paths. Omit to start at the root.
    pub parent: Option<String>,
    /// Include all levels below the parent instead of just its immediate children.
    #[serde(default)]
    pub descendants: bool,
    /// Case-insensitive substring of the item title.
    pub search: Option<String>,
    #[doc = "Filters as JSON, for example `{\"match\":\"all\",\"filters\":[{\"field\":\"title\",\"op\":\"ct\",\"values\":[\"Dune\"]}]}`. List the library's filters for its fields and operators."]
    pub filter: Option<String>,
    /// Maximum items per page. Defaults to 60.
    #[param(minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
    /// Continue with `nextCursor` from the same library, branch and filters.
    pub cursor: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub entries: Vec<Entry>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub item: Item,
    pub has_children: bool,
    pub ancestors: Vec<Ancestor>,
}

#[derive(Serialize, FromRow)]
pub struct Ancestor {
    pub key: String,
    pub title: String,
}

#[derive(Deserialize, Serialize)]
struct Cursor {
    scope: String,
    order: Vec<i64>,
    key: String,
}

type Parents = BTreeMap<String, (String, Option<String>)>;

impl Browse {
    fn page_size(&self) -> Result<u32, CatalogError> {
        let limit = self.limit.unwrap_or(60);
        if !(1..=MAX_PAGE_SIZE).contains(&limit) {
            return Err(CatalogError::Invalid(format!(
                "limit must be between 1 and {MAX_PAGE_SIZE}"
            )));
        }
        Ok(limit)
    }

    fn scope(&self, library_id: Uuid) -> String {
        let scope = (
            library_id,
            &self.parent,
            self.descendants,
            &self.search,
            &self.filter,
        );
        hex::encode(Sha256::digest(
            serde_json::to_vec(&scope).expect("catalog scope serializes"),
        ))
    }
}

impl CatalogStore {
    pub async fn item(
        &self,
        user_id: Uuid,
        library_id: Uuid,
        key: &str,
    ) -> Result<Item, CatalogError> {
        self.require_ownership(user_id, library_id).await?;
        let Json(item) = sqlx::query_scalar(
            r#"
SELECT document
FROM catalog_items
WHERE
    library_id = $1
    AND item_key = $2
    AND removed_at IS NULL
"#,
        )
        .bind(library_id)
        .bind(key)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(CatalogError::Unavailable)?;
        Ok(item)
    }

    pub async fn browse(
        &self,
        user_id: Uuid,
        library_id: Uuid,
        browse: Browse,
    ) -> Result<Page, CatalogError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        Self::require_ownership_in(&mut *tx, user_id, library_id).await?;
        let limit = browse.page_size()?;
        let scope = browse.scope(library_id);
        let after = browse
            .cursor
            .as_deref()
            .map(|text| decode_cursor(text, &scope))
            .transpose()?;
        let mut rows = search::list(&mut tx, library_id, &browse, after, limit).await?;
        let next_cursor = if rows.len() > limit as usize {
            rows.truncate(limit as usize);
            rows.last().map(|row| encode_cursor(scope, &row.document))
        } else {
            None
        };
        let parents = if browse.descendants {
            load_parents(&mut tx, library_id, &rows).await?
        } else {
            Parents::new()
        };
        tx.commit().await?;
        let entries = rows
            .into_iter()
            .map(|row| {
                let item = row.document;
                let ancestors = ancestor_trail(&parents, item.parent.as_deref());
                Entry {
                    item,
                    has_children: row.has_children,
                    ancestors,
                }
            })
            .collect();
        Ok(Page {
            entries,
            next_cursor,
        })
    }
}

async fn load_parents(
    tx: &mut PgConnection,
    library_id: Uuid,
    rows: &[search::Row],
) -> Result<Parents, CatalogError> {
    let mut parents = Parents::new();
    let mut keys: BTreeSet<_> = rows
        .iter()
        .filter_map(|row| row.document.parent.clone())
        .collect();
    for _ in 0..MAX_ANCESTORS {
        if keys.is_empty() {
            break;
        }
        let batch: Vec<(String, String, Option<String>)> = sqlx::query_as(
            r#"
SELECT item_key, title, parent_key
FROM catalog_items
WHERE library_id = $1 AND item_key = ANY($2) AND removed_at IS NULL
"#,
        )
        .bind(library_id)
        .bind(keys.into_iter().collect::<Vec<_>>())
        .fetch_all(&mut *tx)
        .await?;
        keys = batch
            .iter()
            .filter_map(|(_, _, parent)| parent.clone())
            .collect();
        for (key, title, parent) in batch {
            parents.insert(key, (title, parent));
        }
        keys.retain(|key| !parents.contains_key(key));
    }
    Ok(parents)
}

fn ancestor_trail<'a>(parents: &'a Parents, mut key: Option<&'a str>) -> Vec<Ancestor> {
    let mut trail: Vec<Ancestor> = Vec::new();
    while let Some(id) = key {
        let Some((title, next)) = parents.get(id) else {
            break;
        };
        if trail.len() == MAX_ANCESTORS || trail.iter().any(|ancestor| ancestor.key == id) {
            break;
        }
        trail.push(Ancestor {
            key: id.into(),
            title: title.clone(),
        });
        key = next.as_deref();
    }
    trail.reverse();
    trail
}

fn encode_cursor(scope: String, item: &Item) -> String {
    let cursor = Cursor {
        scope,
        order: item.order.clone(),
        key: item.key.clone(),
    };
    hex::encode(serde_json::to_vec(&cursor).expect("cursor serializes"))
}

fn decode_cursor(text: &str, scope: &str) -> Result<(Vec<i64>, String), CatalogError> {
    let invalid = || CatalogError::Invalid("invalid cursor".into());
    if text.len() > 32_768 {
        return Err(invalid());
    }
    let bytes = hex::decode(text).map_err(|_| invalid())?;
    let cursor: Cursor = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if cursor.scope != scope {
        return Err(CatalogError::Invalid(
            "cursor belongs to another query".into(),
        ));
    }
    Ok((cursor.order, cursor.key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ancestor_trails_are_root_first_bounded_and_cycle_safe() {
        let mut parents = BTreeMap::from([
            ("season".into(), ("Season".into(), Some("series".into()))),
            ("series".into(), ("Series".into(), None)),
        ]);
        let trail = ancestor_trail(&parents, Some("season"));
        assert_eq!(
            trail.iter().map(|a| a.title.as_str()).collect::<Vec<_>>(),
            ["Series", "Season"]
        );
        assert!(ancestor_trail(&parents, Some("missing")).is_empty());
        parents.get_mut("series").unwrap().1 = Some("season".into());
        assert_eq!(ancestor_trail(&parents, Some("season")).len(), 2);
        for i in 0..40 {
            parents.insert(i.to_string(), (i.to_string(), Some((i + 1).to_string())));
        }
        assert_eq!(ancestor_trail(&parents, Some("0")).len(), MAX_ANCESTORS);
    }
}
