use sqlx::PgConnection;
use uuid::Uuid;

pub(super) async fn capture(
    tx: &mut PgConnection,
    policy: Uuid,
    run: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
WITH requested AS (
    UPDATE sync_policy_sources
    SET
        requested = greatest(requested, verified + 1),
        retry_at = background_retry_at(retries, 0, 5),
        retries = retries + 1
    WHERE policy_id = $1 AND role = 'destination'
    RETURNING source_id, requested
)

INSERT INTO sync_run_destinations (run_id, source_id, generation)
SELECT $2 AS run_id, source_id, requested FROM requested
"#,
    )
    .bind(policy)
    .bind(run)
    .execute(tx)
    .await?;
    Ok(())
}

pub(super) async fn verify(tx: &mut PgConnection, run: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
UPDATE sync_policy_sources d
SET verified = greatest(d.verified, target.generation), retries = 0
FROM sync_run_destinations target
JOIN sync_runs r ON r.id = target.run_id
JOIN sync_policies p ON p.id = r.policy_id AND p.revision = r.policy_revision
WHERE
    r.id = $1 AND d.policy_id = r.policy_id AND d.source_id = target.source_id
    AND r.content_evidence IS NOT NULL AND r.status <> 'cancelled'
    AND NOT EXISTS (
        SELECT 1 FROM sync_policy_sources s
        WHERE
            s.policy_id = d.policy_id AND s.role = 'source'
            AND NOT EXISTS (
                SELECT 1 FROM catalog_scans c
                WHERE c.source_id = s.source_id AND c.status = 'complete'
            )
    )
    AND NOT EXISTS (
        SELECT 1 FROM sync_writes w
        WHERE
            w.run_id = $1 AND w.source_id = d.source_id
            AND w.status <> 'applied'
    )
    AND NOT EXISTS (
        SELECT 1 FROM sync_finding_groups f
        WHERE
            f.run_id = $1
            AND f.kind NOT IN ('precedence_fallback', 'progress_gap')
            AND (
                f.source_id IS NULL OR f.source_id = d.source_id
                OR f.source_id IN (
                    SELECT s.source_id FROM sync_policy_sources s
                    WHERE s.policy_id = d.policy_id AND s.role = 'source'
                )
            )
    )
"#,
    )
    .bind(run)
    .execute(tx)
    .await?;
    Ok(())
}
