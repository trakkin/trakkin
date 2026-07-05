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
        let items = films.into_iter().map(|film| {
            Ok(Item {
                key: film.title.to_lowercase(),
                title: film.title,
                references: film.references,
                completed: film.completed,
            })
        });
        Ok(Box::pin(iter(items)))
    }

    async fn complete_item(&self, source: &str, key: &str) -> Result<(), Status> {
        let mut settings = self.settings();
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
