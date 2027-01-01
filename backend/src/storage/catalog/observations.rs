use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

use serde::Serialize;
use sqlx::{PgConnection, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{CatalogError, CatalogStore, advance, check_target};
use crate::{
    models::catalog::{Artwork, FieldValue, Item, LibraryTarget},
    storage::activity::ObservedChange,
};

#[derive(Default)]
pub(super) struct Changes {
    state: bool,
    pub addresses: bool,
}

pub(super) struct Observation<'a> {
    pub artifact: Uuid,
    pub scan: Option<ScanStamp>,
    pub activity: bool,
    pub write: Option<ConfirmedWrite<'a>>,
}

pub(super) struct ScanStamp {
    pub id: Uuid,
    pub started_at: OffsetDateTime,
}

pub(super) struct ConfirmedWrite<'a> {
    id: Uuid,
    fields: &'a [FieldValue],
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
    artwork: &'a Artwork,
    #[serde(flatten)]
    filters: super::projection::Filters,
    document: Cow<'a, Item>,
    #[serde(skip)]
    fields: &'a [FieldValue],
    sort_order: &'a [i64],
    item_references: Vec<&'a str>,
    address_roots: BTreeSet<String>,
    tracked: bool,
    version_changed: bool,
}

#[derive(Serialize)]
struct Activity<'a> {
    item_key: &'a str,
    title: &'a str,
    details: ObservedChange,
}

impl Changes {
    pub fn any(&self) -> bool {
        self.state || self.addresses
    }
}

impl CatalogStore {
    pub async fn record(&self, target: &LibraryTarget, item: &Item) -> Result<(), CatalogError> {
        let mut tx = self.pool.begin().await?;
        record_observation(&mut tx, target, item, None).await?;
        tx.commit().await?;
        Ok(())
    }
}

pub(crate) async fn record_observation(
    tx: &mut PgConnection,
    target: &LibraryTarget,
    item: &Item,
    change: Option<(Uuid, &[FieldValue])>,
) -> Result<(), CatalogError> {
    let user_id = check_target(tx, target).await?;
    let observation = Observation {
        artifact: target.artifact,
        scan: None,
        activity: change.is_none(),
        write: change.map(|(id, fields)| ConfirmedWrite { id, fields }),
    };
    record_items(
        tx,
        target.id,
        user_id,
        std::slice::from_ref(item),
        observation,
    )
    .await?;
    Ok(())
}

pub(super) async fn record_items(
    tx: &mut PgConnection,
    library_id: Uuid,
    user_id: Uuid,
    items: &[Item],
    observation: Observation<'_>,
) -> Result<Changes, CatalogError> {
    let mut changed = Changes::default();
    if items.is_empty() {
        return Ok(changed);
    }
    let keys = items
        .iter()
        .map(|item| item.key.as_str())
        .collect::<BTreeSet<_>>();
    if keys.len() != items.len() {
        return Err(CatalogError::Invalid(
            "Duplicate catalog item in page".into(),
        ));
    }
    let previous = sqlx::query_as::<_, Previous>(
        r#"
SELECT item_key, document, observed_at, removed_at, scan_id
FROM catalog_items JOIN catalog_sightings USING (library_id, item_key)
WHERE library_id = $1 AND item_key = any($2)
"#,
    )
    .bind(library_id)
    .bind(keys.into_iter().collect::<Vec<_>>())
    .fetch_all(&mut *tx)
    .await?;
    let previous = previous
        .into_iter()
        .map(|entry| (entry.item_key.clone(), entry))
        .collect::<BTreeMap<_, _>>();
    let scan = observation.scan.as_ref().map(|scan| scan.id);
    let mut sightings = Vec::with_capacity(items.len());
    let mut updated = Vec::new();
    let mut activity = Vec::new();
    let confirmed = observation
        .write
        .as_ref()
        .is_some_and(|write| !write.fields.is_empty());
    for item in items {
        let prior = previous.get(&item.key);
        if let (Some(scan), Some(entry)) = (&observation.scan, prior) {
            if entry.scan_id == Some(scan.id) {
                return Err(CatalogError::Invalid(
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
        if let (Some(scan), Some(entry)) = (&observation.scan, prior)
            && entry.observed_at > scan.started_at
        {
            continue;
        }
        let old = prior
            .filter(|entry| entry.removed_at.is_none())
            .map(|entry| &entry.document);
        let mut document = Cow::Borrowed(item);
        if item.rating_scale.is_none()
            && let Some(scale) = old
                .filter(|previous| previous.capability_profile == item.capability_profile)
                .and_then(|previous| previous.rating_scale.as_ref())
        {
            document.to_mut().rating_scale = Some(scale.clone());
        }
        if !confirmed && old == Some(document.as_ref()) {
            continue;
        }
        let tracked = item.state.as_ref().is_none_or(|state| state.tracked);
        let state_changed = observations_changed(old, item);
        let addresses_changed = old.is_none_or(|previous| {
            !previous.same_interpretation(&document)
                || previous.state.as_ref().is_none_or(|state| state.tracked) != tracked
        });
        changed.state |= confirmed || state_changed;
        changed.addresses |= addresses_changed;
        if observation.activity
            && (old.is_some() || tracked)
            && let Some(details) = ObservedChange::between(old, item)
        {
            activity.push(Activity {
                item_key: &item.key,
                title: &item.title,
                details,
            });
        }
        updated.push(Document {
            item_key: &item.key,
            parent_key: item.parent.as_deref(),
            title: &item.title,
            artwork: &item.artwork,
            filters: super::projection::Filters::from(item),
            document,
            fields: item.state.as_ref().map_or(&[], |state| &state.fields),
            sort_order: &item.order,
            item_references: item.references().collect(),
            address_roots: item.address_roots(),
            tracked,
            version_changed: state_changed || addresses_changed,
        });
    }
    let now: OffsetDateTime = sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut *tx)
        .await?;
    if !updated.is_empty() {
        let revision = if changed.any() {
            advance(tx, library_id, changed.addresses).await?
        } else {
            0
        };
        sqlx::query(
            r#"
INSERT INTO catalog_items (
    library_id, item_key, parent_key, sort_order, title, item_references,
    document, tracked, address_roots, changed_revision,
    valid_from, version_artifact, version_scan, version_write,
    attributes,
    artwork,
    status,
    completed,
    completions,
    rating,
    started,
    finished
)
SELECT
    $1 AS library_id, entry.item_key, entry.parent_key, entry.sort_order,
    entry.title, entry.item_references,
    entry.document,
    entry.tracked,
    entry.address_roots,
    $3 AS changed_revision,
    CASE WHEN entry.version_changed THEN $3 ELSE 0 END AS valid_from,
    $4 AS version_artifact, $5 AS version_scan, $6 AS version_write,
    entry.attributes,
    entry.artwork,
    entry.status,
    entry.completed,
    entry.completions,
    entry.rating,
    entry.started,
    entry.finished
FROM
    jsonb_to_recordset($2)
        AS entry (
            item_key text, parent_key text, title text,
            attributes catalog_attribute[], artwork catalog_artwork,
            status text,
            completed boolean,
            completions bigint,
            rating numeric,
            started text,
            finished text,
            document jsonb,
            sort_order bigint[],
            item_references text[],
            address_roots text[],
            tracked boolean, version_changed boolean
        )
ON CONFLICT (library_id, item_key) DO UPDATE SET
    parent_key = excluded.parent_key, sort_order = excluded.sort_order,
    title = excluded.title, item_references = excluded.item_references,
    document = excluded.document, tracked = excluded.tracked,
    address_roots = excluded.address_roots,
    attributes = excluded.attributes,
    artwork = excluded.artwork,
    status = excluded.status,
    completed = excluded.completed,
    completions = excluded.completions,
    rating = excluded.rating,
    started = excluded.started,
    finished = excluded.finished,
    changed_revision
    = greatest(catalog_items.changed_revision, excluded.changed_revision),
    valid_from = greatest(catalog_items.valid_from, excluded.valid_from),
    version_at = CASE
        WHEN excluded.valid_from > catalog_items.valid_from
            THEN excluded.version_at
        ELSE catalog_items.version_at
    END,
    version_artifact = CASE
        WHEN excluded.valid_from > catalog_items.valid_from
            THEN excluded.version_artifact
        ELSE catalog_items.version_artifact
    END,
    version_write = CASE
        WHEN excluded.valid_from > catalog_items.valid_from
            THEN excluded.version_write
        ELSE catalog_items.version_write
    END,
    version_scan = CASE
        WHEN excluded.valid_from > catalog_items.valid_from
            THEN excluded.version_scan
        ELSE catalog_items.version_scan
    END,
    removed_at = NULL
"#,
        )
        .bind(library_id)
        .bind(Json(&updated))
        .bind(revision)
        .bind(observation.artifact)
        .bind(scan)
        .bind(observation.write.as_ref().map(|w| w.id))
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        r#"
INSERT INTO catalog_sightings AS seen (
    library_id, item_key, scan_id, observed_at
)
SELECT $1 AS library_id, item_key, $2 AS scan_id, $3 AS observed_at
FROM unnest($4::text[]) AS items (item_key)
ON CONFLICT (library_id, item_key) DO UPDATE SET
    scan_id = coalesce(excluded.scan_id, seen.scan_id),
    observed_at = CASE
        WHEN seen.observed_at > $5 THEN seen.observed_at
        ELSE excluded.observed_at
    END
"#,
    )
    .bind(library_id)
    .bind(scan)
    .bind(now)
    .bind(sightings)
    .bind(observation.scan.as_ref().map(|scan| scan.started_at))
    .execute(&mut *tx)
    .await?;
    record_origins(tx, library_id, &updated, &previous, observation.write).await?;
    if !activity.is_empty() {
        sqlx::query(
            r#"
INSERT INTO activity (
    user_id, kind, status, library_id, item_key, title, details
)
SELECT
    $1 AS user_id, 'change' AS kind, 'observed' AS status, $2 AS library_id,
    entry.item_key,
    entry.title,
    entry.details
FROM jsonb_to_recordset($3) AS entry (item_key text, title text, details jsonb)
"#,
        )
        .bind(user_id)
        .bind(library_id)
        .bind(Json(activity))
        .execute(tx)
        .await?;
    }
    Ok(changed)
}

async fn record_origins(
    tx: &mut PgConnection,
    library_id: Uuid,
    updates: &[Document<'_>],
    previous: &BTreeMap<String, Previous>,
    write: Option<ConfirmedWrite<'_>>,
) -> Result<(), CatalogError> {
    let mut items = Vec::new();
    let mut fields = Vec::new();
    for update in updates {
        let Some(old) = previous.get(update.item_key) else {
            continue;
        };
        for prior in old.document.state.iter().flat_map(|state| &state.fields) {
            if !update.fields.contains(prior) {
                items.push(update.item_key);
                fields.push(Json(&prior.field));
            }
        }
    }
    if !fields.is_empty() {
        sqlx::query(
            r#"
DELETE FROM catalog_field_origins
WHERE library_id = $1 AND (item_key, field_key) IN (
    SELECT * FROM unnest($2::text[], $3::jsonb[])
)
"#,
        )
        .bind(library_id)
        .bind(items)
        .bind(fields)
        .execute(&mut *tx)
        .await?;
    }
    if let Some(write) = write {
        for update in updates {
            let fields = update
                .fields
                .iter()
                .filter(|field| {
                    previous
                        .get(update.item_key)
                        .and_then(|old| old.document.state.as_ref())
                        .and_then(|state| state.value(&field.field))
                        != Some(&field.value)
                })
                .filter(|field| {
                    write
                        .fields
                        .iter()
                        .any(|v| v.field == field.field && v.value == field.value)
                })
                .map(|v| Json(&v.field))
                .collect::<Vec<_>>();
            sqlx::query(
                r#"
INSERT INTO catalog_field_origins (library_id, item_key, field_key, write_id)
SELECT $1 AS library_id, $2 AS item_key, field_key, $4 AS write_id
FROM unnest($3::jsonb[]) AS fields (field_key)
ON CONFLICT (library_id, item_key, field_key) DO UPDATE
    SET write_id = excluded.write_id
"#,
            )
            .bind(library_id)
            .bind(update.item_key)
            .bind(fields)
            .bind(write.id)
            .execute(&mut *tx)
            .await?;
        }
    }
    Ok(())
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
