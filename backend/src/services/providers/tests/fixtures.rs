use std::path::Path;

use crate::{services::providers::PostgresProviderRegistry, storage::database::DatabaseRuntime};

pub(crate) async fn registry(root: &Path) -> (DatabaseRuntime, PostgresProviderRegistry) {
    let database = DatabaseRuntime::start(root).await.unwrap();
    let registry = PostgresProviderRegistry::new(
        database.pool(),
        root.join("providers"),
        root.join("runtime"),
    );
    (database, registry)
}

pub(super) fn metadata(platform: &str) -> serde_json::Value {
    serde_json::json!({
        "schema": trakkin_provider_release::PROVIDER_SCHEMA,
        "id": "dev.trakkin.fixture",
        "name": "Fixture",
        "version": "0.0.0",
        "platforms": [platform],
        "protocol": trakkin_provider_sdk::PROTOCOL_VERSION.to_string(),
    })
}
