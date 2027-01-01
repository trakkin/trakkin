use sqlx::{FromRow, PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

use super::{Browse, CatalogError, filters::Filters};
use crate::{models::catalog::Item, storage::contains_pattern};

const MAX_TITLE_BYTES: usize = 2048;

pub(super) const HAS_CHILDREN: &str = "EXISTS (
    SELECT 1 FROM catalog_items child
    WHERE child.library_id = media.library_id
      AND child.parent_key = media.item_key
      AND child.tracked AND child.removed_at IS NULL
)";

#[derive(FromRow)]
pub(super) struct Row {
    #[sqlx(json)]
    pub document: Item,
    pub has_children: bool,
}

fn restrict_parent(sql: &mut QueryBuilder<Postgres>, library_id: Uuid, browse: &Browse) {
    match (browse.parent.as_deref(), browse.descendants) {
        (None, true) => (),
        (None, false) => {
            sql.push(" AND media.parent_key IS NULL");
        }
        (Some(parent), false) => {
            sql.push(" AND media.parent_key = ").push_bind(parent);
        }
        (Some(parent), true) => {
            sql.push(
                r#" AND media.item_key IN (
                WITH RECURSIVE branch(library_id, item_key) AS (
                    SELECT library_id, item_key FROM catalog_items
                    WHERE tracked AND removed_at IS NULL AND library_id = "#,
            )
            .push_bind(library_id)
            .push(" AND parent_key = ")
            .push_bind(parent)
            .push(
                r#"
                    UNION
                    SELECT child.library_id, child.item_key
                    FROM branch JOIN catalog_items child
                      ON child.library_id = branch.library_id AND child.parent_key = branch.item_key
                    WHERE child.tracked AND child.removed_at IS NULL
                )
                SELECT item_key FROM branch
            )"#,
            );
        }
    }
}

pub(super) async fn list(
    tx: &mut PgConnection,
    library_id: Uuid,
    browse: &Browse,
    after: Option<(Vec<i64>, String)>,
    limit: u32,
) -> Result<Vec<Row>, CatalogError> {
    let title = browse.search.as_deref().unwrap_or_default().trim();
    if title.len() > MAX_TITLE_BYTES || title.contains('\0') {
        return Err(CatalogError::Invalid(
            "invalid or oversized title search".into(),
        ));
    }
    let filters = Filters::parse(browse.filter.as_deref().unwrap_or_default())?;
    let mut sql = QueryBuilder::new("SELECT media.document, ");
    sql.push(HAS_CHILDREN)
        .push(
            " AS has_children FROM catalog_items media
             WHERE media.tracked AND media.removed_at IS NULL AND media.library_id = ",
        )
        .push_bind(library_id);
    restrict_parent(&mut sql, library_id, browse);
    if !title.is_empty() {
        sql.push(" AND media.title ILIKE ")
            .push_bind(contains_pattern(title));
    }
    filters.push(&mut sql);
    if let Some((order, key)) = after {
        sql.push(" AND (media.sort_order, media.item_key) > (")
            .push_bind(order)
            .push(", ")
            .push_bind(key)
            .push(")");
    }
    sql.push(" ORDER BY media.sort_order, media.item_key LIMIT ")
        .push_bind(i64::from(limit) + 1);
    if browse.filter.is_some() || browse.search.is_some() {
        sqlx::query("SET LOCAL statement_timeout = '5s'")
            .execute(&mut *tx)
            .await?;
    }
    sql.build_query_as()
        .fetch_all(tx)
        .await
        .map_err(search_error)
}

fn search_error(error: sqlx::Error) -> CatalogError {
    if error.as_database_error().and_then(|e| e.code()).as_deref() == Some("57014") {
        CatalogError::Invalid("Search took too long. Narrow the search or filters.".into())
    } else {
        CatalogError::Database(error)
    }
}
