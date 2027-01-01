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
    UPDATE sync_policy_libraries
    SET
        requested = greatest(requested, verified + 1),
        retry_at = background_retry_at(retries, 0, 5),
        retries = retries + 1
    WHERE policy_id = $1 AND role = 'destination'
    RETURNING library_id, requested
)

INSERT INTO sync_run_destinations (run_id, library_id, generation)
SELECT $2 AS run_id, library_id, requested FROM requested
"#,
    )
    .bind(policy)
    .bind(run)
    .execute(tx)
    .await?;
    Ok(())
}

/// Scans sources first when someone asks for a run, so that they don't review old data.
pub(super) async fn refresh_sources(
    tx: &mut PgConnection,
    policy: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
INSERT INTO catalog_scans (id, library_id, status)
SELECT gen_random_uuid() AS id, s.id AS library_id, 'queued' AS status
FROM sync_policy_libraries m
JOIN libraries s ON s.id = m.library_id
JOIN connections c ON c.id = s.connection_id
JOIN LATERAL (
    SELECT finished_at
    FROM catalog_scans
    WHERE library_id = s.id
    ORDER BY revision DESC LIMIT 1
) last_scan ON TRUE
WHERE
    m.policy_id = $1 AND m.role = 'source'
    AND s.included AND s.availability = 'available' AND c.status = 'ready'
    AND last_scan.finished_at < current_timestamp - INTERVAL '5 minutes'
ON CONFLICT DO NOTHING
"#,
    )
    .bind(policy)
    .execute(tx)
    .await?;
    Ok(())
}

/// Closes the work a run was asked to do, or decides when to look again.
/// Library and mapping changes start a run on their own, so only temporary problems need quick retries.
pub(super) async fn verify(tx: &mut PgConnection, run: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query(
        r#"
WITH unresolved AS (
    SELECT target.library_id, array_agg(f.kind) AS kinds
    FROM sync_run_destinations target
    JOIN sync_runs r ON r.id = target.run_id
    JOIN sync_finding_groups f ON f.run_id = r.id
    LEFT JOIN sync_policy_libraries input
        ON
            input.policy_id = r.policy_id AND input.role = 'source'
            AND input.library_id = f.library_id
    WHERE
        r.id = $1
        AND f.kind NOT IN ('precedence_fallback', 'progress_gap')
        AND (
            f.library_id IS NULL OR f.library_id = target.library_id
            OR input.library_id IS NOT NULL
        )
    GROUP BY target.library_id
)

UPDATE sync_policy_libraries d
SET
    verified = CASE
        WHEN unresolved.kinds IS NULL
            THEN greatest(d.verified, target.generation)
        ELSE d.verified
    END,
    retry_at = CASE
        WHEN unresolved.kinds IS NULL THEN d.retry_at
        ELSE current_timestamp + INTERVAL '1 day'
    END,
    retries = 0
FROM sync_run_destinations target
JOIN sync_runs r ON r.id = target.run_id
JOIN sync_policies p ON p.id = r.policy_id AND p.revision = r.policy_revision
LEFT JOIN unresolved ON unresolved.library_id = target.library_id
WHERE
    r.id = $1 AND d.policy_id = r.policy_id AND d.library_id = target.library_id
    AND r.content_evidence IS NOT NULL AND r.status <> 'cancelled'
    AND NOT coalesce(
        unresolved.kinds
        && ARRAY[
            'destination_unavailable', 'lookup_failed', 'planning_failed'
        ],
        FALSE
    )
    AND NOT EXISTS (
        SELECT 1 FROM sync_policy_libraries s
        WHERE
            s.policy_id = d.policy_id AND s.role = 'source'
            AND NOT EXISTS (
                SELECT 1 FROM catalog_scans c
                WHERE c.library_id = s.library_id AND c.status = 'complete'
            )
    )
    AND NOT EXISTS (
        SELECT 1 FROM sync_writes w
        WHERE
            w.run_id = $1 AND w.library_id = d.library_id
            AND w.status <> 'applied'
    )
"#,
    )
    .bind(run)
    .execute(tx)
    .await?;
    Ok(())
}
