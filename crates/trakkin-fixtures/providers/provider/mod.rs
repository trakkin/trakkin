mod catalog;

use std::{collections::BTreeMap, fmt, io, sync::OnceLock, time::Duration};

use reqwest::{Client, StatusCode};
use trakkin_fixtures::{Entry, MAINTAINER, Page, Service, art};
use trakkin_provider_sdk::{
    Timestamp, async_trait,
    control::{self, ControlProvider},
    library::{
        CallbackRequest, CallbackResponse, EventPage, Failure, FailureKind, ItemPage, ItemResult,
        Items, Key, LibraryProvider, Match, Matches, Profile, Result, Signal, SignalStream, Write,
        WriteResult, Writes,
    },
    read_launch_request, serve_provider,
};

use crate::{SERVICE, VERSION};

const FOLLOW_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct Session {
    base: String,
    token: String,
}

#[derive(Clone)]
struct Adapter {
    http: Client,
    session: OnceLock<Session>,
}

impl Adapter {
    fn key(value: &str) -> Key {
        Key::new(crate::PROVIDER_ID, value)
    }

    fn account() -> control::Account {
        control::Account {
            key: Self::key("reader"),
            display_name: MAINTAINER.into(),
        }
    }

    fn check(&self, library: &Key) -> Result<()> {
        if library != &Self::key("library") {
            return Err(Failure::invalid("This demo library doesn't exist."));
        }
        self.session.get().ok_or_else(|| {
            Failure::new(FailureKind::Authentication, "Open the connection first.")
        })?;
        Ok(())
    }

    fn request(&self, session: &Session, operation: &str) -> reqwest::RequestBuilder {
        self.http
            .post(format!(
                "{}/services/{}/{operation}",
                session.base,
                SERVICE.slug()
            ))
            .bearer_auth(&session.token)
    }

    async fn post<T: serde::de::DeserializeOwned>(
        &self,
        operation: &str,
        body: impl serde::Serialize,
    ) -> Result<T> {
        let session = self.session.get().ok_or_else(Failure::unsupported)?;
        self.request(session, operation)
            .json(&body)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(unavailable)?
            .json()
            .await
            .map_err(unavailable)
    }

    async fn artwork(&self, id: u32, limit: u64) -> Option<control::Image> {
        let session = self.session.get()?;
        let response = self
            .http
            .get(format!("{}/artwork/{}/{id}", session.base, SERVICE.slug()))
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        let content_type = response
            .headers()
            .get("content-type")?
            .to_str()
            .ok()?
            .to_owned();
        let content = response.bytes().await.ok()?;
        (content.len() as u64 <= limit).then(|| control::Image {
            content: content.to_vec(),
            content_type,
        })
    }

    async fn write_one(&self, write: &Write) -> Result<WriteResult> {
        let session = self.session.get().ok_or_else(Failure::unsupported)?;
        let change = catalog::change(SERVICE, write)?;
        let uncertain = || {
            WriteResult::uncertain(
                write.item.clone(),
                Failure::new(
                    FailureKind::Unavailable,
                    "The demo service didn't confirm the write.",
                ),
            )
        };
        let Ok(response) = self.request(session, "write").json(&change).send().await else {
            return Ok(uncertain());
        };
        let status = response.status();
        if status == StatusCode::BAD_GATEWAY {
            return Ok(uncertain());
        }
        if status != StatusCode::CONFLICT && !status.is_success() {
            return Err(Failure::new(
                FailureKind::Unavailable,
                "The simulated write failed.",
            ));
        }
        let Ok(entry) = response.json::<Entry>().await else {
            return Ok(uncertain());
        };
        if entry.id != change.id {
            return Ok(uncertain());
        }
        let unchanged = entry.revision == change.expected;
        let item = catalog::item(SERVICE, entry);
        Ok(if status == StatusCode::CONFLICT {
            WriteResult::conflicted(item)
        } else if unchanged {
            WriteResult::unchanged(item)
        } else {
            WriteResult::applied(item)
        })
    }
}

#[async_trait]
impl ControlProvider for Adapter {
    const PROVIDER_ID: &'static str = crate::PROVIDER_ID;
    const PROVIDER_VERSION: &'static str = VERSION;

    async fn describe_connection(&self) -> Result<Vec<control::ConfigurationField>> {
        let field = |key, label, secret| control::ConfigurationField {
            required: true,
            secret,
            ..control::ConfigurationField::new(key, label, control::ConfigurationValueKind::Text)
        };
        Ok(vec![
            field("port", "Local demo services port", false),
            field("token", "Demo token", true),
        ])
    }

    async fn validate_connection(
        &self,
        config: control::ConnectionConfiguration,
    ) -> Result<Vec<control::FieldProblem>> {
        Ok(if credentials(&config).is_some() {
            Vec::new()
        } else {
            vec![control::FieldProblem {
                path: "port".into(),
                code: "demo_configuration".into(),
                message: "Enter the local demo service port and token.".into(),
            }]
        })
    }

    async fn open_connection(
        &self,
        config: control::ConnectionConfiguration,
    ) -> Result<control::OpenConnectionResult> {
        let session = credentials(&config).ok_or_else(|| {
            Failure::invalid("The port or the token of the demo service is missing.")
        })?;
        let response = self
            .request(&session, "open")
            .send()
            .await
            .map_err(unavailable)?;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(Failure::new(
                FailureKind::Authentication,
                "The demo token is invalid.",
            ));
        }
        response.error_for_status().map_err(unavailable)?;
        self.session
            .set(session)
            .map_err(|_| Failure::invalid("The connection is already open."))?;
        Ok(control::OpenConnectionResult {
            accounts: vec![Self::account()],
            icon: None,
        })
    }

    async fn discover_libraries(&self) -> Result<control::DiscoverLibrariesResult> {
        Ok(control::DiscoverLibrariesResult {
            libraries: vec![control::Library {
                key: Self::key("library"),
                account_key: Self::account().key,
                display_name: match SERVICE {
                    Service::TvTracker => "Anime",
                    Service::AnimeTracker => "Anime",
                    Service::MediaServer => "Movies and TV",
                    Service::BookTracker => "Manga",
                    Service::GameTracker => "Games",
                }
                .into(),
                kind: control::Term {
                    namespace: "dev.trakkin.media".into(),
                    name: SERVICE.kind().into(),
                },
                availability: control::LibraryAvailability::Available,
                icon: None,
            }],
        })
    }

    async fn read_image(&self, request: control::ReadImageRequest) -> Result<control::Image> {
        let control::ImageReference::ItemArtwork { key, .. } = request.image else {
            return Err(Failure::unsupported());
        };
        let (shape, seed) = key.split_once('/').ok_or_else(Failure::unsupported)?;
        let seed = seed.parse().map_err(|_| Failure::unsupported())?;
        let (width, height) = match shape {
            "poster" | "portrait" => (120, 180),
            "still" => (240, 135),
            _ => return Err(Failure::unsupported()),
        };
        if shape != "portrait"
            && let Some(image) = self.artwork(seed, request.maximum_bytes).await
        {
            return Ok(image);
        }
        Ok(control::Image {
            content: art::picture(seed, width, height).map_err(unavailable)?,
            content_type: "image/png".into(),
        })
    }
}

#[async_trait]
impl LibraryProvider for Adapter {
    async fn describe(&self, library: Key) -> Result<Profile> {
        self.check(&library)?;
        Ok(catalog::profile(SERVICE))
    }

    async fn list_items(
        &self,
        library: Key,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<ItemPage> {
        self.check(&library)?;
        let offset = cursor
            .as_deref()
            .unwrap_or("0")
            .parse::<u32>()
            .map_err(|_| Failure::invalid("The cursor is invalid."))?;
        let page: Page = self.post("list", (offset, limit)).await?;
        Ok(ItemPage {
            items: page
                .entries
                .into_iter()
                .map(|entry| catalog::item(SERVICE, entry))
                .collect(),
            cursor: page.next.map(|id| id.to_string()),
            complete: page.next.is_none(),
        })
    }

    async fn get_items(&self, library: Key, keys: Vec<String>) -> Result<Items> {
        self.check(&library)?;
        let rows: Vec<Option<Entry>> = self.post("read", &keys).await?;
        Ok(Items {
            items: keys
                .into_iter()
                .zip(rows)
                .map(|(key, entry)| {
                    let item = entry.map(|entry| catalog::item(SERVICE, entry));
                    ItemResult::outcome(key, Ok(item))
                })
                .collect(),
        })
    }

    async fn lookup(&self, library: Key, references: Vec<String>) -> Result<Matches> {
        self.check(&library)?;
        let ids = references
            .iter()
            .map(|reference| {
                SERVICE
                    .native_id(reference)
                    .map(|id| id.to_string())
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>();
        let rows: Vec<Option<Entry>> = self.post("read", ids).await?;
        Ok(Matches {
            matches: references
                .into_iter()
                .zip(rows)
                .map(|(reference, row)| {
                    let row = row.filter(|entry| entry.reference == reference);
                    Match::outcome(
                        reference,
                        Ok(row.into_iter().map(|r| catalog::item(SERVICE, r)).collect()),
                    )
                })
                .collect(),
        })
    }

    async fn list_events(
        &self,
        library: Key,
        cursor: Option<String>,
        limit: u32,
        since: Option<Timestamp>,
        replay_cursor: Option<String>,
    ) -> Result<EventPage> {
        self.check(&library)?;
        if replay_cursor.is_some() {
            return Err(Failure::unsupported());
        }
        catalog::history(SERVICE, cursor.as_deref(), limit, since)
    }

    async fn write(&self, library: Key, writes: Vec<Write>) -> Result<Writes> {
        self.check(&library)?;
        let mut results = Vec::new();
        for write in writes {
            results.push(
                self.write_one(&write)
                    .await
                    .unwrap_or_else(|failure| WriteResult::rejected(write.item, failure)),
            );
        }
        Ok(Writes { results })
    }

    async fn follow(&self, library: Key, _: Option<String>) -> Result<SignalStream> {
        self.check(&library)?;
        if catalog::profile(SERVICE).follow.is_none() {
            return Err(Failure::unsupported());
        }
        Ok(Box::pin(futures_util::stream::try_unfold(
            (self.clone(), None),
            |(adapter, mut known): (Self, Option<BTreeMap<u32, u64>>)| async move {
                loop {
                    if known.is_some() {
                        tokio::time::sleep(FOLLOW_INTERVAL).await;
                    }
                    let page: Page = adapter.post("list", (0, 500)).await?;
                    let revisions = page
                        .entries
                        .into_iter()
                        .map(|entry| (entry.id, entry.revision))
                        .collect::<BTreeMap<_, _>>();
                    let previous = known.replace(revisions.clone());
                    let items = revisions
                        .into_iter()
                        .filter(|(id, revision)| {
                            previous
                                .as_ref()
                                .is_some_and(|previous| previous.get(id) != Some(revision))
                        })
                        .map(|(id, _)| id.to_string())
                        .collect::<Vec<_>>();
                    if previous.is_none() || !items.is_empty() {
                        let signal = Signal {
                            library: Some(Self::key("library")),
                            rescan: previous.is_none(),
                            items,
                            ..Default::default()
                        };
                        return Ok(Some((signal, (adapter, known))));
                    }
                }
            },
        )))
    }

    async fn callback(&self, request: CallbackRequest) -> Result<CallbackResponse> {
        let ids: Vec<String> = serde_json::from_slice(&request.body)
            .map_err(|_| Failure::invalid("The callback must carry a JSON array of item IDs."))?;
        Ok(CallbackResponse {
            status: 204,
            signals: vec![Signal {
                library: Some(Self::key("library")),
                rescan: ids.is_empty(),
                items: ids,
                ..Default::default()
            }],
            ..Default::default()
        })
    }
}

#[tokio::main(flavor = "current_thread")]
pub async fn serve() -> anyhow::Result<()> {
    let launch = read_launch_request(io::stdin().lock())?;
    let adapter = Adapter {
        http: Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()?,
        session: OnceLock::new(),
    };
    serve_provider(&launch, adapter, io::stdout()).await?;
    Ok(())
}

fn unavailable(_: impl fmt::Display) -> Failure {
    Failure::new(
        FailureKind::Unavailable,
        "The simulated service is offline.",
    )
}

fn credentials(config: &control::ConnectionConfiguration) -> Option<Session> {
    let port = config.settings.iter().find(|s| s.key == "port")?;
    let control::ScalarValue::Text(port) = &port.value else {
        return None;
    };
    let port = port.parse::<u16>().ok().filter(|&v| v > 0)?;
    let secret = config
        .credentials
        .current()
        .values
        .into_iter()
        .find(|s| s.key == "token" && !s.value.is_empty())?;
    let token = String::from_utf8(secret.value).ok()?;
    Some(Session {
        base: format!("http://127.0.0.1:{port}"),
        token,
    })
}
