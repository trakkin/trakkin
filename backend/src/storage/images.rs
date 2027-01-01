use sqlx::{FromRow, PgPool};
use thiserror::Error;
use trakkin_provider_release::decode_icon;
use uuid::Uuid;

use crate::{
    adapters::contract::{AdapterImage, AdapterImageReference, AdapterKey},
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    models::catalog::{Artwork, ArtworkShape},
};

#[derive(Clone)]
pub struct PostgresImageRepository {
    pool: PgPool,
}

#[derive(Clone, Debug, Eq, PartialEq, FromRow)]
pub struct ImageAccess {
    pub connection_id: Uuid,
    pub provider: String,
    pub artifact: Uuid,
    pub execution_revision: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImageTarget {
    pub access: ImageAccess,
    pub image: AdapterImageReference,
}

#[derive(FromRow)]
struct ConnectionIconRow {
    #[sqlx(flatten)]
    access: ImageAccess,
    icon: String,
}

#[derive(FromRow)]
struct SourceIconRow {
    #[sqlx(flatten)]
    access: ImageAccess,
    provider_key_namespace: String,
    provider_key_value: String,
    icon: String,
}

#[derive(FromRow)]
struct ItemArtworkRow {
    #[sqlx(flatten)]
    access: ImageAccess,
    provider_key_namespace: String,
    provider_key_value: String,
    #[sqlx(json)]
    artwork: Artwork,
}

#[derive(Debug, Error)]
pub enum ImageAccessError {
    #[error("image was not found")]
    NotFound,
    #[error("image changed while it was read")]
    Changed,
    #[error("image database operation failed: {0}")]
    Database(#[from] sqlx::Error),
}

impl PostgresImageRepository {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn provider_icon(&self, provider_id: &str) -> Result<AdapterImage, ImageAccessError> {
        let icon = sqlx::query_scalar::<_, Option<String>>(
            "SELECT installation.metadata ->> 'icon'
FROM providers AS provider
INNER JOIN
    provider_installations AS installation
    ON installation.artifact_id = provider.artifact_id
WHERE provider.provider_id = $1
",
        )
        .bind(provider_id)
        .fetch_optional(&self.pool)
        .await?
        .flatten();
        let (content_type, content) = icon
            .as_deref()
            .and_then(decode_icon)
            .ok_or(ImageAccessError::NotFound)?;
        Ok(AdapterImage {
            content,
            content_type: content_type.into(),
        })
    }

    pub async fn connection_icon(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
    ) -> Result<ImageTarget, ImageAccessError> {
        let row = sqlx::query_as::<_, ConnectionIconRow>(
            "SELECT
    connection.id AS connection_id,
    connection.provider_id AS provider,
    provider.artifact_id AS artifact,
    connection.execution_revision,
    connection.icon
FROM connections AS connection
INNER JOIN
    providers AS provider
    ON provider.provider_id = connection.provider_id
WHERE
    connection.id = $1
    AND connection.user_id = $2
    AND connection.status = 'ready'
    AND connection.icon IS NOT NULL
",
        )
        .bind(connection_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ImageAccessError::NotFound)?;
        Ok(ImageTarget {
            access: row.access,
            image: AdapterImageReference::ConnectionIcon(row.icon),
        })
    }

    pub async fn source_icon(
        &self,
        user_id: Uuid,
        source_id: Uuid,
    ) -> Result<ImageTarget, ImageAccessError> {
        let row = sqlx::query_as::<_, SourceIconRow>(
            "SELECT
    connection.id AS connection_id,
    connection.provider_id AS provider,
    provider.artifact_id AS artifact,
    connection.execution_revision,
    source.provider_key_namespace,
    source.provider_key_value,
    source.icon
FROM sources AS source
INNER JOIN connections AS connection ON connection.id = source.connection_id
INNER JOIN
    providers AS provider
    ON provider.provider_id = connection.provider_id
WHERE
    source.id = $1
    AND source.availability <> 'removed'
    AND source.icon IS NOT NULL
    AND connection.user_id = $2
    AND connection.status = 'ready'
",
        )
        .bind(source_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ImageAccessError::NotFound)?;
        Ok(ImageTarget {
            access: row.access,
            image: AdapterImageReference::LibraryIcon {
                library: AdapterKey::new(row.provider_key_namespace, row.provider_key_value),
                key: row.icon,
            },
        })
    }

    pub async fn item_artwork(
        &self,
        user_id: Uuid,
        source_id: Uuid,
        item_key: &str,
        shape: ArtworkShape,
    ) -> Result<ImageTarget, ImageAccessError> {
        let row = sqlx::query_as::<_, ItemArtworkRow>(
            "SELECT
    connection.id AS connection_id,
    connection.provider_id AS provider,
    provider.artifact_id AS artifact,
    connection.execution_revision,
    source.provider_key_namespace,
    source.provider_key_value,
    TO_JSONB(item.artwork) AS artwork
FROM catalog_items AS item
INNER JOIN sources AS source ON source.id = item.source_id
INNER JOIN connections AS connection ON connection.id = source.connection_id
INNER JOIN
    providers AS provider
    ON provider.provider_id = connection.provider_id
WHERE
    item.source_id = $1
    AND item.item_key = $2
    AND item.removed_at IS NULL
    AND source.included AND source.availability <> 'removed'
    AND connection.user_id = $3
    AND connection.status = 'ready'
",
        )
        .bind(source_id)
        .bind(item_key)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ImageAccessError::NotFound)?;
        let key = match shape {
            ArtworkShape::Portrait => row.artwork.portrait,
            ArtworkShape::Landscape => row.artwork.landscape,
            ArtworkShape::Square => row.artwork.square,
        };
        Ok(ImageTarget {
            access: row.access,
            image: AdapterImageReference::ItemArtwork {
                library: AdapterKey::new(row.provider_key_namespace, row.provider_key_value),
                item: item_key.into(),
                key: key.ok_or(ImageAccessError::NotFound)?,
            },
        })
    }
}

impl IntoApplicationError for ImageAccessError {
    fn into_application_error(self) -> ApplicationError {
        match self {
            Self::NotFound => {
                ApplicationError::new(ApplicationErrorCode::ImageNotFound, "image was not found")
            }
            Self::Changed => ApplicationError::new(
                ApplicationErrorCode::CatalogPublicationExpired,
                "image changed while it was read",
            ),
            Self::Database(_) => ApplicationError::internal("image operation failed"),
        }
    }
}
