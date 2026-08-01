use std::{
    collections::{BTreeMap, VecDeque},
    process::ExitCode,
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use serde::Deserialize;
use trakkin_provider_sdk::{
    ConfigurationField, ConfigurationValue, ContentAddress, Failure, FailureKind, Item, ItemPage,
    LibraryProvider, ProviderControl, Source, async_trait, run_provider,
};

const PAGE_SIZE: usize = 2;

#[derive(Default, Deserialize)]
struct Contents {
    sources: BTreeMap<String, Vec<Title>>,
    // What the sources become after each listing.
    #[serde(default)]
    later: VecDeque<BTreeMap<String, Vec<Title>>>,
    #[serde(default)]
    catalog: Vec<Title>,
    // Milliseconds to wait halfway through each listing.
    #[serde(default)]
    busy: VecDeque<u64>,
    #[serde(default)]
    prefix: String,
}

#[derive(Default)]
struct Shelf(Mutex<Contents>);

#[derive(Clone, Deserialize)]
struct Title {
    title: String,
    #[serde(default)]
    references: Vec<String>,
    #[serde(default)]
    completed: bool,
    // Which episodes of each season have been watched.
    #[serde(default)]
    seasons: Vec<Vec<bool>>,
    #[serde(default)]
    read_only: bool,
}

impl Contents {
    fn titles(&mut self, source: &str) -> Result<&mut Vec<Title>, Failure> {
        self.sources
            .iter_mut()
            .find(|(name, _)| name.to_lowercase() == source)
            .map(|(_, titles)| titles)
            .ok_or_else(|| Failure::invalid("this library no longer exists"))
    }
}

impl Title {
    fn key(&self) -> String {
        self.title.to_lowercase()
    }

    fn item(&self) -> Item {
        Item {
            key: self.key(),
            title: self.title.clone(),
            addresses: self
                .references
                .iter()
                .map(ContentAddress::reference)
                .collect(),
            completed: self.completed,
            ..Default::default()
        }
    }

    fn items(&self) -> Vec<Item> {
        let mut items = vec![self.item()];
        for (season, episodes) in (1..).zip(&self.seasons) {
            let season_key = format!("{}-{season}", self.key());
            items.push(Item {
                key: season_key.clone(),
                parent: Some(self.key()),
                title: format!("Season {season}"),
                order: vec![season],
                ..Default::default()
            });
            items.extend((1..).zip(episodes).map(|(episode, &completed)| {
                let address = |reference| {
                    ContentAddress::selection(format!(
                        "{reference} :: episode(season={season}, episode={episode})"
                    ))
                };
                Item {
                    key: format!("{season_key}-{episode}"),
                    parent: Some(season_key.clone()),
                    title: format!("Episode {episode}"),
                    order: vec![episode],
                    addresses: self.references.iter().map(address).collect(),
                    completed,
                }
            }));
        }
        items
    }

    fn complete(&mut self, key: &str) -> bool {
        if self.key() == key {
            self.completed = true;
            return true;
        }
        let prefix = self.key();
        for (season, episodes) in (1..).zip(&mut self.seasons) {
            for (episode, completed) in (1..).zip(episodes) {
                if format!("{prefix}-{season}-{episode}") == key {
                    *completed = true;
                    return true;
                }
            }
        }
        false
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
        let titles = contents.titles(source)?;
        let items: Vec<Item> = titles.iter().flat_map(Title::items).collect();
        let end = items.len().min(start + PAGE_SIZE);
        if start > 0
            && let Some(delay) = contents.busy.pop_front()
        {
            return Err(Failure::new(FailureKind::RateLimited, "one moment")
                .with_retry_after(Duration::from_millis(delay)));
        }
        if end == items.len()
            && let Some(sources) = contents.later.pop_front()
        {
            contents.sources = sources;
        }
        Ok(ItemPage {
            items: items[start..end].to_vec(),
            cursor: (end < items.len()).then(|| end.to_string()),
        })
    }

    async fn lookup(&self, _: &str, references: &[String]) -> Result<Vec<Item>, Failure> {
        let contents = self.contents();
        let titles = contents.catalog.iter().filter(|title| {
            title
                .references
                .iter()
                .any(|reference| references.contains(reference))
        });
        Ok(titles.map(Title::item).collect())
    }

    async fn complete_item(&self, source: &str, key: &str) -> Result<(), Failure> {
        let mut contents = self.contents();
        let added = contents.catalog.iter().position(|title| title.key() == key);
        if let Some(index) = added {
            let title = contents.catalog.remove(index);
            contents.titles(source)?.push(title);
        }
        let titles = contents.titles(source)?;
        if titles
            .iter()
            .any(|title| title.read_only && title.key() == key)
        {
            return Err(Failure::unsupported());
        }
        if titles.iter_mut().any(|title| title.complete(key)) {
            Ok(())
        } else {
            Err(Failure::invalid("this title no longer exists"))
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    run_provider(Shelf::default()).await
}
