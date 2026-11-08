use sqlx::types::Json;
use uuid::Uuid;

use super::{CatalogStore, Error, advance, check_target};
use crate::{
    adapters::provider::library::Events,
    models::catalog::{CatalogEvent, Event, EventKind, EventPage, SourceTarget},
};

#[derive(Default, sqlx::FromRow)]
pub struct HistoryCheckpoint {
    revision: i64,
    pub replay_cursor: Option<String>,
    pub cursor: Option<String>,
}

impl CatalogStore {
    pub async fn record_events(
        &self,
        target: &SourceTarget,
        events: &[Event],
    ) -> Result<(), Error> {
        let mut tx = self.0.begin().await?;
        Self::apply_events(&mut tx, target, events, &[]).await?;
        tx.commit().await?;
        Ok(())
    }

    async fn apply_events(
        tx: &mut sqlx::PgConnection,
        target: &SourceTarget,
        events: &[Event],
        deleted: &[String],
    ) -> Result<(), Error> {
        let user_id = check_target(tx, target).await?;
        let mut changed = !deleted.is_empty()
            && sqlx::query(
                "UPDATE catalog_events SET deleted = true
WHERE source_id = $1 AND event_key = any($2) AND NOT deleted",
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
                .ok_or_else(|| Error::Invalid("invalid event time".into()))?;
            let event_key = event
                .id
                .as_deref()
                .filter(|key| !key.is_empty())
                .ok_or_else(|| Error::Invalid("event needs a stable occurrence ID".into()))?;
            let inserted: Option<Uuid> = sqlx::query_scalar(
                r#"
INSERT INTO catalog_events (
    source_id,
    event_key, item_key, occurred_at, document, kind
)
VALUES (
    $1, $2, $3, to_timestamp($4::double precision / 1000), $5, $6
) ON CONFLICT (
    source_id, event_key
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
    kind, status, source_id, item_key, title, summary,
    occurred_at, details
)
VALUES (
    $1,
    'event',
    'observed',
    $2,
    $3,
    COALESCE(
        (SELECT title FROM catalog_items WHERE source_id = $2 AND item_key = $3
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

    pub async fn history_checkpoint(
        &self,
        target: &SourceTarget,
    ) -> Result<HistoryCheckpoint, Error> {
        Ok(sqlx::query_as(
            r#"
SELECT revision, replay_cursor, cursor
FROM catalog_event_cursors
WHERE source_id = $1 AND connection_revision = $2 AND deployment_generation = $3
"#,
        )
        .bind(target.id)
        .bind(target.revision)
        .bind(target.deployment.generation)
        .fetch_optional(&self.0)
        .await?
        .unwrap_or_default())
    }

    pub async fn commit_history_page(
        &self,
        target: &SourceTarget,
        checkpoint: HistoryCheckpoint,
        page: Events,
    ) -> Result<HistoryCheckpoint, Error> {
        if page.cursor.is_some()
            && (page.cursor == checkpoint.cursor || page.replay_cursor.is_some())
        {
            return Err(Error::Invalid("invalid history cursor".into()));
        }
        let replay = if page.cursor.is_some() {
            checkpoint.replay_cursor
        } else {
            page.replay_cursor
        };
        let mut tx = self.0.begin().await?;
        Self::apply_events(&mut tx, target, &page.events, &page.deleted_ids).await?;
        let next = sqlx::query_as(
            r#"
INSERT INTO catalog_event_cursors (
    source_id,
    connection_revision,
    deployment_generation,
    replay_cursor,
    revision,
    cursor,
    completed_through
) VALUES ($1, $2, $3, $4, $5 + 1, $6, CASE WHEN $6::text IS NULL THEN (
    SELECT max(occurred_at)
    FROM catalog_events
    WHERE source_id = $1 AND NOT deleted
) END)
ON CONFLICT (source_id) DO UPDATE
    SET
        connection_revision = excluded.connection_revision,
        deployment_generation = excluded.deployment_generation,
        replay_cursor = excluded.replay_cursor,
        revision = excluded.revision,
        completed_through = CASE
            WHEN excluded.cursor IS NULL THEN excluded.completed_through
            WHEN
                catalog_event_cursors.connection_revision
                = excluded.connection_revision
                AND catalog_event_cursors.deployment_generation
                = excluded.deployment_generation
                THEN catalog_event_cursors.completed_through
        END,
        cursor = excluded.cursor
    WHERE catalog_event_cursors.revision = $5
    OR catalog_event_cursors.connection_revision <> $2
    OR catalog_event_cursors.deployment_generation <> $3
RETURNING revision, replay_cursor, cursor
"#,
        )
        .bind(target.id)
        .bind(target.revision)
        .bind(target.deployment.generation)
        .bind(replay)
        .bind(checkpoint.revision)
        .bind(page.cursor)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(Error::Changed)?;
        tx.commit().await?;
        Ok(next)
    }

    pub async fn events(
        &self,
        user_id: Uuid,
        source: Uuid,
        item: &str,
        before: Option<Uuid>,
    ) -> Result<EventPage, Error> {
        self.owns(user_id, source).await?;
        let mut rows: Vec<(Uuid, Json<Event>)> = sqlx::query_as(
            r#"
SELECT entry.id, entry.document
FROM catalog_events entry
WHERE
    entry.source_id = $1 AND NOT entry.deleted
    AND entry.item_key = $2
    AND (
        $3::UUID IS NULL
        OR (entry.occurred_at, entry.id) <
        (
            SELECT occurred_at, id
            FROM catalog_events
            WHERE
                source_id = $1
                AND item_key = $2
                AND id = $3
        )
    )
ORDER BY entry.occurred_at DESC, entry.id DESC
LIMIT 51
"#,
        )
        .bind(source)
        .bind(item)
        .bind(before)
        .fetch_all(&self.0)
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
        source: Uuid,
        event: &Event,
        tolerance: i64,
    ) -> Result<bool, Error> {
        let Some(time) = event.time.sort_timestamp() else {
            return Ok(false);
        };
        Ok(sqlx::query_scalar(
            r#"
SELECT EXISTS(
    SELECT 1
    FROM unattributed_events
    WHERE
        source_id = $1
        AND item_key = $2
        AND occurred_at BETWEEN TO_TIMESTAMP($3::double precision / 1000)
        AND TO_TIMESTAMP($4::double precision / 1000)
        AND kind = 'completed'
)
"#,
        )
        .bind(source)
        .bind(&event.item)
        .bind(time.saturating_sub(tolerance))
        .bind(time.saturating_add(tolerance))
        .fetch_one(&self.0)
        .await?)
    }
}
