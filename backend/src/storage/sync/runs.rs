use serde::Serialize;
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use super::{
    ReviewImpact, Run, RunDetail, RunStatus, SyncError, SyncStore, WriteDetail, WriteGroup,
};
use crate::models::sync::ContentEvidence;

const RUN_PAGE: usize = 25;
const WRITE_PAGE: usize = 25;

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Runs in your workspace matching the filters, newest first.")]
pub struct RunPage {
    pub runs: Vec<Run>,
    pub next_cursor: Option<Uuid>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WritePage {
    pub writes: Vec<WriteDetail>,
    pub next_cursor: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct Details {
    #[sqlx(flatten)]
    run: Run,
    #[sqlx(flatten)]
    impact: ReviewImpact,
    #[sqlx(json(nullable))]
    content_evidence: Option<ContentEvidence>,
}

impl SyncStore {
    pub async fn runs(
        &self,
        user_id: Uuid,
        policy: Option<Uuid>,
        status: Option<RunStatus>,
        cursor: Option<Uuid>,
    ) -> Result<RunPage, SyncError> {
        let mut runs: Vec<Run> = sqlx::query_as(
            r#"
SELECT
    r.id, r.review_token, r.policy_id, r.trigger, r.name, r.status,
    (extract(EPOCH FROM r.created_at) * 1000)::bigint AS created_at,
    (SELECT count(*) FROM sync_writes w WHERE w.run_id = r.id) AS write_count,
    coalesce(
        (SELECT sum(g.count) FROM sync_finding_groups g WHERE g.run_id = r.id),
        0
    )::bigint AS finding_count
FROM sync_runs r
WHERE
    r.user_id = $1
    AND ($2 IS NULL OR r.policy_id = $2)
    AND ($3 IS NULL OR r.status = $3)
    AND ($4 IS NULL OR (r.created_at, r.id) < (
        SELECT anchor.created_at, anchor.id
        FROM sync_runs anchor
        WHERE anchor.id = $4 AND anchor.user_id = $1
    ))
ORDER BY r.created_at DESC, r.id DESC
LIMIT $5
"#,
        )
        .bind(user_id)
        .bind(policy)
        .bind(status)
        .bind(cursor)
        .bind((RUN_PAGE + 1) as i64)
        .fetch_all(&self.pool)
        .await?;
        let more = runs.len() > RUN_PAGE;
        runs.truncate(RUN_PAGE);
        let next_cursor = more.then(|| runs.last().expect("nonempty page").id);
        Ok(RunPage { runs, next_cursor })
    }

    pub async fn run(&self, user_id: Uuid, id: Uuid) -> Result<RunDetail, SyncError> {
        let details: Details = sqlx::query_as(
            r#"
SELECT
    r.id, r.review_token, r.policy_id, r.trigger, r.name, r.status,
    (extract(EPOCH FROM r.created_at) * 1000)::bigint AS created_at,
    counts.*,
    coalesce(
        (SELECT sum(g.count) FROM sync_finding_groups g WHERE g.run_id = r.id),
        0
    )::bigint AS finding_count,
    r.content_evidence
FROM sync_runs r
CROSS JOIN
    LATERAL (
        SELECT
            count(*) AS write_count,
            count(*) FILTER (WHERE reviewing) AS pending,
            count(*) FILTER (WHERE reviewing AND 'entry' = any(impact))
                AS entries,
            count(*) FILTER (
                WHERE reviewing AND 'entry_removal' = any(impact)
            ) AS entry_removals,
            count(*) FILTER (WHERE reviewing AND 'history' = any(impact))
                AS history,
            count(*) FILTER (
                WHERE reviewing AND 'undated' = any(impact)
            ) AS undated,
            count(*) FILTER (WHERE reviewing AND 'clear' = any(impact))
                AS clearances,
            count(*) FILTER (WHERE reviewing AND 'rating' = any(impact))
                AS rating_changes,
            count(*) FILTER (WHERE reviewing AND 'status' = any(impact))
                AS status_changes,
            count(*) FILTER (WHERE reviewing AND 'completions' = any(impact))
                AS completion_changes,
            count(*) FILTER (WHERE reviewing AND 'remove' = any(impact))
                AS list_removals,
            count(*) FILTER (WHERE reviewing AND 'note' = any(impact))
                AS note_changes
        FROM (
            SELECT impact, status = 'review' AS reviewing
            FROM sync_writes
            WHERE run_id = r.id
        ) w
    ) counts
WHERE r.user_id = $1 AND r.id = $2
"#,
        )
        .bind(user_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(SyncError::Changed)?;
        let groups: Vec<WriteGroup> = sqlx::query_as(
            r#"
SELECT
    w.library_id AS destination, p.item_key AS parent, p.title,
    coalesce(cover.item_key, p.item_key) AS artwork_item_key,
    to_jsonb(coalesce(cover.artwork, p.artwork)) AS artwork,
    count(*) AS count,
    count(*) FILTER (WHERE w.status = 'review') AS pending,
    count(*) FILTER (
        WHERE
        w.status IN ('failed', 'uncertain', 'blocked')
        OR (
            w.status = 'review'
            AND w.impact && ARRAY[
                'entry_removal', 'remove', 'clear'
            ]
        )
    ) AS attention,
    count(*) FILTER (
        WHERE w.status = 'review' AND 'entry' = any(w.impact)
    ) AS entries
FROM sync_writes w
JOIN sync_runs r ON r.id = w.run_id
JOIN catalog_items c ON c.library_id = w.library_id AND c.item_key = w.item_key
JOIN catalog_items p
    ON p.library_id = c.library_id AND p.item_key = c.parent_key
LEFT JOIN catalog_items cover
    ON
        cover.library_id = p.library_id AND cover.item_key = p.parent_key
        AND cover.removed_at IS NULL AND (cover.artwork).portrait IS NOT NULL
        AND (p.artwork).portrait IS NULL
WHERE r.user_id = $1 AND r.id = $2 AND r.trigger != 'edit'
GROUP BY
    w.library_id, p.library_id, p.item_key, cover.library_id, cover.item_key
ORDER BY attention DESC, entries DESC, lower(p.title), w.library_id, p.item_key
"#,
        )
        .bind(user_id)
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        let page = self.run_writes(user_id, id, None, None).await?;
        let (coverage, mapping_revision, route) = details
            .content_evidence
            .map(|evidence| {
                (
                    evidence.coverage,
                    (!evidence.mapping_revision.is_empty()).then_some(evidence.mapping_revision),
                    evidence.route,
                )
            })
            .unwrap_or_default();
        Ok(RunDetail {
            impact: details.impact,
            coverage,
            mapping_revision,
            route,
            run: details.run,
            groups,
            writes: page.writes,
            next_write_cursor: page.next_cursor,
        })
    }

    pub async fn run_writes(
        &self,
        user_id: Uuid,
        run: Uuid,
        cursor: Option<Uuid>,
        group: Option<(Uuid, &str)>,
    ) -> Result<WritePage, SyncError> {
        let mut rows: Vec<WriteDetail> = sqlx::query_as(
            r#"
WITH candidates AS (
    SELECT
        w.id, w.title,
        CASE
            WHEN w.impact && ARRAY[
                'entry_removal', 'remove', 'clear'
            ] THEN 0
            WHEN 'entry' = any(w.impact) THEN 1
            ELSE 2
        END AS priority,
        CASE WHEN $4 IS NULL THEN '{}'::bigint[] ELSE c.sort_order END
            AS position
    FROM sync_writes w
    JOIN sync_runs r ON r.id = w.run_id
    LEFT JOIN catalog_items c
        ON c.library_id = w.library_id AND c.item_key = w.item_key
    LEFT JOIN catalog_items p
        ON
            p.library_id = c.library_id AND p.item_key = c.parent_key
            AND r.trigger != 'edit'
    WHERE
        r.user_id = $1 AND r.id = $2
        AND (
            ($4 IS NULL AND p.item_key IS NULL)
            OR (w.library_id = $4 AND p.item_key = $5)
        )
),

page AS (
    SELECT current_page.*
    FROM candidates current_page
    WHERE
        $3 IS NULL OR (priority, position, title, id) > (
            SELECT priority, position, title, id
            FROM candidates anchor
            WHERE anchor.id = $3
        )
    ORDER BY priority, position, title, id
    LIMIT $6
)

SELECT
    w.id, w.document, w.status, w.error, w.attempts, w.outcome, w.resolution,
    w.effect_receipts,
    coalesce(picture.library_id, w.library_id) AS artwork_library_id,
    coalesce(picture.item_key, w.item_key) AS artwork_item_key,
    coalesce(to_jsonb(picture.artwork), to_jsonb(c.artwork), '{}'::jsonb)
        AS artwork,
    coalesce(c.document -> 'addresses', '[]'::jsonb) AS addresses,
    coalesce(origin.document -> 'addresses', '[]'::jsonb)
    || coalesce(origin.document -> 'alternates', '[]'::jsonb)
        AS source_addresses
FROM page
JOIN sync_writes w ON w.id = page.id
LEFT JOIN catalog_items c
    ON
        c.library_id = w.library_id
        AND c.item_key = w.item_key
        AND c.removed_at IS NULL
LEFT JOIN catalog_items origin
    ON
        jsonb_array_length(w.document -> 'contributors') = 1
        AND origin.library_id
        = (w.document #>> '{contributors,0,source}')::uuid
        AND origin.item_key = w.document #>> '{contributors,0,itemKey}'
LEFT JOIN LATERAL (
    SELECT image.library_id, image.item_key, image.artwork
    FROM
        jsonb_to_recordset(w.document -> 'contributors') AS input (
            source uuid, "itemKey" text
        )
    JOIN
        libraries s
        ON s.id = input.source AND s.included AND s.removed_at IS NULL
    JOIN connections connection
        ON
            connection.id = s.connection_id
            AND connection.user_id = $1
            AND connection.status = 'ready'
    JOIN catalog_items item
        ON item.library_id = s.id AND item.item_key = input."itemKey"
    JOIN catalog_items image
        ON
            image.library_id = item.library_id
            AND image.item_key IN (item.item_key, item.parent_key)
    WHERE
        -- IS NULL also matches a composite with every shape missing.
        $4 IS NULL AND c.artwork IS NULL
        AND image.removed_at IS NULL AND NOT (image.artwork IS NULL)
    ORDER BY
        (image.artwork).portrait IS NOT NULL DESC,
        image.item_key = item.item_key DESC, image.library_id, image.item_key
    LIMIT 1
) picture ON TRUE
ORDER BY page.priority, page.position, page.title, page.id
"#,
        )
        .bind(user_id)
        .bind(run)
        .bind(cursor)
        .bind(group.map(|g| g.0))
        .bind(group.map(|g| g.1))
        .bind((WRITE_PAGE + 1) as i64)
        .fetch_all(&self.pool)
        .await?;
        let more = rows.len() > WRITE_PAGE;
        rows.truncate(WRITE_PAGE);
        let next_cursor = more.then(|| rows.last().expect("nonempty page").id);
        Ok(WritePage {
            writes: rows,
            next_cursor,
        })
    }
}

pub(super) async fn record_activity(
    tx: &mut PgConnection,
    run: Uuid,
    summary: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
INSERT INTO activity (user_id, kind, status, run_id, title, summary)
SELECT user_id, 'run' AS kind, status, id, name, $2 AS summary
FROM sync_runs
WHERE id = $1
"#,
    )
    .bind(run)
    .bind(summary)
    .execute(tx)
    .await?;
    Ok(())
}
