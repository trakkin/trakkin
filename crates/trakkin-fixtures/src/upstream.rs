use std::{fs, path::PathBuf};

use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::post,
};
use serde::{Deserialize, Serialize};

use crate::{
    Change, ChangeKind, Entry, Page, Scenario, Service, Universe,
    sandbox::{read, save},
};

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Fault {
    Offline,
    Read,
    Scan,
    Write,
    LostReply,
}

#[derive(Clone)]
pub struct Library {
    world: Universe,
    token: String,
    directory: PathBuf,
}

impl Library {
    pub fn open(directory: PathBuf, world: Universe, token: String) -> Result<Self> {
        fs::create_dir_all(&directory)?;
        Ok(Self {
            directory,
            world,
            token,
        })
    }

    pub fn apply_scenario(&self) -> Result<()> {
        if self.world.has(Scenario::Stale) {
            self.advance(Service::AnimeTracker, 1)?;
        }
        if self.world.has(Scenario::Recovery) {
            self.fault(Service::AnimeTracker, Some(Fault::LostReply))?;
        }
        if self.world.has(Scenario::Offline) {
            self.fault(Service::TvTracker, Some(Fault::Offline))?;
        }
        Ok(())
    }

    pub fn router(&self) -> Router {
        let token = format!("Bearer {}", self.token);
        Router::new()
            .route("/services/{service}/open", post(open))
            .route("/services/{service}/list", post(list))
            .route("/services/{service}/read", post(items))
            .route("/services/{service}/write", post(write))
            .route_layer(middleware::from_fn(
                move |headers: HeaderMap, request: axum::extract::Request, next: Next| {
                    let authorized = headers
                        .get("authorization")
                        .is_some_and(|h| h == token.as_str());
                    async move {
                        if authorized {
                            next.run(request).await
                        } else {
                            StatusCode::UNAUTHORIZED.into_response()
                        }
                    }
                },
            ))
            .with_state(self.clone())
    }

    fn file(&self, service: Service, id: u32) -> PathBuf {
        self.directory.join(format!("{}-{id}.json", service.slug()))
    }

    pub fn fault(&self, service: Service, value: Option<Fault>) -> Result<()> {
        let _lock = self.lock()?;
        save(&self.directory.join(service.slug()), &value)
    }

    fn check(&self, service: Service, operation: Fault) -> Result<Option<Fault>, StatusCode> {
        let path = self.directory.join(service.slug());
        let fault: Option<Fault> = if path.exists() {
            read(&path).map_err(internal)?
        } else {
            None
        };
        if fault == Some(Fault::Offline) || fault == Some(operation) {
            return Err(StatusCode::SERVICE_UNAVAILABLE);
        }
        Ok(fault)
    }

    fn entry(&self, service: Service, id: u32) -> Result<Option<Entry>> {
        let path = self.file(service, id);
        if path.try_exists()? {
            Ok(Some(read(&path)?))
        } else {
            Ok(self.world.entry(service, id))
        }
    }

    fn additions(&self, service: Service) -> Result<Vec<u32>> {
        let prefix = format!("{}-", service.slug());
        let mut ids = Vec::new();
        for file in fs::read_dir(&self.directory)? {
            let name = file?.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|name| name.strip_prefix(&prefix))
                .and_then(|key| key.strip_suffix(".json"))
                .and_then(|key| key.parse::<u32>().ok())
            else {
                continue;
            };
            if id > self.world.tracked() && !self.world.is_split_part(service, id) {
                ids.push(id);
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    fn page(&self, service: Service, offset: u32, limit: u32) -> Result<Page> {
        let initial = self.world.length(service);
        let end = offset.saturating_add(limit);
        let additions = if end >= initial && service != Service::MediaServer {
            self.additions(service)?
        } else {
            Vec::new()
        };
        let next = (end < initial + additions.len() as u32).then_some(end);
        let ids = (offset..initial)
            .map(|index| self.world.item_id(service, index))
            .chain(
                additions
                    .into_iter()
                    .skip(offset.saturating_sub(initial) as usize),
            );
        let mut entries = Vec::new();
        for id in ids.take(limit as usize) {
            if let Some(entry) = self.entry(service, id)?
                && entry.tracked
            {
                entries.push(entry);
            }
        }
        Ok(Page { entries, next })
    }

    pub fn lock(&self) -> Result<fs::File> {
        let lock = fs::File::open(&self.directory)?;
        lock.lock()?;
        Ok(lock)
    }

    pub fn advance(&self, service: Service, id: u32) -> Result<Entry> {
        let _lock = self.lock()?;
        let mut entry = self.entry(service, id)?.context("Unknown item")?;
        ensure!(
            service != Service::MediaServer || id != 1,
            "Choose an episode, not the series"
        );
        ensure!(
            entry.tracked,
            "Add this item to the library before advancing it"
        );
        ensure!(
            entry.progress < entry.total,
            "This item is already complete"
        );
        entry.progress = (entry.progress + entry.scale).min(entry.total);
        entry.revision += 1;
        save(&self.file(service, id), &entry)?;
        Ok(entry)
    }
}

fn internal(error: anyhow::Error) -> StatusCode {
    eprintln!("{error:#}");
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn open(
    State(library): State<Library>,
    Path(service): Path<Service>,
) -> Result<StatusCode, StatusCode> {
    library.check(service, Fault::Offline)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn list(
    State(library): State<Library>,
    Path(service): Path<Service>,
    Json((offset, limit)): Json<(u32, u32)>,
) -> Result<Json<Page>, StatusCode> {
    library.check(service, Fault::Scan)?;
    if !(1..=500).contains(&limit) {
        return Err(StatusCode::BAD_REQUEST);
    }
    library
        .page(service, offset, limit)
        .map(Json)
        .map_err(internal)
}

async fn items(
    State(library): State<Library>,
    Path(service): Path<Service>,
    Json(keys): Json<Vec<String>>,
) -> Result<Json<Vec<Option<Entry>>>, StatusCode> {
    library.check(service, Fault::Read)?;
    if keys.len() > 500 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let mut entries = Vec::with_capacity(keys.len());
    for key in keys {
        entries.push(
            library
                .entry(service, key.parse().unwrap_or(0))
                .map_err(internal)?,
        );
    }
    Ok(Json(entries))
}

async fn write(
    State(library): State<Library>,
    Path(service): Path<Service>,
    Json(change): Json<Change>,
) -> Result<Response, StatusCode> {
    let _lock = library.lock().map_err(internal)?;
    let fault = library.check(service, Fault::Write)?;
    let mut entry = library
        .entry(service, change.id)
        .map_err(internal)?
        .ok_or(StatusCode::NOT_FOUND)?;
    let expects_tracked = change.kind != ChangeKind::Create;
    if entry.revision != change.expected || entry.tracked != expects_tracked {
        return Ok((StatusCode::CONFLICT, Json(entry)).into_response());
    }
    if service == Service::MediaServer
        || change.progress.is_some_and(|v| v > entry.total)
        || change.rating.is_some_and(|v| v > service.rating_max())
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    if change.kind == ChangeKind::Remove {
        entry.tracked = false;
        entry.progress = 0;
        entry.status = "active".into();
        entry.passes = 0;
        entry.rating = None;
        entry.listed = false;
        entry.note.clear();
    } else {
        let previous = entry.clone();
        entry.tracked = true;
        entry.progress = change.progress.unwrap_or(entry.progress);
        entry.status = change.status.unwrap_or(entry.status);
        entry.passes = change.passes.unwrap_or(entry.passes);
        if change.clear_rating || change.rating.is_some() {
            entry.rating = change.rating;
        }
        entry.listed = change.listed.unwrap_or(entry.listed);
        entry.note = change.note.unwrap_or(entry.note);
        if entry == previous {
            return Ok(Json(entry).into_response());
        }
    }
    entry.revision += 1;
    save(&library.file(service, entry.id), &entry).map_err(internal)?;
    if fault == Some(Fault::LostReply) {
        return Err(StatusCode::BAD_GATEWAY);
    }
    Ok(Json(entry).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, Size};

    #[tokio::test]
    async fn rescans_include_new_entries_beyond_the_initial_page_and_split_part() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let world = Options {
            size: Some(Size::Tiny),
            ..Default::default()
        }
        .universe(None)?;
        let service = Service::AnimeTracker;
        let library = Library::open(directory.path().into(), world, "fixture".into())?;
        for id in [crate::SECOND_PART, 13, 10, 4] {
            let entry = library.entry(service, id)?.unwrap();
            let response = write(
                State(library.clone()),
                Path(service),
                Json(Change {
                    id,
                    kind: if entry.tracked {
                        ChangeKind::Update
                    } else {
                        ChangeKind::Create
                    },
                    progress: Some(6),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
        }
        let reopened = Library::open(directory.path().into(), library.world, "fixture".into())?;
        let mut offset = 0;
        let mut ids = Vec::new();
        loop {
            let page = reopened.page(service, offset, 3)?;
            assert!(page.entries.len() <= 3);
            ids.extend(page.entries.into_iter().map(|entry| entry.id));
            let Some(next) = page.next else { break };
            assert!(next > offset);
            offset = next;
        }
        assert_eq!(ids, [1, 2, 3, 4, 5, 6, 7, 8, crate::SECOND_PART, 10, 13]);
        Ok(())
    }

    #[tokio::test]
    async fn removal_requires_a_current_revision_and_allows_recreation() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let world = Options::default().universe(None)?;
        let library = Library::open(directory.path().into(), world, "fixture".into())?;
        let service = Service::TvTracker;
        let id = 3;
        let apply = |kind, expected, progress| {
            write(
                State(library.clone()),
                Path(service),
                Json(Change {
                    id,
                    kind,
                    expected,
                    progress,
                    ..Default::default()
                }),
            )
        };
        let original = library.entry(service, id)?.unwrap();
        assert!(original.tracked && original.listed && !original.note.is_empty());
        let unchanged = apply(ChangeKind::Update, 0, Some(original.progress))
            .await
            .unwrap();
        assert_eq!(unchanged.status(), StatusCode::OK);
        assert_eq!(library.entry(service, id)?.unwrap(), original);

        let removed = apply(ChangeKind::Remove, 0, None).await.unwrap();
        assert_eq!(removed.status(), StatusCode::OK);
        let saved = library.entry(service, id)?.unwrap();
        assert!(!saved.tracked && !saved.listed && saved.note.is_empty());
        assert_eq!((saved.revision, saved.progress, saved.rating), (1, 0, None));
        assert!(
            !library
                .page(service, 0, 10)?
                .entries
                .iter()
                .any(|e| e.id == id)
        );

        let created = apply(ChangeKind::Create, 1, Some(2)).await.unwrap();
        assert_eq!(created.status(), StatusCode::OK);
        let stale = apply(ChangeKind::Remove, 0, None).await.unwrap();
        assert_eq!(stale.status(), StatusCode::CONFLICT);
        let current = library.entry(service, id)?.unwrap();
        assert!(current.tracked);
        assert_eq!((current.revision, current.progress), (2, 2));
        Ok(())
    }

    #[tokio::test]
    async fn lost_creation_reply_preserves_one_entry_across_retries() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let world = Options {
            size: Some(Size::Tiny),
            scenario: vec![Scenario::Missing, Scenario::Recovery],
            ..Default::default()
        }
        .universe(None)?;
        let library = Library::open(directory.path().into(), world, "fixture".into())?;
        library.apply_scenario()?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let service = Service::AnimeTracker;
        let base = format!(
            "http://{}/services/{}",
            listener.local_addr()?,
            service.slug()
        );
        let router = library.router();
        let server = tokio::spawn(async move { axum::serve(listener, router).await });
        let client = reqwest::Client::builder().no_proxy().build()?;
        let post = |op: &str| client.post(format!("{base}/{op}")).bearer_auth("fixture");
        let create = Change {
            id: 4,
            kind: ChangeKind::Create,
            progress: Some(7),
            ..Default::default()
        };
        let response = post("write").json(&create).send().await?;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        library.fault(service, None)?;
        let retry = post("write").json(&create).send().await?;
        assert_eq!(retry.status(), StatusCode::CONFLICT);
        let page: Page = post("list")
            .json(&(0, 50))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        let mut matches = page.entries.iter().filter(|item| item.id == 4);
        let item = matches.next().unwrap();
        assert_eq!((item.progress, item.revision), (7, 1));
        assert!(matches.next().is_none());
        server.abort();
        Ok(())
    }
}
