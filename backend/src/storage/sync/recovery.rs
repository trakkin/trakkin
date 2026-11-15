use sqlx::{PgConnection, types::Json};
use uuid::Uuid;

use super::{Error, RunDetail, SyncStore};
use crate::{
    models::sync::{RecoveryRequest, RecoveryTarget, Rules},
    storage::catalog::CatalogStore,
};

impl SyncStore {
    pub async fn queue_recovery(
        &self,
        user: Uuid,
        request: RecoveryRequest,
    ) -> Result<RunDetail, Error> {
        let catalog = CatalogStore::new(self.0.clone());
        let name = match &request.target {
            RecoveryTarget::Item {
                source,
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
                    return Err(Error::Invalid(
                        "Choose a saved item version and fields".into(),
                    ));
                }
                catalog.owns(user, *source).await?;
                "Restore item"
            }
            RecoveryTarget::Library { source, checkpoint } => {
                catalog
                    .checkpoint_revision(user, *source, *checkpoint)
                    .await?;
                "Restore library"
            }
        };
        let id = crate::random_uuid()?;
        sqlx::query(
            "INSERT INTO sync_runs (
            id, user_id, name, status, trigger, plan_mode, recovery, rules
        )
        VALUES ($1, $2, $3, 'queued', 'recovery', 'review', $4, $5)",
        )
        .bind(id)
        .bind(user)
        .bind(name)
        .bind(Json(request))
        .bind(Json(Rules {
            create_entries: true,
            ..Rules::default()
        }))
        .execute(&self.0)
        .await?;
        self.run(user, id).await
    }
}

pub(super) async fn guard_approval(
    tx: &mut PgConnection,
    run: Uuid,
    writes: Option<&[Uuid]>,
) -> Result<(), Error> {
    let catalogs: Vec<String> = sqlx::query_scalar(
        r#"
SELECT DISTINCT s.catalog FROM sync_writes w
JOIN sync_catalogs s ON s.id = w.source_id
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
            SELECT 1 FROM sync_policy_sources p
            JOIN sync_catalogs s ON s.id = p.source_id
            WHERE p.policy_id = r.policy_id AND s.catalog = ANY($1)
        ))
    UNION ALL
    SELECT 1
    FROM sync_deliveries d
    WHERE expires_at > CURRENT_TIMESTAMP AND (d.catalog = ANY($1) OR EXISTS (
        SELECT 1 FROM sync_writes w JOIN sync_runs r ON r.id = w.run_id
        JOIN sync_policy_sources p ON p.policy_id = r.policy_id
        JOIN sync_catalogs s ON s.id = p.source_id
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
        return Err(Error::Invalid(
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
            FROM sync_policy_sources l
            JOIN sync_catalogs s ON s.id = l.source_id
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
