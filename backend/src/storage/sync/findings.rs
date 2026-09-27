use serde::Serialize;
use sqlx::{FromRow, PgConnection};
use utoipa::ToSchema;
use uuid::Uuid;

use super::{Error, SyncStore};
use crate::services::sync::{FindingKind, Findings};

const GROUP_PAGE: usize = 25;
const ITEM_PAGE: usize = 30;

#[derive(Debug, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "One group of findings from a run.")]
pub struct Finding {
    #[doc = "Use this group ID to request the affected items."]
    pub id: Uuid,
    pub run_id: Uuid,
    pub policy_id: Option<Uuid>,
    pub run_name: String,
    #[doc = "When the run started, in Unix milliseconds."]
    pub created_at: i64,
    pub kind: FindingKind,
    pub source_id: Option<Uuid>,
    #[doc = "Total occurrences in the group, including items on later pages."]
    pub count: i64,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Groups ordered by run creation time, newest first.")]
pub struct FindingsPage {
    pub groups: Vec<Finding>,
    pub next_cursor: Option<Uuid>,
}

#[derive(Debug, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "Evidence for an individual finding. Run-wide diagnostics may have no associated item."
)]
pub struct FindingItem {
    #[doc = "Position within this finding group."]
    pub position: i32,
    pub title: Option<String>,
    pub item_key: Option<String>,
    pub reference: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A page of evidence for one finding group. `nextCursor` is a position, not an item ID."
)]
pub struct FindingItemsPage {
    pub items: Vec<FindingItem>,
    pub next_cursor: Option<i32>,
}

impl SyncStore {
    pub async fn findings(
        &self,
        run: Option<Uuid>,
        cursor: Option<Uuid>,
    ) -> Result<FindingsPage, Error> {
        let mut groups: Vec<Finding> = sqlx::query_as(
            r#"
WITH latest AS (
    SELECT DISTINCT ON (policy_id) id
    FROM sync_runs
    WHERE
        $1 IS NULL AND policy_id IS NOT NULL
        AND status NOT IN ('queued', 'planning', 'cancelled')
    ORDER BY policy_id, created_at DESC, id DESC
)

SELECT
    g.id, g.run_id, r.policy_id, r.name AS run_name,
    (extract(EPOCH FROM r.created_at) * 1000)::bigint AS created_at,
    g.kind, g.source_id, g.count
FROM sync_finding_groups g
JOIN sync_runs r ON r.id = g.run_id
WHERE
    (r.id = $1 OR ($1 IS NULL AND r.id IN (SELECT id FROM latest)))
    AND ($2 IS NULL OR (r.created_at, g.id) < (
        SELECT anchor.created_at, pointer.id
        FROM sync_finding_groups pointer
        JOIN sync_runs anchor ON anchor.id = pointer.run_id
        WHERE pointer.id = $2
    ))
ORDER BY r.created_at DESC, g.id DESC
LIMIT $3
"#,
        )
        .bind(run)
        .bind(cursor)
        .bind((GROUP_PAGE + 1) as i64)
        .fetch_all(&self.0)
        .await?;
        let more = groups.len() > GROUP_PAGE;
        groups.truncate(GROUP_PAGE);
        let next_cursor = more.then(|| groups.last().expect("nonempty page").id);
        Ok(FindingsPage {
            groups,
            next_cursor,
        })
    }

    pub async fn finding_items(
        &self,
        group: Uuid,
        cursor: Option<i32>,
    ) -> Result<FindingItemsPage, Error> {
        let mut items: Vec<FindingItem> = sqlx::query_as(
            r#"
SELECT position, title, item_key, reference, detail
FROM sync_finding_items
WHERE group_id = $1 AND position > $2
ORDER BY position
LIMIT $3
"#,
        )
        .bind(group)
        .bind(cursor.unwrap_or(0))
        .bind((ITEM_PAGE + 1) as i64)
        .fetch_all(&self.0)
        .await?;
        let more = items.len() > ITEM_PAGE;
        items.truncate(ITEM_PAGE);
        let next_cursor = more.then(|| items.last().expect("nonempty page").position);
        Ok(FindingItemsPage { items, next_cursor })
    }
}

pub(super) async fn insert_findings(
    tx: &mut PgConnection,
    run: Uuid,
    findings: &Findings,
) -> Result<(), Error> {
    for (summary, records) in findings.groups() {
        let group: Uuid = sqlx::query_scalar(
            r#"
INSERT INTO sync_finding_groups (run_id, kind, source_id, count)
VALUES ($1, $2, $3, $4) RETURNING id
"#,
        )
        .bind(run)
        .bind(summary.kind)
        .bind(summary.source_id)
        .bind(summary.count)
        .fetch_one(&mut *tx)
        .await?;
        let mut offset = 0_i64;
        for chunk in records.chunks(500) {
            sqlx::query(
                r#"
INSERT INTO sync_finding_items (
    group_id, position, title, item_key, reference, detail
)
SELECT
    $1 AS group_id, $2::bigint + entry.position AS position,
    entry.title, entry.item_key, entry.reference, entry.detail
FROM
    unnest($3::text[], $4::text[], $5::text[], $6::text[]) WITH ORDINALITY
        AS entry (title, item_key, reference, detail, position)
"#,
            )
            .bind(group)
            .bind(offset)
            .bind(
                chunk
                    .iter()
                    .map(|entry| entry.title.as_deref())
                    .collect::<Vec<_>>(),
            )
            .bind(
                chunk
                    .iter()
                    .map(|entry| entry.item_key.as_deref())
                    .collect::<Vec<_>>(),
            )
            .bind(
                chunk
                    .iter()
                    .map(|entry| entry.reference.as_deref())
                    .collect::<Vec<_>>(),
            )
            .bind(
                chunk
                    .iter()
                    .map(|entry| entry.detail.as_deref())
                    .collect::<Vec<_>>(),
            )
            .execute(&mut *tx)
            .await?;
            offset += chunk.len() as i64;
        }
    }
    Ok(())
}
