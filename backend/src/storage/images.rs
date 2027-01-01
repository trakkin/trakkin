use sqlx::{FromRow, PgPool};
use thiserror::Error;
use trakkin_provider_release::decode_icon;
use trakkin_provider_sdk::control::{Image, ImageReference, Key};
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::catalog::{Artwork, ArtworkShape},
};

#[derive(Clone)]
pub struct ImageStore {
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
    pub image: ImageReference,
}

#[derive(FromRow)]
struct ConnectionIconRow {
    #[sqlx(flatten)]
    access: ImageAccess,
    icon: String,
}

#[derive(FromRow)]
struct LibraryIconRow {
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
pub enum ImageError {
    #[error("image was not found")]
    NotFound,
    #[error("image changed while it was read")]
    Changed,
    #[error("image database operation failed: {0}")]
    Database(#[from] sqlx::Error),
}

impl ImageStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn provider_icon(&self, provider_id: &str) -> Result<Image, ImageError> {
        let icon: Option<Option<String>> = sqlx::query_scalar(
            r#"
SELECT i.metadata ->> 'icon'
FROM providers p
JOIN provider_installations i ON i.artifact_id = p.artifact_id
WHERE p.provider_id = $1
"#,
        )
        .bind(provider_id)
        .fetch_optional(&self.pool)
        .await?;
        let (content_type, content) = icon
            .flatten()
            .as_deref()
            .and_then(decode_icon)
            .ok_or(ImageError::NotFound)?;
        Ok(Image {
            content,
            content_type: content_type.into(),
        })
    }

    pub async fn connection_icon(
        &self,
        user_id: Uuid,
        connection_id: Uuid,
    ) -> Result<ImageTarget, ImageError> {
        let row: ConnectionIconRow = sqlx::query_as(
            r#"
SELECT
    c.id AS connection_id, c.provider_id AS provider, c.execution_revision,
    p.artifact_id AS artifact, c.icon
FROM connections c
JOIN providers p ON p.provider_id = c.provider_id
WHERE
    c.id = $1 AND c.user_id = $2
    AND c.status = 'ready' AND c.icon IS NOT NULL
"#,
        )
        .bind(connection_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ImageError::NotFound)?;
        Ok(ImageTarget {
            access: row.access,
            image: ImageReference::ConnectionIcon(row.icon),
        })
    }

    pub async fn library_icon(
        &self,
        user_id: Uuid,
        library_id: Uuid,
    ) -> Result<ImageTarget, ImageError> {
        let row: LibraryIconRow = sqlx::query_as(
            r#"
SELECT
    c.id AS connection_id, c.provider_id AS provider, c.execution_revision,
    p.artifact_id AS artifact,
    s.provider_key_namespace, s.provider_key_value, s.icon
FROM libraries s
JOIN connections c ON c.id = s.connection_id
JOIN providers p ON p.provider_id = c.provider_id
WHERE
    s.id = $1 AND s.availability <> 'removed' AND s.icon IS NOT NULL
    AND c.user_id = $2 AND c.status = 'ready'
"#,
        )
        .bind(library_id)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ImageError::NotFound)?;
        Ok(ImageTarget {
            access: row.access,
            image: ImageReference::LibraryIcon {
                library: Key::new(row.provider_key_namespace, row.provider_key_value),
                key: row.icon,
            },
        })
    }

    pub async fn item_artwork(
        &self,
        user_id: Uuid,
        library_id: Uuid,
        item_key: &str,
        shape: ArtworkShape,
    ) -> Result<ImageTarget, ImageError> {
        let row: ItemArtworkRow = sqlx::query_as(
            r#"
SELECT
    c.id AS connection_id, c.provider_id AS provider, c.execution_revision,
    p.artifact_id AS artifact,
    s.provider_key_namespace, s.provider_key_value,
    to_jsonb(i.artwork) AS artwork
FROM catalog_items i
JOIN libraries s ON s.id = i.library_id
JOIN connections c ON c.id = s.connection_id
JOIN providers p ON p.provider_id = c.provider_id
WHERE
    i.library_id = $1 AND i.item_key = $2 AND i.removed_at IS NULL
    AND s.included AND s.availability <> 'removed'
    AND c.user_id = $3 AND c.status = 'ready'
"#,
        )
        .bind(library_id)
        .bind(item_key)
        .bind(user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ImageError::NotFound)?;
        let key = match shape {
            ArtworkShape::Portrait => row.artwork.portrait,
            ArtworkShape::Landscape => row.artwork.landscape,
            ArtworkShape::Square => row.artwork.square,
        };
        Ok(ImageTarget {
            access: row.access,
            image: ImageReference::ItemArtwork {
                library: Key::new(row.provider_key_namespace, row.provider_key_value),
                item: item_key.into(),
                key: key.ok_or(ImageError::NotFound)?,
            },
        })
    }
}

impl From<ImageError> for ApplicationError {
    #[track_caller]
    fn from(error: ImageError) -> Self {
        match error {
            ImageError::NotFound => Self::new(
                ApplicationErrorCode::ImageNotFound,
                "This picture doesn't exist.",
            ),
            ImageError::Changed => Self::new(
                ApplicationErrorCode::ImageChanged,
                "The picture changed while Trakkin was reading it. Try again.",
            ),
            ImageError::Database(error) => error.into(),
        }
    }
}
