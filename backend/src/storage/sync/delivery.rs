use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use sqlx::{FromRow, types::Json};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{Error, RunStatus, SyncStore, WriteStatus};
use crate::models::{
    catalog::Item,
    sync::{ContentEvidence, Operation, ProposedWrite, Rules, WriteOrigin},
};

#[derive(FromRow)]
pub struct Delivery {
    pub source_id: Uuid,
    pub user_id: Uuid,
    run_id: Uuid,
    lease: Uuid,
}

#[derive(FromRow)]
pub struct ClaimedWrite {
    pub id: Uuid,
    pub run_id: Uuid,
    pub user_id: Uuid,
    pub source_id: Uuid,
    #[sqlx(json)]
    pub document: ProposedWrite,
    #[sqlx(json)]
    pub rules: Rules,
    pub status: WriteStatus,
    pub attempts: i32,
    pub preflight_failures: i32,
    pub(super) lease: Uuid,
}

pub struct HistoryReservation<'a> {
    pub write: Uuid,
    pub item: &'a str,
    pub event: &'a str,
    pub time: i64,
    pub tolerance: i64,
}

#[derive(Default)]
pub struct Dispatch {
    pub attempts: BTreeMap<Uuid, i32>,
    pub previously_reserved: BTreeSet<Uuid>,
    pub stale_content: bool,
}

#[derive(FromRow)]
struct Candidate {
    source_id: Uuid,
    catalog: String,
    run_id: Uuid,
    user_id: Uuid,
}

impl SyncStore {
    pub async fn claim_delivery(&self) -> Result<Option<Delivery>, Error> {
        let mut tx = self.0.begin().await?;
        let candidate: Option<Candidate> = sqlx::query_as(
            r#"
SELECT s.id AS source_id, s.catalog, work.run_id, work.user_id
FROM sync_catalogs s
CROSS JOIN
    LATERAL (
        SELECT w.run_id, r.user_id, r.created_at
        FROM sync_writes w
        JOIN sync_runs r ON r.id = w.run_id
        WHERE
            w.source_id = s.id
            AND (
                w.status IN ('dispatching', 'reading_back')
                OR (
                    w.status = 'queued' AND r.status = 'applying'
                    AND w.next_attempt_at <= CURRENT_TIMESTAMP
                    AND NOT EXISTS (
                        SELECT 1 FROM recovery_catalogs g
                        WHERE
                            g.run_id <> r.id
                            AND (g.catalog = s.catalog OR EXISTS (
                                SELECT 1
                                FROM sync_policy_sources p
                                JOIN sync_catalogs c ON c.id = p.source_id
                                WHERE
                                    p.policy_id = r.policy_id
                                    AND c.catalog = g.catalog
                            ))
                    )
                )
            )
        ORDER BY w.status = 'queued', r.created_at, w.id
        LIMIT 1
    ) work
WHERE
    NOT EXISTS (
        SELECT 1 FROM sync_deliveries d
        WHERE
            (d.source_id = s.id OR d.catalog = s.catalog)
            AND d.expires_at > CURRENT_TIMESTAMP
    )
ORDER BY work.created_at, s.id
FOR NO KEY UPDATE OF s SKIP LOCKED
LIMIT 1
"#,
        )
        .fetch_optional(&mut *tx)
        .await?;
        let Some(Candidate {
            source_id,
            catalog,
            run_id,
            user_id,
        }) = candidate
        else {
            return Ok(None);
        };
        let lease = crate::random_uuid()?;
        sqlx::query(
            r#"
DELETE FROM sync_deliveries
WHERE (source_id = $1 OR catalog = $2) AND expires_at <= current_timestamp
"#,
        )
        .bind(source_id)
        .bind(&catalog)
        .execute(&mut *tx)
        .await?;
        let acquired = sqlx::query(
            r#"
INSERT INTO sync_deliveries (source_id, lease, catalog, expires_at)
VALUES ($1, $2, $3, CURRENT_TIMESTAMP + INTERVAL '5 minutes')
ON CONFLICT DO NOTHING
"#,
        )
        .bind(source_id)
        .bind(lease)
        .bind(catalog)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok((acquired.rows_affected() == 1).then_some(Delivery {
            source_id,
            user_id,
            run_id,
            lease,
        }))
    }

    pub async fn claim_writes(
        &self,
        delivery: &Delivery,
        limit: usize,
    ) -> Result<Vec<ClaimedWrite>, Error> {
        Ok(sqlx::query_as(
            r#"
WITH per_item AS (
    SELECT DISTINCT ON (w.item_key) w.id, w.status
    FROM sync_writes w
    JOIN sync_runs r ON r.id = w.run_id
    JOIN sync_deliveries d ON d.source_id = w.source_id
    WHERE
        w.source_id = $1 AND w.run_id = $2 AND d.lease = $3
        AND d.expires_at > CURRENT_TIMESTAMP
        AND (
            w.status IN ('dispatching', 'reading_back')
            OR (
                w.status = 'queued' AND r.status = 'applying'
                AND w.next_attempt_at <= CURRENT_TIMESTAMP
            )
        )
    ORDER BY w.item_key, w.status = 'queued', w.id
),

next AS (
    SELECT id
    FROM per_item
    ORDER BY status = 'queued', id
    LIMIT $4
)

UPDATE sync_writes w
SET
    delivery_lease = $3,
    status
    = CASE WHEN w.status = 'dispatching' THEN 'reading_back' ELSE w.status END
FROM next, sync_runs r
WHERE
    w.id = next.id AND r.id = w.run_id
    AND w.status IN ('queued', 'dispatching', 'reading_back')
RETURNING
    w.id, w.run_id, r.user_id, w.source_id, w.document, r.rules,
    w.status, w.attempts, w.preflight_failures, w.delivery_lease AS lease
"#,
        )
        .bind(delivery.source_id)
        .bind(delivery.run_id)
        .bind(delivery.lease)
        .bind(i64::try_from(limit).expect("a delivery batch is bounded"))
        .fetch_all(&self.0)
        .await?)
    }

    pub async fn mark_dispatched(
        &self,
        delivery: &Delivery,
        ids: &[Uuid],
        events: &[HistoryReservation<'_>],
    ) -> Result<Dispatch, Error> {
        if ids.is_empty() {
            return Ok(Dispatch::default());
        }
        let mut tx = self.0.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock_shared(34123)")
            .execute(&mut *tx)
            .await?;
        let current: Option<RunStatus> = sqlx::query_scalar(
            r#"
SELECT status
FROM sync_runs
WHERE id = $1
FOR UPDATE
"#,
        )
        .bind(delivery.run_id)
        .fetch_optional(&mut *tx)
        .await?;
        if current != Some(RunStatus::Applying) {
            return Ok(Dispatch::default());
        }
        if sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(
                SELECT 1 FROM recovery_catalogs g
                JOIN sync_catalogs s ON s.catalog = g.catalog
                WHERE
                    g.run_id <> $1
                    AND (
                        s.id = $2
                        OR EXISTS (
                            SELECT 1
                            FROM sync_policy_sources p
                            JOIN sync_runs r ON r.policy_id = p.policy_id
                            WHERE r.id = $1 AND p.source_id = s.id
                        )
                    )
            )",
        )
        .bind(delivery.run_id)
        .bind(delivery.source_id)
        .fetch_one(&mut *tx)
        .await?
        {
            return Ok(Dispatch::default());
        }
        let Some(validated) = super::evidence::dispatchable(&mut tx, delivery.run_id, ids).await?
        else {
            let valid = sqlx::query_scalar::<_, Uuid>(
                r#"
SELECT source_id
FROM sync_deliveries
WHERE source_id = $1 AND lease = $2 AND expires_at > current_timestamp
FOR SHARE
"#,
            )
            .bind(delivery.source_id)
            .bind(delivery.lease)
            .fetch_optional(&mut *tx)
            .await?;
            if valid.is_some() {
                super::supersede(&mut tx, delivery.run_id).await?;
                tx.commit().await?;
            }
            return Ok(Dispatch::default());
        };
        let permitted = super::evidence::permitted_writes(
            &mut tx,
            delivery.run_id,
            Some(&validated),
            WriteStatus::Queued,
        )
        .await?
        .into_iter()
        .map(|write| write.id)
        .collect::<Vec<_>>();
        let stale_content = permitted.len() != ids.len();
        if stale_content {
            super::evidence::request_review(&mut tx, delivery.run_id).await?;
        }
        let marked: Vec<(Uuid, i32)> = sqlx::query_as(
            r#"
UPDATE sync_writes w
SET
    status = 'dispatching',
    attempts = w.attempts + 1,
    before_revision = (
        SELECT valid_from FROM catalog_items i
        WHERE i.source_id = w.source_id AND i.item_key = w.item_key
    ),
    dispatch_catalog = d.catalog
FROM sync_deliveries d
JOIN sync_catalogs s ON d.source_id = s.id AND d.catalog = s.catalog
WHERE
    w.id = ANY($1) AND w.status = 'queued' AND w.delivery_lease = $2
    AND d.source_id = w.source_id AND d.lease = $2
    AND d.expires_at > CURRENT_TIMESTAMP
RETURNING w.id, w.attempts
"#,
        )
        .bind(&permitted)
        .bind(delivery.lease)
        .fetch_all(&mut *tx)
        .await?;
        let mut dispatch = Dispatch {
            attempts: marked.into_iter().collect(),
            previously_reserved: BTreeSet::new(),
            stale_content,
        };
        for event in events {
            if !dispatch.attempts.contains_key(&event.write) {
                continue;
            }
            let inserted = sqlx::query(
                r#"
INSERT INTO sync_event_dispatches (
    source_id, item_key, event_key, occurred_at, write_id, catalog
)
SELECT
    $1 AS destination, $2 AS item_key, $3 AS event_key,
    to_timestamp($4::double precision / 1000) AS occurred_at,
    $5 AS write_id,
    d.catalog
FROM sync_deliveries d
WHERE
    d.source_id = $1 AND d.lease = $8
    AND NOT EXISTS (
        SELECT 1
        FROM unattributed_events
        WHERE
            source_id = $1 AND item_key = $2
            AND occurred_at BETWEEN to_timestamp($6::double precision / 1000)
            AND to_timestamp($7::double precision / 1000)
            AND kind = 'completed'
    )
ON CONFLICT DO NOTHING
"#,
            )
            .bind(delivery.source_id)
            .bind(event.item)
            .bind(event.event)
            .bind(event.time)
            .bind(event.write)
            .bind(event.time.saturating_sub(event.tolerance))
            .bind(event.time.saturating_add(event.tolerance))
            .bind(delivery.lease)
            .execute(&mut *tx)
            .await?;
            if inserted.rows_affected() == 0 {
                sqlx::query(
                    r#"
UPDATE sync_writes SET status = 'reading_back', attempts = attempts - 1
WHERE id = $1
"#,
                )
                .bind(event.write)
                .execute(&mut *tx)
                .await?;
                dispatch.attempts.remove(&event.write);
                dispatch.previously_reserved.insert(event.write);
            }
        }
        if !dispatch.attempts.is_empty() {
            sqlx::query(
                "SELECT checkpoint_catalog(s.id, d.artifact_id, NULL, $2)
FROM sources s JOIN connections c ON c.id = s.connection_id
JOIN provider_deployments d ON d.provider_id = c.provider_id
WHERE s.id = $1",
            )
            .bind(delivery.source_id)
            .bind(delivery.run_id)
            .fetch_one(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(dispatch)
    }

    pub async fn release_delivery(&self, delivery: &Delivery) -> Result<(), Error> {
        sqlx::query("DELETE FROM sync_deliveries WHERE source_id = $1 AND lease = $2")
            .bind(delivery.source_id)
            .bind(delivery.lease)
            .execute(&self.0)
            .await?;
        Ok(())
    }

    pub async fn save_receipt(&self, write: &ClaimedWrite, native: &str) -> Result<(), Error> {
        let saved = sqlx::query(
            r#"
UPDATE sync_event_dispatches AS receipt SET native_event_id = $2
FROM sync_writes AS w JOIN sync_deliveries AS d ON d.source_id = w.source_id
WHERE
    receipt.write_id = w.id AND w.id = $1 AND w.attempts = $3
    AND w.delivery_lease = $4
    AND d.lease = $4
    AND d.expires_at > current_timestamp
    AND w.status = 'dispatching' AND receipt.native_event_id IS NULL
"#,
        )
        .bind(write.id)
        .bind(native)
        .bind(write.attempts)
        .bind(write.lease)
        .execute(&self.0)
        .await?;
        if saved.rows_affected() != 1 {
            return Err(Error::Changed);
        }
        Ok(())
    }

    pub async fn receipt(&self, write: &ClaimedWrite) -> Result<Option<String>, Error> {
        Ok(sqlx::query_scalar(
            "SELECT native_event_id FROM sync_event_dispatches
WHERE write_id = $1 AND native_event_id IS NOT NULL",
        )
        .bind(write.id)
        .fetch_optional(&self.0)
        .await?)
    }

    pub async fn same_destination(&self, write: &ClaimedWrite) -> Result<bool, Error> {
        let mut tx = self.0.begin().await?;
        let evidence: Option<Json<ContentEvidence>> =
            sqlx::query_scalar("SELECT content_evidence FROM sync_runs WHERE id = $1")
                .bind(write.run_id)
                .fetch_one(&mut *tx)
                .await?;
        let live = crate::storage::catalog::revisions(
            &mut tx,
            write.user_id,
            &[write.source_id],
            &[],
            false,
        )
        .await?;
        let cached: Option<Json<Item>> = sqlx::query_scalar(
            r#"
SELECT document FROM catalog_items
WHERE source_id = $1 AND item_key = $2 AND removed_at IS NULL
"#,
        )
        .bind(write.source_id)
        .bind(&write.document.item_key)
        .fetch_optional(&mut *tx)
        .await?;
        if cached.is_none_or(|item| item.interpretation() != write.document.interpretation) {
            return Ok(false);
        }
        Ok(live.first().is_some_and(|current| {
            evidence.is_some_and(|old| {
                old.basis
                    .iter()
                    .any(|library| library.same_catalog(current))
            })
        }))
    }

    pub async fn has_unconfirmed_write(&self, write: &ClaimedWrite) -> Result<bool, Error> {
        let previous: Vec<Json<ProposedWrite>> = sqlx::query_scalar(
            r#"
SELECT previous.document
FROM sync_writes previous
JOIN sync_catalogs s ON previous.dispatch_catalog = s.catalog
WHERE
    s.id = $1 AND previous.id <> $2
    AND previous.status IN ('uncertain', 'dispatching', 'reading_back')
    AND previous.attempts > 0
    AND (previous.acknowledged_at IS NULL OR NOT $4)
    AND previous.item_key = $3
"#,
        )
        .bind(write.source_id)
        .bind(write.id)
        .bind(&write.document.item_key)
        .bind(write.document.origin == WriteOrigin::Edit)
        .fetch_all(&self.0)
        .await?;
        Ok(previous.iter().any(|old| {
            write.document.operation == Operation::Remove
                || old.operation == Operation::Remove
                || write.document.origin == WriteOrigin::Recovery
                || old.fields.iter().any(|field| {
                    write.document.fields.iter().any(|requested| {
                        requested.field == field.field && requested.value == field.value
                    })
                })
        }))
    }

    pub async fn defer_write(
        &self,
        write: &ClaimedWrite,
        message: &str,
        delay: Duration,
        rate_limited: bool,
    ) -> Result<(), Error> {
        let delay = time::Duration::try_from(delay).unwrap_or(time::Duration::minutes(10));
        let next = OffsetDateTime::now_utc() + delay.min(time::Duration::days(365));
        let mut tx = self.0.begin().await?;
        let updated = sqlx::query(
            r#"
UPDATE sync_writes w
SET
    status
    = CASE WHEN r.status = 'cancelled' THEN 'cancelled' ELSE 'queued' END,
    error = $2, next_attempt_at = $3, delivery_lease = NULL, rate_limited = $7,
    preflight_failures
    = preflight_failures + CASE WHEN w.status = 'queued' THEN 1 ELSE 0 END
FROM sync_deliveries d, sync_runs r
WHERE
    w.run_id = r.id
    AND w.id = $1
    AND w.status = $6
    AND w.attempts = $4
    AND w.delivery_lease = $5 AND d.source_id = w.source_id AND d.lease = $5
    AND d.expires_at > CURRENT_TIMESTAMP
"#,
        )
        .bind(write.id)
        .bind(message)
        .bind(next)
        .bind(write.attempts)
        .bind(write.lease)
        .bind(write.status)
        .bind(rate_limited)
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 1
            && write.status == WriteStatus::Dispatching
            && !write.document.events.is_empty()
        {
            super::release_event(&mut tx, write.id).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}
