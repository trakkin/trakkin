use std::{
    collections::HashMap,
    fs, io,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

use tokio::{sync::Notify, task};
use trakkin_mappings_corpus::{Corpus, Location, Snapshot};
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    files,
    mappings::{MappingError, Mappings},
    storage::mappings::{MappingSource, MappingStore},
};

type SharedCorpus = Arc<Mutex<Option<Corpus>>>;

#[derive(Clone)]
pub struct MappingService {
    pub store: MappingStore,
    pub(crate) wake: Arc<Notify>,
    corpora: Arc<Mutex<HashMap<Uuid, SharedCorpus>>>,
    data_directory: PathBuf,
}

impl MappingService {
    pub fn new(store: MappingStore, data_directory: PathBuf) -> Self {
        Self {
            store,
            wake: Arc::default(),
            corpora: Arc::default(),
            data_directory,
        }
    }

    pub async fn add_source(
        &self,
        display_name: &str,
        repository: &str,
        branch: &str,
    ) -> Result<MappingSource, ApplicationError> {
        let display_name = display_name.trim();
        if display_name.is_empty() {
            return Err(ApplicationError::new(
                ApplicationErrorCode::InvalidRequest,
                "the mapping source needs a name",
            ));
        }
        let location =
            Location::new(repository.trim(), branch.trim()).map_err(MappingError::Corpus)?;
        let source = self.store.add_source(display_name, &location).await?;
        self.wake.notify_one();
        Ok(source)
    }

    pub async fn remove_source(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.store.remove_source(id).await?;
        self.corpora
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        match fs::remove_dir_all(self.cache(id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                tracing::warn!(source = %id, %error, "the copy of a mapping source could not be removed");
            }
            _ => {}
        }
        Ok(())
    }

    pub async fn check_source(&self, id: Uuid) -> Result<(), ApplicationError> {
        self.store.request_check(id).await?;
        self.wake.notify_one();
        Ok(())
    }

    pub async fn check_next(&self) -> Result<bool, ApplicationError> {
        let Some(source) = self.store.due_source().await? else {
            return Ok(false);
        };
        match self.refresh(&source).await {
            Ok(snapshot) => {
                let current = (snapshot.commit(), snapshot.len());
                self.store.record_check(source.id, Ok(current)).await?;
            }
            Err(error) => {
                let message = error.to_string();
                self.store.record_check(source.id, Err(&message)).await?;
            }
        }
        Ok(true)
    }

    // What the file in the data directory says comes before every source, and older sources come before newer ones.
    pub async fn load(&self) -> Result<Mappings, ApplicationError> {
        let text = files::read_or_empty(&self.data_directory.join("mappings.trk"))
            .map_err(MappingError::from)?;
        let mut snapshots = Vec::new();
        for source in self.store.sources().await? {
            let corpus = self.corpus(source.id);
            let visible = corpus
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .and_then(Corpus::visible);
            snapshots.push(match visible {
                Some(snapshot) => snapshot,
                None => self.refresh(&source).await?,
            });
        }
        let mappings = task::spawn_blocking(move || Mappings::resolve(&text, &snapshots))
            .await
            .map_err(io::Error::other)
            .map_err(MappingError::from)??;
        Ok(mappings)
    }

    async fn refresh(&self, source: &MappingSource) -> Result<Arc<Snapshot>, MappingError> {
        let corpus = self.corpus(source.id);
        let location = source.location();
        let cache = self.cache(source.id);
        task::spawn_blocking(move || {
            let mut corpus = corpus.lock().unwrap_or_else(PoisonError::into_inner);
            if corpus.is_none() {
                *corpus = Some(location.open(None, || Ok(cache))?);
            }
            let corpus = corpus.as_mut().expect("the corpus was opened above");
            Ok(corpus.refresh()?)
        })
        .await
        .map_err(io::Error::other)?
    }

    fn corpus(&self, id: Uuid) -> SharedCorpus {
        let mut corpora = self.corpora.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(corpora.entry(id).or_default())
    }

    fn cache(&self, id: Uuid) -> PathBuf {
        self.data_directory.join("mappings").join(id.to_string())
    }
}
