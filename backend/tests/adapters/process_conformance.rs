#[cfg(feature = "embedded-database")]
#[path = "process_conformance/authentication.rs"]
mod authentication;

use std::{io, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use trakkin_provider_sdk::{
    control::{self, ControlResult, ProviderControl, model},
    library, read_launch_request, serve_provider,
    testing::Provider,
};

const PROVIDER: &str = "dev.trakkin.process-test";
const FIXTURE_EXECUTABLE: &str = "provider-process-fixture";

struct Fixture {
    validation_disabled: bool,
    candidate: bool,
    credentials: std::sync::OnceLock<model::Credentials>,
}

async fn race_refresh(credentials: model::Credentials, observer: bool) {
    let mut socket = tokio::net::UnixStream::connect("refresh-race")
        .await
        .unwrap();
    let saved = credentials
        .refresh_with(1, |snapshot| {
            assert_eq!(snapshot.revision, 1);
            async {
                socket.write_all(&[1]).await.unwrap();
                socket.read_u8().await.unwrap();
                Ok::<_, library::Failure>(vec![model::SecretPatch::Set {
                    key: "credential".into(),
                    value: b"refreshed".to_vec(),
                }])
            }
        })
        .await
        .unwrap();
    assert_eq!(saved.revision, 2);
    assert_eq!(saved.values[0].value, b"refreshed");
    socket.write_all(&[2]).await.unwrap();
    if observer {
        while credentials.current().revision == 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let pushed = credentials.current();
        assert_eq!(pushed.revision, 3);
        assert_eq!(pushed.values[0].value, b"refreshed");
        socket.write_all(&[3]).await.unwrap();
    }
}

fn rate_limit() -> library::Failure {
    let mut failure = library::Failure::coded(
        library::FailureKind::RateLimited,
        "fixture_budget",
        "The fixture request budget is exhausted",
    )
    .with_retry_after(Duration::new(4, 123));
    failure
        .field_problems
        .push(trakkin_provider_sdk::common::FieldProblem {
            path: "source".into(),
            code: "slow_down".into(),
            message: "This library is temporarily rate limited".into(),
        });
    failure
}

#[tonic::async_trait]
impl library::LibraryProvider for Fixture {
    async fn describe(&self, _: library::Key) -> library::Result<library::Profile> {
        Err(rate_limit())
    }

    async fn list_items(
        &self,
        source: library::Key,
        cursor: Option<String>,
        _: u32,
    ) -> library::Result<library::ItemPage> {
        if source != library::Key::new("fixture", "library") {
            return Err(library::Failure::invalid("unexpected source"));
        }
        let credentials = self.credentials.get().unwrap();
        if cursor.as_deref() == Some("race") {
            race_refresh(credentials.clone(), false).await;
        } else if cursor.as_deref() == Some("refresh") {
            credentials
                .refresh_with(credentials.current().revision, |_| async {
                    Ok::<_, library::Failure>(vec![model::SecretPatch::Set {
                        key: "credential".into(),
                        value: b"refreshed".to_vec(),
                    }])
                })
                .await?;
        } else if cursor.as_deref() == Some("verify") {
            let current = credentials.current();
            assert_eq!(current.values[0].value, b"refreshed");
        }
        Ok(library::ItemPage {
            items: vec![library::Item {
                key: "book/1".into(),
                capability_profile: "book".into(),
                title: "Fixture book".into(),
                addresses: vec![trakkin_provider_sdk::library::ContentAddress::reference(
                    "bindery.example://Shelf / Opaque edition",
                )],
                ..Default::default()
            }],
            cursor: None,
            complete: true,
        })
    }
}

#[control::async_trait]
impl ProviderControl for Fixture {
    const PROVIDER_ID: &'static str = PROVIDER;
    const PROVIDER_VERSION: &'static str = env!("CARGO_PKG_VERSION");

    async fn validate_connection(
        &self,
        configuration: model::ConnectionConfiguration,
    ) -> ControlResult<Vec<model::FieldProblem>> {
        if self.candidate {
            assert!(!configuration.credentials.current().values.is_empty());
            candidate_boundary("validated").await;
        }
        if self.validation_disabled {
            return Err(library::Failure::invalid("fresh validation is unavailable"));
        }
        Ok(Vec::new())
    }

    async fn start_authentication(
        &self,
        request: model::StartAuthenticationRequest,
    ) -> ControlResult<model::AuthenticationProgress> {
        if request.method == "race" {
            tokio::spawn(race_refresh(request.credentials, true));
        }
        Ok(waiting_authentication())
    }

    async fn continue_authentication(
        &self,
        request: model::ContinueAuthenticationRequest,
    ) -> ControlResult<model::AuthenticationProgress> {
        let progress = waiting_authentication();
        if request.authentication_id != progress.authentication_id {
            return Err(library::Failure::invalid("wrong authentication process"));
        }
        match request.values.first().map(|value| value.key.as_str()) {
            Some("reject") => Err(rate_limit()),
            Some("complete") => {
                request
                    .credentials
                    .update(vec![model::SecretPatch::Set {
                        key: "credential".into(),
                        value: b"replacement".to_vec(),
                    }])
                    .await?;
                Ok(model::AuthenticationProgress {
                    authentication_id: progress.authentication_id,
                    state: model::AuthenticationState::Completed { accounts: vec![] },
                })
            }
            Some("interrupt") => {
                tokio::net::UnixStream::connect("authentication-dispatched")
                    .await
                    .unwrap();
                std::future::pending().await
            }
            _ => Ok(progress),
        }
    }

    async fn cancel_authentication(
        &self,
        model::CancelAuthenticationRequest {
            authentication_id, ..
        }: model::CancelAuthenticationRequest,
    ) -> ControlResult<()> {
        if authentication_id != waiting_authentication().authentication_id {
            return Err(library::Failure::invalid("wrong authentication process"));
        }
        Ok(())
    }

    async fn open_connection(
        &self,
        config: model::ConnectionConfiguration,
    ) -> ControlResult<model::OpenConnectionResult> {
        self.credentials.set(config.credentials).unwrap();
        if self.candidate {
            self.credentials
                .get()
                .unwrap()
                .update(vec![model::SecretPatch::Set {
                    key: "credential".into(),
                    value: b"candidate".to_vec(),
                }])
                .await?;
            candidate_boundary("opened").await;
        }
        Ok(model::OpenConnectionResult {
            accounts: vec![model::AccountSnapshot {
                key: model::Key::new("fixture", "account"),
                display_name: "Account".into(),
            }],
            artwork: Vec::new(),
        })
    }

    async fn discover_sources(&self) -> ControlResult<model::DiscoverSourcesResult> {
        Ok(model::DiscoverSourcesResult {
            sources: vec![model::SourceSnapshot {
                key: model::Key::new("fixture", "library"),
                account_key: model::Key::new("fixture", "account"),
                display_name: "Library".into(),
                kind: model::Term {
                    namespace: "fixture".into(),
                    name: "library".into(),
                },
                availability: model::SourceAvailability::Available,
                capabilities: model::SourceCapabilities::default(),
                artwork: Vec::new(),
            }],
        })
    }

    async fn read_asset(
        &self,
        request: model::ReadAssetRequest,
    ) -> ControlResult<model::ReadAssetResult> {
        Ok(model::ReadAssetResult {
            content: vec![42; request.maximum_bytes as usize],
            content_type: "image/png".into(),
            cache_control: "private".into(),
        })
    }
}

fn waiting_authentication() -> model::AuthenticationProgress {
    model::AuthenticationProgress {
        authentication_id: format!("fixture-authentication-{}", std::process::id()),
        state: model::AuthenticationState::Waiting {
            prompt: None,
            retry_after: None,
        },
    }
}

async fn candidate_boundary(step: &str) {
    let mut events = tokio::net::UnixStream::connect("../../preflight")
        .await
        .unwrap();
    events.write_all(step.as_bytes()).await.unwrap();
    events.shutdown().await.unwrap();
    events.readable().await.unwrap();
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = std::env::args_os();
    let executable = args.next().unwrap();
    if std::path::Path::new(&executable)
        .file_name()
        .is_some_and(|name| name == FIXTURE_EXECUTABLE || name == "provider")
        || args.next().as_deref() == Some("--provider".as_ref())
    {
        let launch = read_launch_request(io::stdin().lock()).expect("host bootstrap");
        let candidate = launch
            .process_instance_id
            .starts_with("provider-candidate-");
        if candidate {
            candidate_boundary("launched").await;
        }
        let fixture = Fixture {
            candidate,
            credentials: Default::default(),
            validation_disabled: launch.process_instance_id == "inspect-ready",
        };
        serve_provider(&launch, fixture, io::stdout())
            .await
            .expect("fixture server");
        let failure = format!("fail-retirement-{}", launch.process_instance_id);
        if tokio::net::UnixStream::connect(failure).await.is_ok() {
            std::process::exit(1);
        }
    } else {
        tokio::time::timeout(Duration::from_secs(30), exercise_process())
            .await
            .expect("process conformance timed out");
        #[cfg(feature = "embedded-database")]
        tokio::time::timeout(
            Duration::from_secs(30),
            authentication::exercise_authentication_admission(),
        )
        .await
        .expect("connection authentication conformance timed out");
    }
}

async fn exercise_process() {
    let mut provider = Provider::launch(
        Command::new(std::env::current_exe().unwrap()).arg("--provider"),
        PROVIDER,
    )
    .await
    .unwrap();
    let control = &mut provider.control;
    let opened = control
        .open_connection(model::ConnectionConfiguration::default())
        .await
        .unwrap();
    let discovered = control
        .discover_sources(&[opened.accounts[0].key.clone()])
        .await
        .unwrap();
    assert_eq!(
        discovered.sources[0].key,
        model::Key::new("fixture", "library")
    );

    let asset = control
        .read_asset(
            model::ReadAssetRequest {
                owner: model::AssetOwner::Connection,
                asset_key: model::Key::new("fixture", "large-artwork"),
                maximum_bytes: control::MAXIMUM_ASSET_BYTES,
            },
            &["image/png".into()],
        )
        .await
        .unwrap();
    assert_eq!(asset.content.len() as u64, control::MAXIMUM_ASSET_BYTES);

    let library = &mut provider.library;
    let source = library::Key::new("fixture", "library");
    assert!(matches!(
        library.describe(source.clone(), "describe").await,
        Err(library::ClientError::Provider(failure)) if failure == rate_limit()
    ));
    let (page, ()) = tokio::join!(
        library.list_items(source, "list", Some("refresh".into()), 1),
        async {
            let update = provider.session.next_update().await.unwrap().unwrap();
            assert_eq!(update.base_revision, 0);
            assert_eq!(update.patches.len(), 1);
            provider.session.ack(update.request_id, 1).await.unwrap();
        }
    );
    let page = page.unwrap();
    assert!(page.complete);
    assert_eq!(
        page.items[0].addresses,
        [library::ContentAddress::reference(
            "bindery.example://Shelf / Opaque edition"
        )]
    );
    provider.shutdown().await.unwrap();
}
