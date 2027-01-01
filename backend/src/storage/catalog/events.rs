use sqlx::types::Json;
use uuid::Uuid;

use super::{CatalogError, CatalogStore, advance, check_target};
use crate::{
    adapters::provider::library::Events,
    models::catalog::{CatalogEvent, Event, EventKind, EventPage, LibraryTarget},
};

#[derive(Default, sqlx::FromRow)]
pub struct HistoryCursor {
    revision: i64,
    pub replay_cursor: Option<String>,
    pub cursor: Option<String>,
}

impl CatalogStore {
    pub async fn record_events(
        &self,
        target: &LibraryTarget,
        events: &[Event],
    ) -> Result<(), CatalogError> {
        let mut tx = self.pool.begin().await?;
        Self::apply_events(&mut tx, target, events, &[]).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn apply_events(
        tx: &mut sqlx::PgConnection,
        target: &LibraryTarget,
        events: &[Event],
        deleted: &[String],
    ) -> Result<(), CatalogError> {
        let user_id = check_target(tx, target).await?;
        let mut changed = !deleted.is_empty()
            && sqlx::query(
                r#"
UPDATE catalog_events SET deleted = true
WHERE library_id = $1 AND event_key = any($2) AND NOT deleted
"#,
            )
            .bind(target.id)
            .bind(deleted)
            .execute(&mut *tx)
            .await?
            .rows_affected()
                > 0;
        for event in events {
            let time = event
                .time
                .sort_timestamp()
                .ok_or_else(|| CatalogError::Invalid("invalid event time".into()))?;
            let event_key = event
                .id
                .as_deref()
                .filter(|key| !key.is_empty())
                .ok_or_else(|| {
                    CatalogError::Invalid("event needs a stable occurrence ID".into())
                })?;
            let inserted: Option<Uuid> = sqlx::query_scalar(
                r#"
INSERT INTO catalog_events (
    library_id,
    event_key, item_key, occurred_at, document, kind
)
VALUES (
    $1, $2, $3, to_timestamp($4::double precision / 1000), $5, $6
) ON CONFLICT (
    library_id, event_key
) DO UPDATE
    SET
        item_key = excluded.item_key, occurred_at = excluded.occurred_at,
        document = excluded.document, kind = excluded.kind, deleted = false
    WHERE catalog_events.deleted OR catalog_events.document <> excluded.document
RETURNING id
"#,
            )
            .bind(target.id)
            .bind(event_key)
            .bind(&event.item)
            .bind(time)
            .bind(Json(event))
            .bind(match event.kind {
                EventKind::Started => "started",
                EventKind::Progressed => "progressed",
                EventKind::Completed => "completed",
            })
            .fetch_optional(&mut *tx)
            .await?;
            if inserted.is_some() {
                changed = true;
                let summary = match event.kind {
                    EventKind::Started => "Started",
                    EventKind::Progressed => "Progress recorded",
                    EventKind::Completed => "Completed",
                };
                sqlx::query(
                    r#"
INSERT INTO activity (
    user_id,
    kind, status, library_id, item_key, title, summary,
    occurred_at, details
)
VALUES (
    $1,
    'event',
    'observed',
    $2,
    $3,
    COALESCE(
        (SELECT title FROM catalog_items WHERE library_id = $2 AND item_key = $3
        ),
        $4
    ),
    $5,
    TO_TIMESTAMP($6::double precision / 1000),
    $7
)
"#,
                )
                .bind(user_id)
                .bind(target.id)
                .bind(&event.item)
                .bind(
                    event
                        .references
                        .first()
                        .map(String::as_str)
                        .unwrap_or("Provider event"),
                )
                .bind(summary)
                .bind(time)
                .bind(Json(event))
                .execute(&mut *tx)
                .await?;
            }
        }
        if changed {
            advance(tx, target.id, false).await?;
        }
        Ok(())
    }

    pub async fn history_cursor(
        &self,
        target: &LibraryTarget,
    ) -> Result<HistoryCursor, CatalogError> {
        Ok(sqlx::query_as(
            r#"
SELECT revision, replay_cursor, cursor
FROM catalog_event_cursors
WHERE library_id = $1 AND connection_revision = $2 AND artifact_id = $3
"#,
        )
        .bind(target.id)
        .bind(target.revision)
        .bind(target.artifact)
        .fetch_optional(&self.pool)
        .await?
        .unwrap_or_default())
    }

    pub async fn save_history_page(
        &self,
        target: &LibraryTarget,
        checkpoint: HistoryCursor,
        page: Events,
    ) -> Result<HistoryCursor, CatalogError> {
        if page.cursor.is_some()
            && (page.cursor == checkpoint.cursor || page.replay_cursor.is_some())
        {
            return Err(CatalogError::Invalid("invalid history cursor".into()));
        }
        let replay = if page.cursor.is_some() {
            checkpoint.replay_cursor
        } else {
            page.replay_cursor
        };
        let mut tx = self.pool.begin().await?;
        Self::apply_events(&mut tx, target, &page.events, &page.deleted_ids).await?;
        let next = sqlx::query_as(
            r#"
INSERT INTO catalog_event_cursors (
    library_id,
    connection_revision,
    artifact_id,
    replay_cursor,
    revision,
    cursor,
    completed_through
) VALUES ($1, $2, $3, $4, $5 + 1, $6, CASE WHEN $6::text IS NULL THEN (
    SELECT max(occurred_at)
    FROM catalog_events
    WHERE library_id = $1 AND NOT deleted
) END)
ON CONFLICT (library_id) DO UPDATE
    SET
        connection_revision = excluded.connection_revision,
        artifact_id = excluded.artifact_id,
        replay_cursor = excluded.replay_cursor,
        revision = excluded.revision,
        completed_through = CASE
            WHEN excluded.cursor IS NULL THEN excluded.completed_through
            WHEN
                catalog_event_cursors.connection_revision
                = excluded.connection_revision
                AND catalog_event_cursors.artifact_id = excluded.artifact_id
                THEN catalog_event_cursors.completed_through
        END,
        cursor = excluded.cursor
    WHERE catalog_event_cursors.revision = $5
    OR catalog_event_cursors.connection_revision <> $2
    OR catalog_event_cursors.artifact_id <> $3
RETURNING revision, replay_cursor, cursor
"#,
        )
        .bind(target.id)
        .bind(target.revision)
        .bind(target.artifact)
        .bind(replay)
        .bind(checkpoint.revision)
        .bind(page.cursor)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(CatalogError::Changed)?;
        tx.commit().await?;
        Ok(next)
    }

    pub async fn events(
        &self,
        user_id: Uuid,
        library_id: Uuid,
        item: &str,
        before: Option<Uuid>,
    ) -> Result<EventPage, CatalogError> {
        self.require_ownership(user_id, library_id).await?;
        let mut rows: Vec<(Uuid, Json<Event>)> = sqlx::query_as(
            r#"
SELECT entry.id, entry.document
FROM catalog_events entry
WHERE
    entry.library_id = $1 AND NOT entry.deleted
    AND entry.item_key = $2
    AND (
        $3::UUID IS NULL
        OR (entry.occurred_at, entry.id) <
        (
            SELECT occurred_at, id
            FROM catalog_events
            WHERE
                library_id = $1
                AND item_key = $2
                AND id = $3
        )
    )
ORDER BY entry.occurred_at DESC, entry.id DESC
LIMIT 51
"#,
        )
        .bind(library_id)
        .bind(item)
        .bind(before)
        .fetch_all(&self.pool)
        .await?;
        let more = rows.len() == 51;
        rows.truncate(50);
        let next_cursor = more.then(|| rows.last().expect("page has entries").0);
        Ok(EventPage {
            events: rows
                .into_iter()
                .map(|(id, Json(event))| CatalogEvent { id, event })
                .collect(),
            next_cursor,
        })
    }
}

impl CatalogStore {
    pub async fn nearby_event(
        &self,
        library_id: Uuid,
        event: &Event,
        tolerance: i64,
    ) -> Result<bool, CatalogError> {
        let Some(time) = event.time.sort_timestamp() else {
            return Ok(false);
        };
        Ok(sqlx::query_scalar(
            r#"
SELECT EXISTS(
    SELECT 1
    FROM unattributed_events
    WHERE
        library_id = $1
        AND item_key = $2
        AND occurred_at BETWEEN TO_TIMESTAMP($3::double precision / 1000)
        AND TO_TIMESTAMP($4::double precision / 1000)
        AND kind = 'completed'
)
"#,
        )
        .bind(library_id)
        .bind(&event.item)
        .bind(time.saturating_sub(tolerance))
        .bind(time.saturating_add(tolerance))
        .fetch_one(&self.pool)
        .await?)
    }
}
