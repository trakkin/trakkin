use std::collections::{HashMap, HashSet};

use sqlx::{FromRow, Postgres, QueryBuilder};
use time::OffsetDateTime;
use trakkin_provider_sdk::control::Term;
use uuid::Uuid;

use super::{ConnectionError, ConnectionStore, deletion::suspend, lock_active};
use crate::{
    models::{
        connections::{
            Connection, ConnectionDirectoryEntry, ConnectionLibrary, LibraryAvailability,
            LibrarySelection,
        },
        providers::ProviderDisplay,
    },
    storage::begin_read,
};

enum Scope {
    Connection(Uuid),
    User(Uuid),
}

#[derive(FromRow)]
struct DirectoryRow {
    #[sqlx(flatten)]
    connection: Connection,
    has_icon: bool,
    discovery_error: Option<String>,
    retry_at: Option<OffsetDateTime>,
    #[sqlx(json(nullable))]
    metadata: Option<ProviderDisplay>,
}

#[derive(FromRow)]
struct LibraryRow {
    connection_id: Uuid,
    id: Uuid,
    included: bool,
    account_id: Uuid,
    account_display_name: String,
    display_name: String,
    icon: bool,
    kind_namespace: String,
    kind_name: String,
    availability: LibraryAvailability,
}

impl ConnectionStore {
    pub async fn directory(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<ConnectionDirectoryEntry>, ConnectionError> {
        let mut tx = begin_read(&self.pool).await?;
        let connections: Vec<DirectoryRow> = sqlx::query_as(
            r#"
SELECT
    c.id, c.user_id, c.provider_id, c.display_name, c.status,
    c.automatic, c.timer, c.created_at, c.updated_at,
    c.icon IS NOT NULL AND c.status = 'ready' AS has_icon,
    d.error AS discovery_error, d.retry_at, i.metadata
FROM connections c
LEFT JOIN
    connection_discoveries d
    ON d.connection_id = c.id AND c.status = 'unavailable'
LEFT JOIN providers p ON p.provider_id = c.provider_id
LEFT JOIN provider_installations i ON i.artifact_id = p.artifact_id
WHERE c.user_id = $1
ORDER BY c.created_at, c.id
"#,
        )
        .bind(user_id)
        .fetch_all(&mut *tx)
        .await?;
        let rows: Vec<LibraryRow> = library_query(Scope::User(user_id))
            .build_query_as()
            .fetch_all(&mut *tx)
            .await?;
        tx.commit().await?;
        let mut libraries = HashMap::<_, Vec<_>>::new();
        for row in rows {
            libraries
                .entry(row.connection_id)
                .or_default()
                .push(row.into());
        }
        Ok(connections
            .into_iter()
            .map(|row| {
                let (provider_name, provider_icon) =
                    row.metadata.map_or((None, false), |metadata| {
                        (metadata.name, metadata.icon.is_some())
                    });
                ConnectionDirectoryEntry {
                    libraries: libraries.remove(&row.connection.id).unwrap_or_default(),
                    icon: row.has_icon,
                    discovery_error: row.discovery_error,
                    retry_at: row.retry_at,
                    provider_name,
                    provider_icon,
                    connection: row.connection,
                }
            })
            .collect())
    }

    pub async fn libraries(
        &self,
        connection_id: Uuid,
    ) -> Result<Vec<ConnectionLibrary>, ConnectionError> {
        let rows: Vec<LibraryRow> = library_query(Scope::Connection(connection_id))
            .build_query_as()
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn select_libraries(
        &self,
        connection_id: Uuid,
        selection: LibrarySelection,
    ) -> Result<(), ConnectionError> {
        let mut tx = self.pool.begin().await?;
        lock_active(&mut tx, connection_id).await?;
        let discovering: bool = sqlx::query_scalar(
            r#"
SELECT EXISTS(
    SELECT 1 FROM connection_discoveries
    WHERE connection_id = $1 AND status IN ('running', 'cancelling')
)
"#,
        )
        .bind(connection_id)
        .fetch_one(&mut *tx)
        .await?;
        if discovering {
            return Err(ConnectionError::Busy);
        }
        let known: Vec<Uuid> = sqlx::query_scalar(
            r#"
SELECT id FROM libraries
WHERE connection_id = $1 AND removed_at IS NULL
FOR UPDATE
"#,
        )
        .bind(connection_id)
        .fetch_all(&mut *tx)
        .await?;
        let known = known.into_iter().collect::<HashSet<_>>();
        let chosen = selection.library_ids.iter().collect::<HashSet<_>>();
        if chosen.len() != selection.library_ids.len()
            || !chosen.iter().all(|id| known.contains(id))
        {
            return Err(ConnectionError::InvalidSelection);
        }
        let excluded: Vec<Uuid> = sqlx::query_scalar(
            r#"
SELECT id FROM libraries
WHERE connection_id = $1 AND included AND NOT (id = any($2))
"#,
        )
        .bind(connection_id)
        .bind(&selection.library_ids)
        .fetch_all(&mut *tx)
        .await?;
        suspend(&mut tx, &excluded, selection.confirm_sync_impact).await?;
        let changed = sqlx::query(
            r#"
UPDATE libraries SET included = (id = any($2))
WHERE
    connection_id = $1
    AND removed_at IS NULL
    AND included IS DISTINCT FROM (id = any($2))
"#,
        )
        .bind(connection_id)
        .bind(&selection.library_ids)
        .execute(&mut *tx)
        .await?;
        if changed.rows_affected() > 0 {
            sqlx::query(
                r#"
UPDATE connections
SET
    updated_at = clock_timestamp(), execution_revision = execution_revision + 1
WHERE id = $1
"#,
            )
            .bind(connection_id)
            .execute(&mut *tx)
            .await?;
        }
        if selection.scan {
            crate::storage::catalog::queue_scans(&mut tx, connection_id).await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

impl From<LibraryRow> for ConnectionLibrary {
    fn from(row: LibraryRow) -> Self {
        Self {
            id: row.id,
            included: row.included,
            account_id: row.account_id,
            account_display_name: row.account_display_name,
            display_name: row.display_name,
            icon: row.icon,
            kind: Term {
                namespace: row.kind_namespace,
                name: row.kind_name,
            },
            availability: row.availability,
        }
    }
}

fn library_query(scope: Scope) -> QueryBuilder<Postgres> {
    let mut query = QueryBuilder::new(
        r#"
SELECT
    s.connection_id, s.id, s.account_id, a.display_name AS account_display_name,
    s.display_name, s.icon IS NOT NULL AND c.status = 'ready' AS icon,
    s.kind_namespace, s.kind_name, s.availability, s.included
FROM libraries s
JOIN accounts a ON a.id = s.account_id
JOIN connections c ON c.id = s.connection_id
WHERE s.removed_at IS NULL AND a.removed_at IS NULL AND "#,
    );
    match scope {
        Scope::Connection(id) => query.push("c.id = ").push_bind(id),
        Scope::User(id) => query.push("c.user_id = ").push_bind(id),
    };
    query.push(" ORDER BY s.connection_id, a.display_name, s.display_name, s.id");
    query
}
