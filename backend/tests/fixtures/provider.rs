use std::{collections::BTreeMap, process::ExitCode};

use serde::Deserialize;
use tokio_stream::iter;
use trakkin_provider_sdk::{
    Item, ItemStream, LibraryProvider, Source, Status, async_trait, run_provider,
};

#[derive(Deserialize)]
struct Settings {
    sources: BTreeMap<String, Vec<Film>>,
}

#[derive(Clone, Deserialize)]
struct Film {
    title: String,
    #[serde(default)]
    references: Vec<String>,
    #[serde(default)]
    completed: bool,
}

#[async_trait]
impl LibraryProvider for Settings {
    async fn list_sources(&self) -> Result<Vec<Source>, Status> {
        if self.sources.is_empty() {
            return Err(Status::unauthenticated("sign in again"));
        }
        let sources = self.sources.keys().map(|name| Source {
            key: name.to_lowercase(),
            name: name.clone(),
        });
        Ok(sources.collect())
    }

    async fn list_items(&self, source: &str) -> Result<ItemStream, Status> {
        let (_, films) = self
            .sources
            .iter()
            .find(|(name, _)| name.to_lowercase() == source)
            .ok_or_else(|| Status::not_found("this library no longer exists"))?;
        let items = films.clone().into_iter().map(|film| {
            Ok(Item {
                key: film.title.to_lowercase(),
                title: film.title,
                references: film.references,
                completed: film.completed,
            })
        });
        Ok(Box::pin(iter(items)))
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    run_provider(|settings: Settings| Ok(settings)).await
}
