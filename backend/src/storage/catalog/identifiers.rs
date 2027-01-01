use sqlx::types::Json;
use uuid::Uuid;

use super::{CatalogError, CatalogStore};
use crate::models::catalog::{
    IdentifierNamespace, IdentifierPrecedence, IdentifierSettings, Profile,
};

impl CatalogStore {
    pub async fn identifier_precedence(
        &self,
        user_id: Uuid,
        library_id: Uuid,
    ) -> Result<IdentifierPrecedence, CatalogError> {
        let mut tx = self.pool.begin().await?;
        Self::require_ownership_in(&mut *tx, user_id, library_id).await?;
        let precedence = precedence(&mut tx, library_id).await?;
        tx.commit().await?;
        Ok(precedence)
    }

    pub async fn identifier_settings(
        &self,
        user_id: Uuid,
        library_id: Uuid,
    ) -> Result<IdentifierSettings, CatalogError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        Self::require_ownership_in(&mut *tx, user_id, library_id).await?;
        let precedence = precedence(&mut tx, library_id).await?;
        let profile = sqlx::query_scalar::<_, Option<Json<Profile>>>(
            "SELECT profile FROM catalog_library_updates WHERE library_id = $1",
        )
        .bind(library_id)
        .fetch_one(&mut *tx)
        .await?;
        let own = profile
            .map(|Json(profile)| profile.identity_namespaces)
            .unwrap_or_default();
        let namespaces = sqlx::query_as::<_, (String, i64)>(
            r#"
SELECT
    split_part(root, '://', 1) AS namespace,
    count(DISTINCT i.item_key) AS items
FROM catalog_items i
CROSS JOIN LATERAL unnest(i.address_roots) AS root
WHERE i.library_id = $1 AND i.removed_at IS NULL
GROUP BY 1
ORDER BY 1
"#,
        )
        .bind(library_id)
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .filter(|(namespace, _)| !own.contains(namespace))
        .map(|(namespace, items)| IdentifierNamespace { namespace, items })
        .collect();
        tx.commit().await?;
        Ok(IdentifierSettings {
            precedence,
            namespaces,
        })
    }

    pub async fn set_identifier_precedence(
        &self,
        user_id: Uuid,
        library_id: Uuid,
        precedence: &IdentifierPrecedence,
    ) -> Result<(), CatalogError> {
        let updated = sqlx::query(
            r#"
UPDATE libraries s
SET preferred_identifiers = $3, ignored_identifiers = $4
FROM connections c
WHERE
    s.id = $1
    AND c.id = s.connection_id
    AND c.user_id = $2
    AND s.included
    AND s.removed_at IS NULL
"#,
        )
        .bind(library_id)
        .bind(user_id)
        .bind(&precedence.preferred)
        .bind(precedence.ignored.iter().collect::<Vec<_>>())
        .execute(&self.pool)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(CatalogError::Unavailable);
        }
        Ok(())
    }
}

async fn precedence(
    tx: &mut sqlx::PgConnection,
    library_id: Uuid,
) -> Result<IdentifierPrecedence, CatalogError> {
    let (preferred, ignored) = sqlx::query_as::<_, (Vec<String>, Vec<String>)>(
        "SELECT preferred_identifiers, ignored_identifiers FROM libraries WHERE id = $1",
    )
    .bind(library_id)
    .fetch_one(tx)
    .await?;
    Ok(IdentifierPrecedence {
        preferred,
        ignored: ignored.into_iter().collect(),
    })
}
