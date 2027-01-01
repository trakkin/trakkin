use sqlx::{FromRow, PgConnection, types::Json};
use uuid::Uuid;

use super::{RunDetail, SyncError, SyncStore};
use crate::{
    models::sync::{ProposedWrite, RecoveryRequest, RecoveryTarget, Rules},
    storage::catalog::CatalogStore,
};

#[derive(FromRow)]
pub(crate) struct UndoWrite {
    pub id: Uuid,
    pub before_revision: Option<i64>,
    pub after_revision: Option<i64>,
    pub outcome: Option<String>,
    #[sqlx(json)]
    pub document: ProposedWrite,
}

impl SyncStore {
    pub async fn queue_recovery(
        &self,
        user: Uuid,
        request: RecoveryRequest,
    ) -> Result<RunDetail, SyncError> {
        let catalog = CatalogStore::new(self.pool.clone());
        let name = match &request.target {
            RecoveryTarget::Run { id } => {
                let available: bool = sqlx::query_scalar(
                    r#"
SELECT EXISTS(
    SELECT
        1 FROM sync_runs WHERE id = $1 AND user_id = $2
    AND status IN ('completed', 'failed', 'cancelled')
)
"#,
                )
                .bind(id)
                .bind(user)
                .fetch_one(&self.pool)
                .await?;
                if !available {
                    return Err(SyncError::Invalid(
                        "Choose a settled run in your workspace".into(),
                    ));
                }
                "Undo changes"
            }
            RecoveryTarget::Item {
                library_id,
                key,
                revision,
                fields,
            } => {
                if *revision < 1
                    || key.is_empty()
                    || fields
                        .as_ref()
                        .is_some_and(|v| v.is_empty() || v.len() > 50)
                {
                    return Err(SyncError::Invalid(
                        "Choose a saved item version and fields".into(),
                    ));
                }
                catalog.require_ownership(user, *library_id).await?;
                "Restore item"
            }
            RecoveryTarget::Library {
                library_id,
                checkpoint,
            } => {
                catalog
                    .checkpoint_revision(user, *library_id, *checkpoint)
                    .await?;
                "Restore library"
            }
        };
        let id = crate::random_uuid()?;
        sqlx::query(
            r#"
INSERT INTO sync_runs (
    id, user_id, name, status, trigger, plan_mode, recovery, rules
)
VALUES ($1, $2, $3, 'queued', 'recovery', 'review', $4, $5)
"#,
        )
        .bind(id)
        .bind(user)
        .bind(name)
        .bind(Json(request))
        .bind(Json(Rules {
            create_entries: true,
            ..Rules::default()
        }))
        .execute(&self.pool)
        .await?;
        self.run(user, id).await
    }

    pub(crate) async fn undo_writes(
        &self,
        user: Uuid,
        run: Uuid,
        after: Uuid,
    ) -> Result<Vec<UndoWrite>, SyncError> {
        Ok(sqlx::query_as(
            r#"
SELECT w.id, w.document, w.before_revision, w.after_revision, w.outcome
FROM sync_writes w JOIN sync_runs r ON r.id = w.run_id
JOIN libraries s ON s.id = w.library_id
JOIN connections c ON c.id = s.connection_id
WHERE
    r.id = $1 AND r.user_id = $2 AND c.user_id = $2
    AND r.status IN ('completed', 'failed', 'cancelled') AND w.id > $3
    AND (w.status IN ('applied', 'uncertain') OR w.attempts > 0)
ORDER BY w.id LIMIT 256
"#,
        )
        .bind(run)
        .bind(user)
        .bind(after)
        .fetch_all(&self.pool)
        .await?)
    }
}

pub(super) async fn guard_approval(
    tx: &mut PgConnection,
    run: Uuid,
    writes: Option<&[Uuid]>,
) -> Result<(), SyncError> {
    let catalogs: Vec<String> = sqlx::query_scalar(
        r#"
SELECT DISTINCT s.catalog FROM sync_writes w
JOIN sync_catalogs s ON s.id = w.library_id
WHERE
    w.run_id = $1 AND w.status = 'review'
    AND ($2::uuid[] IS NULL OR w.id = ANY($2))
"#,
    )
    .bind(run)
    .bind(writes)
    .fetch_all(&mut *tx)
    .await?;
    let busy: bool = sqlx::query_scalar(
        r#"
SELECT EXISTS(
    SELECT 1 FROM recovery_catalogs WHERE catalog = ANY($1) AND run_id <> $2
    UNION ALL
    SELECT 1 FROM sync_writes w
    JOIN sync_runs r ON r.id = w.run_id
    WHERE
        w.run_id <> $2 AND w.status IN ('dispatching', 'reading_back')
        AND (w.dispatch_catalog = ANY($1) OR EXISTS (
            SELECT 1 FROM sync_policy_libraries p
            JOIN sync_catalogs s ON s.id = p.library_id
            WHERE p.policy_id = r.policy_id AND s.catalog = ANY($1)
        ))
    UNION ALL
    SELECT 1
    FROM sync_deliveries d
    WHERE expires_at > CURRENT_TIMESTAMP AND (d.catalog = ANY($1) OR EXISTS (
        SELECT 1 FROM sync_writes w JOIN sync_runs r ON r.id = w.run_id
        JOIN sync_policy_libraries p ON p.policy_id = r.policy_id
        JOIN sync_catalogs s ON s.id = p.library_id
        WHERE w.delivery_lease = d.lease AND s.catalog = ANY($1)
    ))
)
"#,
    )
    .bind(&catalogs)
    .bind(run)
    .fetch_one(&mut *tx)
    .await?;
    if busy {
        return Err(SyncError::Invalid(
            "A related library is busy. Wait for delivery to finish and review again.".into(),
        ));
    }
    sqlx::query(
        r#"
WITH affected AS (
    UPDATE sync_policies p SET
        pending_review = TRUE,
        pending_trigger = 'source_change',
        pending_at = current_timestamp
    WHERE
        enabled AND p.user_id = (SELECT user_id FROM sync_runs WHERE id = $2)
        AND EXISTS (
            SELECT 1
            FROM sync_policy_libraries l
            JOIN sync_catalogs s ON s.id = l.library_id
            WHERE p.id = l.policy_id AND s.catalog = any($1)
        )
    RETURNING p.id
),

superseded AS (
    UPDATE sync_runs r SET
        status = 'cancelled', planning_lease = NULL, planning_until = NULL
    WHERE
        r.policy_id IN (SELECT id FROM affected)
        AND r.status IN (
            'queued', 'planning', 'applying', 'awaiting_review', 'previewed'
        )
    RETURNING r.id
)

UPDATE sync_writes SET
    status = 'cancelled', delivery_lease = NULL,
    error = 'A recovery superseded this plan. Review a fresh comparison.'
WHERE run_id IN (SELECT id FROM superseded) AND status IN ('review', 'queued')
"#,
    )
    .bind(&catalogs)
    .bind(run)
    .execute(tx)
    .await?;
    Ok(())
}
