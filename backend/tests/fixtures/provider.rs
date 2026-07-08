use std::{
    collections::BTreeMap,
    process::ExitCode,
    sync::{Mutex, MutexGuard},
};

use serde::Deserialize;
use tokio_stream::iter;
use trakkin_provider_sdk::{
    Item, ItemStream, LibraryProvider, Source, Status, async_trait, run_provider,
};

#[derive(Deserialize)]
struct Settings {
    sources: BTreeMap<String, Vec<Film>>,
    #[serde(default)]
    catalog: Vec<Film>,
}

struct Shelf(Mutex<Settings>);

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

impl Settings {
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
    fn settings(&self) -> MutexGuard<'_, Settings> {
        self.0.lock().unwrap()
    }
}

#[async_trait]
impl LibraryProvider for Shelf {
    async fn list_sources(&self) -> Result<Vec<Source>, Status> {
        let settings = self.settings();
        if settings.sources.is_empty() {
            return Err(Status::unauthenticated("sign in again"));
        }
        let sources = settings.sources.keys().map(|name| Source {
            key: name.to_lowercase(),
            name: name.clone(),
        });
        Ok(sources.collect())
    }

    async fn list_items(&self, source: &str) -> Result<ItemStream, Status> {
        let films = self.settings().films(source)?.clone();
        Ok(Box::pin(iter(
            films.into_iter().map(|film| Ok(film.into())),
        )))
    }

    async fn lookup(&self, _: &str, references: &[String]) -> Result<Vec<Item>, Status> {
        let settings = self.settings();
        let films = settings.catalog.iter().filter(|film| {
            film.references
                .iter()
                .any(|reference| references.contains(reference))
        });
        Ok(films.cloned().map(Item::from).collect())
    }

    async fn complete_item(&self, source: &str, key: &str) -> Result<(), Status> {
        let mut settings = self.settings();
        let added = settings
            .catalog
            .iter()
            .position(|film| film.title.to_lowercase() == key);
        if let Some(index) = added {
            let film = settings.catalog.remove(index);
            settings.films(source)?.push(film);
        }
        let film = settings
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
    run_provider(|settings| Ok(Shelf(Mutex::new(settings)))).await
}
