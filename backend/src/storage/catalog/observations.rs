use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use sqlx::{PgConnection, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{CatalogStore, Error, advance, check_target};
use crate::models::catalog::{Item, SourceTarget};

#[derive(Default)]
pub(super) struct Changes {
    state: bool,
    pub addresses: bool,
}

pub(super) struct ScanStamp {
    pub id: Uuid,
    pub started_at: OffsetDateTime,
}

#[derive(sqlx::FromRow)]
struct Previous {
    item_key: String,
    #[sqlx(json)]
    document: Item,
    observed_at: OffsetDateTime,
    removed_at: Option<OffsetDateTime>,
    scan_id: Option<Uuid>,
}

#[derive(Serialize)]
struct Document<'a> {
    item_key: &'a str,
    parent_key: Option<&'a str>,
    title: &'a str,
    document: &'a Item,
    sort_order: &'a [i64],
    item_references: Vec<&'a str>,
    address_roots: BTreeSet<String>,
    tracked: bool,
    changed: bool,
}

impl Changes {
    pub fn any(&self) -> bool {
        self.state || self.addresses
    }
}

impl CatalogStore {
    pub async fn record(&self, target: &SourceTarget, item: &Item) -> Result<(), Error> {
        let mut tx = self.0.begin().await?;
        record_observation(&mut tx, target, item).await?;
        tx.commit().await?;
        Ok(())
    }
}

pub(crate) async fn record_observation(
    tx: &mut PgConnection,
    target: &SourceTarget,
    item: &Item,
) -> Result<(), Error> {
    check_target(tx, target).await?;
    record_items(tx, target.id, std::slice::from_ref(item), None).await?;
    Ok(())
}

pub(super) async fn record_items(
    tx: &mut PgConnection,
    source: Uuid,
    items: &[Item],
    scan: Option<ScanStamp>,
) -> Result<Changes, Error> {
    let mut changed = Changes::default();
    if items.is_empty() {
        return Ok(changed);
    }
    let keys = items
        .iter()
        .map(|item| item.key.as_str())
        .collect::<BTreeSet<_>>();
    if keys.len() != items.len() {
        return Err(Error::Invalid("Duplicate catalog item in page".into()));
    }
    let previous = sqlx::query_as::<_, Previous>(
        r#"
SELECT item_key, document, observed_at, removed_at, scan_id
FROM catalog_items JOIN catalog_sightings USING (source_id, item_key)
WHERE source_id = $1 AND item_key = any($2)
"#,
    )
    .bind(source)
    .bind(keys.into_iter().collect::<Vec<_>>())
    .fetch_all(&mut *tx)
    .await?;
    let previous = previous
        .into_iter()
        .map(|entry| (entry.item_key.clone(), entry))
        .collect::<BTreeMap<_, _>>();
    let mut sightings = Vec::with_capacity(items.len());
    let mut updated = Vec::new();
    for item in items {
        let prior = previous.get(&item.key);
        if let (Some(scan), Some(entry)) = (&scan, prior) {
            if entry.scan_id == Some(scan.id) {
                return Err(Error::Invalid(
                    "Catalog page repeated an earlier item".into(),
                ));
            }
            if entry
                .removed_at
                .is_some_and(|removed| removed > scan.started_at)
            {
                continue;
            }
        }
        sightings.push(item.key.as_str());
        if let (Some(scan), Some(entry)) = (&scan, prior)
            && entry.observed_at > scan.started_at
        {
            continue;
        }
        let old = prior
            .filter(|entry| entry.removed_at.is_none())
            .map(|entry| &entry.document);
        if old == Some(item) {
            continue;
        }
        let tracked = item.state.as_ref().is_none_or(|state| state.tracked);
        let state_changed = observations_changed(old, item);
        let addresses_changed = old.is_none_or(|previous| {
            !previous.same_interpretation(item)
                || previous.state.as_ref().is_none_or(|state| state.tracked) != tracked
        });
        changed.state |= state_changed;
        changed.addresses |= addresses_changed;
        updated.push(Document {
            item_key: &item.key,
            parent_key: item.parent.as_deref(),
            title: &item.title,
            document: item,
            sort_order: &item.order,
            item_references: item.references().collect(),
            address_roots: item.address_roots(),
            tracked,
            changed: state_changed || addresses_changed,
        });
    }
    let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut *tx)
        .await?;
    if !updated.is_empty() {
        let revision = if changed.any() {
            advance(tx, source, changed.addresses).await?
        } else {
            0
        };
        sqlx::query(
            r#"
INSERT INTO catalog_items (
    source_id, item_key, parent_key, sort_order, title, item_references,
    document, tracked, address_roots,
    revision
)
SELECT
    $1 AS source_id, entry.item_key, entry.parent_key, entry.sort_order,
    entry.title, entry.item_references,
    entry.document,
    entry.tracked,
    entry.address_roots,
    CASE WHEN entry.changed THEN $3 ELSE 0 END AS revision
FROM
    jsonb_to_recordset($2)
        AS entry (
            item_key text, parent_key text, title text,
            document jsonb,
            sort_order bigint[],
            item_references text[],
            address_roots text[],
            tracked boolean, changed boolean
        )
ON CONFLICT (source_id, item_key) DO UPDATE SET
    parent_key = excluded.parent_key, sort_order = excluded.sort_order,
    title = excluded.title, item_references = excluded.item_references,
    document = excluded.document, tracked = excluded.tracked,
    address_roots = excluded.address_roots,
    revision = greatest(catalog_items.revision, excluded.revision),
    removed_at = NULL
"#,
        )
        .bind(source)
        .bind(Json(&updated))
        .bind(revision)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        r#"
INSERT INTO catalog_sightings AS seen (
    source_id, item_key, scan_id, observed_at
)
SELECT $1 AS source_id, item_key, $2 AS scan_id, $3 AS observed_at
FROM unnest($4::text[]) AS items (item_key)
ON CONFLICT (source_id, item_key) DO UPDATE SET
    scan_id = coalesce(excluded.scan_id, seen.scan_id),
    observed_at = CASE
        WHEN seen.observed_at > $5 THEN seen.observed_at
        ELSE excluded.observed_at
    END
"#,
    )
    .bind(source)
    .bind(scan.as_ref().map(|scan| scan.id))
    .bind(now)
    .bind(sightings)
    .bind(scan.map(|scan| scan.started_at))
    .execute(&mut *tx)
    .await?;
    Ok(changed)
}

fn observations_changed(previous: Option<&Item>, next: &Item) -> bool {
    match (
        previous.and_then(|item| item.state.as_ref()),
        next.state.as_ref(),
    ) {
        (None, None) => false,
        (Some(a), Some(b)) => {
            a.tracked != b.tracked
                || (a.fields != b.fields
                    && (a.fields.len() != b.fields.len()
                        || a.fields.iter().any(|field| !b.fields.contains(field))))
        }
        _ => true,
    }
}
