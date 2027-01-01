use std::sync::Arc;

use time::{Duration, OffsetDateTime};
use trakkin::{
    models::{
        auth::ADMIN_ID,
        mappings::{
            MappingSource, MappingState, QueryMappings, ResolveMappingUnits, SaveMappingRequest,
            SaveMappingSource,
        },
    },
    storage::mappings::{MappingStore, MappingUpdates},
};
use trakkin_fixtures::git::GitServer;

use super::database::TestDatabase;

/// A mapping store that follows a Git repository.
pub struct Followed {
    pub store: Arc<MappingStore>,
    pub server: GitServer,
    pub source: String,
    updates: MappingUpdates,
    started: OffsetDateTime,
}

impl Followed {
    /// Imports the mappings of a new repository.
    pub async fn import(database: &TestDatabase, mappings: &str) -> Self {
        let server = GitServer::open(database.path()).await;
        server.commit(mappings).await;
        let followed = Self::connect(open(database).await, server).await;
        followed.check_after(0).await;
        followed
    }

    pub async fn connect(store: Arc<MappingStore>, server: GitServer) -> Self {
        Self {
            source: add_git_source(&store, &server.remote).await,
            updates: MappingUpdates::new(store.clone()),
            started: OffsetDateTime::now_utc() + Duration::SECOND,
            store,
            server,
        }
    }

    /// Continues with a store that was opened again.
    pub fn with_store(self, store: Arc<MappingStore>) -> Self {
        Self {
            updates: MappingUpdates::new(store.clone()),
            store,
            ..self
        }
    }

    /// Checks the repository as if this many minutes had passed since the import.
    pub async fn check_after(&self, minutes: i64) {
        let now = self.started + Duration::seconds(61 * minutes);
        self.updates.poll_due(now, None).await.unwrap();
    }

    pub async fn state(&self) -> MappingSource {
        mapping_source(&self.store, &self.source).await
    }
}

pub async fn open(database: &TestDatabase) -> Arc<MappingStore> {
    let directory = database.path().join("mappings");
    let store = MappingStore::open(database.pool.clone(), &directory).await;
    Arc::new(store.unwrap())
}

pub async fn save(store: &MappingStore, record: impl Into<String>) -> MappingState {
    let command = SaveMappingRequest {
        expected_fingerprint: store.state().await.unwrap().fingerprint,
        record: record.into(),
        replaces: None,
    };
    store.save(command).await.unwrap()
}

/// The claims that apply to each reference.
pub async fn claims<const N: usize>(
    store: &MappingStore,
    references: [&str; N],
) -> Vec<Vec<String>> {
    let command = ResolveMappingUnits {
        expected_fingerprint: None,
        unit_keys: references.map(String::from).into(),
    };
    let resolved = store.resolve_units(command).await.unwrap();
    resolved
        .units
        .into_iter()
        .map(|unit| unit.mapping_ids)
        .collect()
}

/// Settings of a repository that is checked every minute.
pub async fn git_source(store: &MappingStore, url: &str) -> SaveMappingSource {
    SaveMappingSource {
        expected_fingerprint: store.state().await.unwrap().fingerprint,
        id: None,
        display_name: "Reviewed corpus".into(),
        url: url.into(),
        branch: "main".into(),
        interval_minutes: Some(1),
        enabled: true,
    }
}

pub async fn add_git_source(store: &MappingStore, url: &str) -> String {
    let command = git_source(store, url).await;
    store.save_source(command).await.unwrap();
    let sources = store.sources().await.unwrap().sources;
    let mut sources = sources.into_iter();
    sources
        .find(|source| source.url.as_deref() == Some(url))
        .unwrap()
        .id
}

pub async fn mapping_source(store: &MappingStore, id: &str) -> MappingSource {
    let sources = store.sources().await.unwrap().sources;
    let mut sources = sources.into_iter();
    sources.find(|source| source.id == id).unwrap()
}

pub fn mapping_query() -> QueryMappings {
    QueryMappings {
        user_id: ADMIN_ID,
        expected_fingerprint: None,
        source: None,
        search: None,
        canonical_statement: None,
        mapping_id: None,
        operator: None,
        endpoint: None,
        catalog_only: false,
        limit: 50,
        cursor: None,
    }
}
