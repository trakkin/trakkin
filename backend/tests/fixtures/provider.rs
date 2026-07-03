use std::process::ExitCode;

use serde::Deserialize;
use tokio_stream::iter;
use trakkin_provider_sdk::{Item, ItemStream, LibraryProvider, Status, async_trait, run_provider};

#[derive(Deserialize)]
struct Settings {
    films: Vec<String>,
}

#[async_trait]
impl LibraryProvider for Settings {
    async fn list_items(&self) -> Result<ItemStream, Status> {
        if self.films.is_empty() {
            return Err(Status::unauthenticated("sign in again"));
        }
        let items: Vec<_> = self
            .films
            .iter()
            .map(|title| {
                Ok(Item {
                    key: title.to_lowercase(),
                    title: title.clone(),
                    completed: true,
                    ..Default::default()
                })
            })
            .collect();
        Ok(Box::pin(iter(items)))
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    run_provider(|settings: Settings| Ok(settings)).await
}
