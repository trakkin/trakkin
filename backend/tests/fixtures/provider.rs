use std::{
    collections::{BTreeMap, VecDeque},
    process::ExitCode,
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use serde::Deserialize;
use trakkin_provider_sdk::{
    ConfigurationField, ConfigurationValue, Failure, FailureKind, Item, ItemPage, LibraryProvider,
    ProviderControl, Source, async_trait, run_provider,
};

const PAGE_SIZE: usize = 2;

#[derive(Default, Deserialize)]
struct Contents {
    sources: BTreeMap<String, Vec<Film>>,
    // What the sources become after each listing.
    #[serde(default)]
    later: VecDeque<BTreeMap<String, Vec<Film>>>,
    #[serde(default)]
    catalog: Vec<Film>,
    // Milliseconds to wait halfway through each listing.
    #[serde(default)]
    busy: VecDeque<u64>,
    #[serde(default)]
    prefix: String,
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
    fn films(&mut self, source: &str) -> Result<&mut Vec<Film>, Failure> {
        self.sources
            .iter_mut()
            .find(|(name, _)| name.to_lowercase() == source)
            .map(|(_, films)| films)
            .ok_or_else(|| Failure::invalid("this library no longer exists"))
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
    async fn describe_connection(&self) -> Result<Vec<ConfigurationField>, Failure> {
        Ok(vec![
            ConfigurationField {
                key: "contents".to_owned(),
                display_name: "Contents".to_owned(),
                required: true,
                secret: true,
                ..Default::default()
            },
            ConfigurationField {
                key: "prefix".to_owned(),
                display_name: "Library prefix".to_owned(),
                ..Default::default()
            },
        ])
    }

    async fn open_connection(&self, settings: Vec<ConfigurationValue>) -> Result<(), Failure> {
        let contents = settings
            .iter()
            .find(|setting| setting.key == "contents")
            .ok_or_else(|| Failure::invalid("contents are required"))?;
        let mut contents: Contents = toml::from_str(&contents.value).map_err(|error| {
            Failure::invalid("the contents are not valid").with_field_problem(
                "contents",
                "invalid",
                error.message(),
            )
        })?;
        if contents.sources.is_empty() {
            return Err(Failure::new(FailureKind::Authentication, "sign in again"));
        }
        let prefix = settings.iter().find(|setting| setting.key == "prefix");
        contents.prefix = prefix.map_or_else(String::new, |setting| setting.value.clone());
        *self.contents() = contents;
        Ok(())
    }

    async fn discover_sources(&self) -> Result<Vec<Source>, Failure> {
        let contents = self.contents();
        let sources = contents.sources.keys().map(|name| Source {
            key: name.to_lowercase(),
            display_name: format!("{}{name}", contents.prefix),
        });
        Ok(sources.collect())
    }
}

#[async_trait]
impl LibraryProvider for Shelf {
    async fn list_items(&self, source: &str, cursor: Option<String>) -> Result<ItemPage, Failure> {
        let mut contents = self.contents();
        let start = cursor.map_or(0, |cursor| cursor.parse().unwrap());
        let films = contents.films(source)?.clone();
        let end = films.len().min(start + PAGE_SIZE);
        if start > 0
            && let Some(delay) = contents.busy.pop_front()
        {
            return Err(Failure::new(FailureKind::RateLimited, "one moment")
                .with_retry_after(Duration::from_millis(delay)));
        }
        if end == films.len()
            && let Some(sources) = contents.later.pop_front()
        {
            contents.sources = sources;
        }
        Ok(ItemPage {
            items: films[start..end].iter().cloned().map(Item::from).collect(),
            cursor: (end < films.len()).then(|| end.to_string()),
        })
    }

    async fn lookup(&self, _: &str, references: &[String]) -> Result<Vec<Item>, Failure> {
        let contents = self.contents();
        let films = contents.catalog.iter().filter(|film| {
            film.references
                .iter()
                .any(|reference| references.contains(reference))
        });
        Ok(films.cloned().map(Item::from).collect())
    }

    async fn complete_item(&self, source: &str, key: &str) -> Result<(), Failure> {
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
            .ok_or_else(|| Failure::invalid("this film no longer exists"))?;
        if film.read_only {
            return Err(Failure::unsupported());
        }
        film.completed = true;
        Ok(())
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    run_provider(Shelf::default()).await
}
