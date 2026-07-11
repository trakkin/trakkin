use std::{
    collections::{BTreeMap, VecDeque},
    process::ExitCode,
    sync::{Mutex, MutexGuard},
};

use serde::Deserialize;
use tokio_stream::iter;
use trakkin_provider_sdk::{
    ConfigurationField, ConfigurationValue, Item, ItemStream, LibraryProvider, ProviderControl,
    Source, Status, async_trait, run_provider,
};

#[derive(Default, Deserialize)]
struct Contents {
    sources: BTreeMap<String, Vec<Film>>,
    // What the sources become after each listing.
    #[serde(default)]
    later: VecDeque<BTreeMap<String, Vec<Film>>>,
    #[serde(default)]
    catalog: Vec<Film>,
}

#[derive(Default)]
struct Shelf(Mutex<Contents>);

#[derive(Clone, Deserialize)]
struct Film {
    title: String,
    #[serde(default)]
    references: Vec<String>,
    #[serde(default)]
    completed: bool,
    #[serde(default)]
    read_only: bool,
}

impl Contents {
    fn films(&mut self, source: &str) -> Result<&mut Vec<Film>, Status> {
        self.sources
            .iter_mut()
            .find(|(name, _)| name.to_lowercase() == source)
            .map(|(_, films)| films)
            .ok_or_else(|| Status::not_found("this library no longer exists"))
    }
}

impl From<Film> for Item {
    fn from(film: Film) -> Self {
        Self {
            key: film.title.to_lowercase(),
            title: film.title,
            references: film.references,
            completed: film.completed,
        }
    }
}

impl Shelf {
    fn contents(&self) -> MutexGuard<'_, Contents> {
        self.0.lock().unwrap()
    }
}

#[async_trait]
impl ProviderControl for Shelf {
    async fn describe_connection(&self) -> Result<Vec<ConfigurationField>, Status> {
        Ok(vec![ConfigurationField {
            key: "contents".to_owned(),
            display_name: "Contents".to_owned(),
            required: true,
            secret: true,
            ..Default::default()
        }])
    }

    async fn open_connection(&self, settings: Vec<ConfigurationValue>) -> Result<(), Status> {
        let contents = settings
            .iter()
            .find(|setting| setting.key == "contents")
            .ok_or_else(|| Status::invalid_argument("contents are required"))?;
        let contents: Contents = toml::from_str(&contents.value)
            .map_err(|error| Status::invalid_argument(error.to_string()))?;
        if contents.sources.is_empty() {
            return Err(Status::unauthenticated("sign in again"));
        }
        *self.contents() = contents;
        Ok(())
    }
}

#[async_trait]
impl LibraryProvider for Shelf {
    async fn list_sources(&self) -> Result<Vec<Source>, Status> {
        let contents = self.contents();
        let sources = contents.sources.keys().map(|name| Source {
            key: name.to_lowercase(),
            name: name.clone(),
        });
        Ok(sources.collect())
    }

    async fn list_items(&self, source: &str) -> Result<ItemStream, Status> {
        let mut contents = self.contents();
        let films = contents.films(source)?.clone();
        if let Some(sources) = contents.later.pop_front() {
            contents.sources = sources;
        }
        Ok(Box::pin(iter(
            films.into_iter().map(|film| Ok(film.into())),
        )))
    }

    async fn lookup(&self, _: &str, references: &[String]) -> Result<Vec<Item>, Status> {
        let contents = self.contents();
        let films = contents.catalog.iter().filter(|film| {
            film.references
                .iter()
                .any(|reference| references.contains(reference))
        });
        Ok(films.cloned().map(Item::from).collect())
    }

    async fn complete_item(&self, source: &str, key: &str) -> Result<(), Status> {
        let mut contents = self.contents();
        let added = contents
            .catalog
            .iter()
            .position(|film| film.title.to_lowercase() == key);
        if let Some(index) = added {
            let film = contents.catalog.remove(index);
            contents.films(source)?.push(film);
        }
        let film = contents
            .films(source)?
            .iter_mut()
            .find(|film| film.title.to_lowercase() == key)
            .ok_or_else(|| Status::not_found("this film no longer exists"))?;
        if film.read_only {
            return Err(Status::unimplemented("this film cannot change"));
        }
        film.completed = true;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    run_provider(Shelf::default()).await
}
