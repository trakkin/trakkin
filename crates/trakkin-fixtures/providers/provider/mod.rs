mod art;
mod catalog;

use std::{io, sync::OnceLock, time::Duration};

use reqwest::{Client, StatusCode};
use trakkin_fixtures::{Entry, MAINTAINER, Page, Service};
use trakkin_provider_sdk::{
    control::{ProviderControl, async_trait, model as control},
    library::*,
    read_launch_request, serve_provider,
};

use crate::{SERVICE, VERSION};

struct Session {
    base: String,
    token: String,
}

struct Adapter {
    http: Client,
    session: OnceLock<Session>,
}

fn unavailable(_: impl std::fmt::Display) -> Failure {
    Failure::new(FailureKind::Unavailable, "The simulated service is offline")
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

impl Adapter {
    fn key(value: &str) -> Key {
        Key::new(SERVICE.id(), value)
    }

    fn account() -> control::AccountSnapshot {
        control::AccountSnapshot {
            key: Self::key("reader"),
            display_name: MAINTAINER.into(),
        }
    }

    fn check(&self, source: &Key) -> Result<()> {
        if source != &Self::key("library") {
            return Err(Failure::invalid("Unknown demo library"));
        }
        self.session.get().ok_or_else(|| {
            Failure::new(FailureKind::Authentication, "Open the connection first")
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
                "Simulated write failed",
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
impl ProviderControl for Adapter {
    const PROVIDER_ID: &'static str = SERVICE.id();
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
            vec![]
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
        let session = credentials(&config)
            .ok_or_else(|| Failure::invalid("Missing local service credentials"))?;
        let response = self
            .request(&session, "open")
            .send()
            .await
            .map_err(unavailable)?;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(Failure::new(
                FailureKind::Authentication,
                "Invalid demo token",
            ));
        }
        response.error_for_status().map_err(unavailable)?;
        self.session
            .set(session)
            .map_err(|_| Failure::invalid("Already open"))?;
        Ok(control::OpenConnectionResult {
            accounts: vec![Self::account()],
            artwork: vec![],
        })
    }

    async fn discover_sources(&self) -> Result<control::DiscoverSourcesResult> {
        Ok(control::DiscoverSourcesResult {
            sources: vec![control::SourceSnapshot {
                key: Self::key("library"),
                account_key: Self::account().key,
                display_name: match SERVICE {
                    Service::TvTracker => "Watchlist",
                    Service::AnimeTracker => "Anime List",
                    Service::MediaServer => "TV Shows",
                    Service::BookTracker => "Reading List",
                    Service::GameTracker => "Games",
                }
                .into(),
                kind: control::Term {
                    namespace: "demo".into(),
                    name: SERVICE.kind().into(),
                },
                availability: control::SourceAvailability::Available,
                capabilities: control::SourceCapabilities {
                    assets: Some(control::AssetCapability {
                        maximum_bytes: 128 * 1024,
                        content_types: vec!["image/png".into()],
                    }),
                },
                artwork: vec![],
            }],
        })
    }

    async fn read_asset(
        &self,
        request: control::ReadAssetRequest,
    ) -> Result<control::ReadAssetResult> {
        let seed = request
            .asset_key
            .value
            .parse()
            .map_err(|_| Failure::unsupported())?;
        let content = art::poster(seed).map_err(unavailable)?;
        if content.len() as u64 > request.maximum_bytes {
            return Err(Failure::unsupported());
        }
        Ok(control::ReadAssetResult {
            content,
            content_type: "image/png".into(),
            cache_control: "private, max-age=86400".into(),
        })
    }
}

#[async_trait]
impl LibraryProvider for Adapter {
    async fn describe(&self, source: Key) -> Result<Profile> {
        self.check(&source)?;
        Ok(catalog::profile(SERVICE))
    }

    async fn list_items(
        &self,
        source: Key,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<ItemPage> {
        self.check(&source)?;
        let offset = cursor
            .as_deref()
            .unwrap_or("0")
            .parse::<u32>()
            .map_err(|_| Failure::invalid("Invalid cursor"))?;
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

    async fn get_items(&self, source: Key, keys: Vec<String>) -> Result<Items> {
        self.check(&source)?;
        let rows: Vec<Option<Entry>> = self.post("read", &keys).await?;
        Ok(Items {
            items: keys
                .into_iter()
                .zip(rows)
                .map(|(key, entry)| match entry {
                    Some(entry) => ItemResult::found(catalog::item(SERVICE, entry)),
                    None => ItemResult::absent(key),
                })
                .collect(),
        })
    }

    async fn lookup(&self, source: Key, refs: Vec<String>) -> Result<Matches> {
        self.check(&source)?;
        let prefix = format!("{}://{}/", SERVICE.id(), SERVICE.kind());
        let ids = refs
            .iter()
            .map(|s| s.strip_prefix(&prefix).unwrap_or(""))
            .collect::<Vec<_>>();
        let rows: Vec<Option<Entry>> = self.post("read", ids).await?;
        Ok(Matches {
            matches: refs
                .into_iter()
                .zip(rows)
                .map(|(reference, row)| {
                    Match::outcome(
                        reference,
                        Ok(row.into_iter().map(|r| catalog::item(SERVICE, r)).collect()),
                    )
                })
                .collect(),
        })
    }

    async fn write(&self, source: Key, writes: Vec<Write>) -> Result<Writes> {
        self.check(&source)?;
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

    async fn list_events(
        &self,
        source: Key,
        cursor: Option<String>,
        limit: u32,
        since: Option<trakkin_provider_sdk::Timestamp>,
        replay_cursor: Option<String>,
    ) -> Result<EventPage> {
        self.check(&source)?;
        if replay_cursor.is_some() {
            return Err(Failure::unsupported());
        }
        catalog::history(SERVICE, cursor.as_deref(), limit, since)
    }

    async fn callback(&self, request: CallbackRequest) -> Result<CallbackResponse> {
        let ids: Vec<String> = serde_json::from_slice(&request.body)
            .map_err(|_| Failure::invalid("Expected a JSON array of item IDs"))?;
        Ok(CallbackResponse {
            status: 204,
            signals: vec![Signal {
                source: Some(Self::key("library")),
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

#[test]
fn history_pages_filter_before_limiting_and_resume_at_the_next_event() {
    let since = Some(trakkin_provider_sdk::Timestamp {
        seconds: 1_735_689_600 + 3 * 86_400,
        nanos: 1,
    });
    let first = catalog::history(SERVICE, None, 2, since).unwrap();
    assert_eq!(first.events.len(), 2);
    assert_eq!(first.events[0].item.as_deref(), Some("4"));
    assert_eq!(first.events[1].item.as_deref(), Some("5"));
    let last = catalog::history(SERVICE, first.cursor.as_deref(), 2, since).unwrap();
    assert_eq!(last.events.len(), 1);
    assert_eq!(last.events[0].item.as_deref(), Some("6"));
    assert!(last.cursor.is_none());
    assert!(catalog::history(SERVICE, Some("not a cursor"), 1, None).is_err());
}
