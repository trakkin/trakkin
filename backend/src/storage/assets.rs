use serde_json::Value;
use sqlx::{FromRow, PgPool};
use thiserror::Error;
use uuid::Uuid;

use crate::{
    adapters::contract::{AdapterAssetOwner, AdapterKey},
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    services::assets::{BinaryAssetTarget, ReadDirectoryArtwork, ReadItemArtwork},
};

#[derive(Clone)]
pub struct PostgresProviderAccessRepository {
    pool: PgPool,
}

#[derive(FromRow)]
struct DirectoryArtworkTargetRow {
    connection_id: Uuid,
    provider: String,
    #[sqlx(flatten)]
    deployment: crate::models::providers::ProviderDeployment,
    execution_revision: i64,
    capability_revision: i64,
    account_id: Uuid,
    source_key_namespace: String,
    source_key_value: String,
    capabilities: Value,
    artwork: Value,
    connection_artwork: Value,
}

#[derive(FromRow)]
struct AssetTargetRow {
    connection_id: Uuid,
    provider: String,
    #[sqlx(flatten)]
    deployment: crate::models::providers::ProviderDeployment,
    execution_revision: i64,
    capability_revision: i64,
    account_id: Uuid,
    source_key_namespace: String,
    source_key_value: String,
    capabilities: Value,
    asset_exists: bool,
}

#[derive(Debug, Error)]
pub enum ProviderAccessError {
    #[error("native source was not found")]
    SourceNotFound,
    #[error("catalog has no available publication")]
    CatalogUnavailable,
    #[error("catalog publication changed")]
    PublicationExpired,
    #[error("binary asset was not found in the published catalog")]
    AssetNotFound,
    #[error("source does not advertise binary asset reads")]
    AssetCapabilityUnavailable,
    #[error("stored provider capabilities are invalid")]
    InvalidCapabilities,
    #[error("provider access database operation failed: {0}")]
    Database(#[from] sqlx::Error),
}

impl PostgresProviderAccessRepository {
    pub async fn resolve_directory_artwork(
        &self,
        command: &ReadDirectoryArtwork,
    ) -> Result<BinaryAssetTarget, ProviderAccessError> {
        let row = sqlx::query_as::<_, DirectoryArtworkTargetRow>(
            "SELECT
    source.connection_id,
    connection.provider_id AS provider,
    deployment.artifact_id, deployment.generation,
    connection.execution_revision,
    source.capability_revision,
    source.account_id,
    source.provider_key_namespace AS source_key_namespace,
    source.provider_key_value AS source_key_value,
    source.capabilities,
    source.artwork,
    connection.artwork AS connection_artwork
FROM sources AS source
INNER JOIN connections AS connection ON connection.id = source.connection_id
INNER JOIN
    provider_deployments AS deployment
    ON deployment.provider_id = connection.provider_id
WHERE
    source.id = $1
    AND source.availability <> 'removed'
    AND connection.user_id = $2
    AND connection.status = 'ready'
",
        )
        .bind(command.source_id)
        .bind(command.user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ProviderAccessError::SourceNotFound)?;
        let assets: Vec<trakkin_provider_sdk::control::model::BinaryAssetReference> =
            serde_json::from_value(if command.connection {
                row.connection_artwork
            } else {
                row.artwork
            })
            .map_err(|_| ProviderAccessError::InvalidCapabilities)?;
        let asset_key = protocol_key(command.asset_key.namespace(), command.asset_key.value())?;
        if !assets.iter().any(|asset| asset.key == asset_key) {
            return Err(ProviderAccessError::AssetNotFound);
        }
        let (maximum_bytes, content_types) = parse_asset_capability(&row.capabilities)?;
        Ok(BinaryAssetTarget {
            connection_id: row.connection_id,
            provider: row.provider,
            deployment: row.deployment,
            execution_revision: row.execution_revision,
            capability_revision: row.capability_revision,
            account_id: row.account_id,
            owner: if command.connection {
                AdapterAssetOwner::Connection
            } else {
                AdapterAssetOwner::Source(AdapterKey::new(
                    row.source_key_namespace,
                    row.source_key_value,
                ))
            },
            asset_key,
            maximum_bytes,
            content_types,
        })
    }

    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn resolve_item_artwork(
        &self,
        command: &ReadItemArtwork,
    ) -> Result<BinaryAssetTarget, ProviderAccessError> {
        let row = sqlx::query_as::<_, AssetTargetRow>(
            "SELECT
    source.connection_id,
    connection.provider_id AS provider,
    deployment.artifact_id, deployment.generation,
    connection.execution_revision,
    source.capability_revision,
    source.account_id,
    source.provider_key_namespace AS source_key_namespace,
    source.provider_key_value AS source_key_value,
    source.capabilities,
    EXISTS(
        SELECT 1
        FROM catalog_items media
        CROSS JOIN
            LATERAL
            UNNEST(media.artwork) asset
        WHERE
            media.source_id = source.id
            AND $2 = 'item'
            AND media.removed_at IS NULL
            AND CONVERT_TO(media.item_key, 'UTF8') = $3
            AND asset.namespace = $4
            AND CONVERT_TO(asset.key, 'UTF8') = $5
    ) AS asset_exists
FROM sources AS source
INNER JOIN connections AS connection ON connection.id = source.connection_id
INNER JOIN
    provider_deployments AS deployment
    ON deployment.provider_id = connection.provider_id
WHERE
    source.id = $1
    AND source.included AND source.availability <> 'removed'
    AND connection.user_id = $6
    AND connection.status = 'ready'
",
        )
        .bind(command.source_id)
        .bind(command.provider_item_key.namespace())
        .bind(command.provider_item_key.value())
        .bind(command.asset_key.namespace())
        .bind(command.asset_key.value())
        .bind(command.user_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(ProviderAccessError::SourceNotFound)?;
        if !row.asset_exists {
            return Err(ProviderAccessError::AssetNotFound);
        }
        let (maximum_bytes, content_types) = parse_asset_capability(&row.capabilities)?;
        let asset_key = protocol_key(command.asset_key.namespace(), command.asset_key.value())?;
        Ok(BinaryAssetTarget {
            connection_id: row.connection_id,
            provider: row.provider,
            deployment: row.deployment,
            execution_revision: row.execution_revision,
            capability_revision: row.capability_revision,
            account_id: row.account_id,
            owner: AdapterAssetOwner::Item {
                source: AdapterKey::new(row.source_key_namespace, row.source_key_value),
                item: protocol_key(
                    command.provider_item_key.namespace(),
                    command.provider_item_key.value(),
                )?,
            },
            asset_key,
            maximum_bytes,
            content_types,
        })
    }
}

fn parse_asset_capability(capabilities: &Value) -> Result<(u64, Vec<String>), ProviderAccessError> {
    let capability = capabilities
        .get("assets")
        .filter(|capability| !capability.is_null())
        .ok_or(ProviderAccessError::AssetCapabilityUnavailable)?;
    let maximum_bytes = capability
        .get("maximumBytes")
        .and_then(Value::as_u64)
        .filter(|maximum| *maximum > 0)
        .ok_or(ProviderAccessError::InvalidCapabilities)?;
    let content_types = string_array(capability.get("contentTypes"))?;
    Ok((maximum_bytes, content_types))
}

fn string_array(value: Option<&Value>) -> Result<Vec<String>, ProviderAccessError> {
    let values = value
        .and_then(Value::as_array)
        .ok_or(ProviderAccessError::InvalidCapabilities)?;
    let strings = values
        .iter()
        .map(|value| {
            value
                .as_str()
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
                .ok_or(ProviderAccessError::InvalidCapabilities)
        })
        .collect::<Result<Vec<_>, _>>()?;
    if strings.is_empty() {
        return Err(ProviderAccessError::InvalidCapabilities);
    }
    Ok(strings)
}

fn protocol_key(namespace: &str, value: &[u8]) -> Result<AdapterKey, ProviderAccessError> {
    let value = std::str::from_utf8(value).map_err(|_| ProviderAccessError::AssetNotFound)?;
    Ok(AdapterKey::new(namespace, value))
}

impl IntoApplicationError for ProviderAccessError {
    fn into_application_error(self) -> ApplicationError {
        match self {
            Self::SourceNotFound => ApplicationError::new(
                ApplicationErrorCode::SourceNotFound,
                "native source was not found",
            ),
            Self::CatalogUnavailable => ApplicationError::new(
                ApplicationErrorCode::StreamUnavailable,
                "catalog has no available publication",
            ),
            Self::PublicationExpired => ApplicationError::new(
                ApplicationErrorCode::CatalogPublicationExpired,
                "catalog publication changed",
            ),
            Self::AssetNotFound => ApplicationError::new(
                ApplicationErrorCode::BinaryAssetNotFound,
                "binary asset was not found",
            ),
            Self::AssetCapabilityUnavailable => ApplicationError::new(
                ApplicationErrorCode::ProviderCapabilityUnavailable,
                "provider capability is unavailable",
            ),
            Self::InvalidCapabilities => ApplicationError::new(
                ApplicationErrorCode::InvalidProviderData,
                "stored provider capabilities are invalid",
            ),
            Self::Database(_) => ApplicationError::new(
                ApplicationErrorCode::Internal,
                "provider access operation failed",
            ),
        }
    }
}
