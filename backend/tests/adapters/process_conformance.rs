#[cfg(feature = "embedded-database")]
#[path = "process_conformance/authentication.rs"]
mod authentication;

use std::{io, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
};
use trakkin_provider_sdk::{
    ClientError, async_trait,
    control::{self, ControlProvider},
    library, read_launch_request, serve_provider,
    testing::Provider,
};

const PROVIDER: &str = "dev.trakkin.process-test";

struct Fixture {
    validation_disabled: bool,
    candidate: bool,
    credentials: std::sync::OnceLock<control::Credentials>,
}

async fn race_refresh(credentials: control::Credentials, observer: bool) {
    let mut socket = tokio::net::UnixStream::connect("refresh-race")
        .await
        .unwrap();
    let saved = credentials
        .refresh_with(1, |snapshot| {
            assert_eq!(snapshot.revision, 1);
            async {
                socket.write_all(&[1]).await.unwrap();
                socket.read_u8().await.unwrap();
                Ok::<_, library::Failure>(vec![control::SecretPatch::Set {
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

#[async_trait]
impl library::LibraryProvider for Fixture {
    async fn describe(&self, _: library::Key) -> library::Result<library::Profile> {
        Err(rate_limit())
    }

    async fn list_items(
        &self,
        library: library::Key,
        cursor: Option<String>,
        _: u32,
    ) -> library::Result<library::ItemPage> {
        if library != library::Key::new("fixture", "library") {
            return Err(library::Failure::invalid("unexpected library"));
        }
        let credentials = self.credentials.get().unwrap();
        if cursor.as_deref() == Some("race") {
            race_refresh(credentials.clone(), false).await;
        } else if cursor.as_deref() == Some("refresh") {
            credentials
                .refresh_with(credentials.current().revision, |_| async {
                    Ok::<_, library::Failure>(vec![control::SecretPatch::Set {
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

#[async_trait]
impl ControlProvider for Fixture {
    const PROVIDER_ID: &'static str = PROVIDER;
    const PROVIDER_VERSION: &'static str = env!("CARGO_PKG_VERSION");

    async fn validate_connection(
        &self,
        configuration: control::ConnectionConfiguration,
    ) -> control::Result<Vec<control::FieldProblem>> {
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
        request: control::StartAuthenticationRequest,
    ) -> control::Result<control::AuthenticationProgress> {
        if request.method == "race" {
            tokio::spawn(race_refresh(request.credentials, true));
        }
        Ok(waiting_authentication())
    }

    async fn continue_authentication(
        &self,
        request: control::ContinueAuthenticationRequest,
    ) -> control::Result<control::AuthenticationProgress> {
        let progress = waiting_authentication();
        if request.authentication_id != progress.authentication_id {
            return Err(library::Failure::invalid("wrong authentication process"));
        }
        match request.values.first().map(|value| value.key.as_str()) {
            Some("reject") => Err(rate_limit()),
            Some("complete") => {
                request
                    .credentials
                    .update(vec![control::SecretPatch::Set {
                        key: "credential".into(),
                        value: b"replacement".to_vec(),
                    }])
                    .await?;
                Ok(control::AuthenticationProgress {
                    authentication_id: progress.authentication_id,
                    state: control::AuthenticationState::Completed {
                        accounts: Vec::new(),
                    },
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
        control::CancelAuthenticationRequest {
            authentication_id, ..
        }: control::CancelAuthenticationRequest,
    ) -> control::Result<()> {
        if authentication_id != waiting_authentication().authentication_id {
            return Err(library::Failure::invalid("wrong authentication process"));
        }
        Ok(())
    }

    async fn open_connection(
        &self,
        config: control::ConnectionConfiguration,
    ) -> control::Result<control::OpenConnectionResult> {
        self.credentials.set(config.credentials).unwrap();
        if self.candidate {
            self.credentials
                .get()
                .unwrap()
                .update(vec![control::SecretPatch::Set {
                    key: "credential".into(),
                    value: b"candidate".to_vec(),
                }])
                .await?;
            candidate_boundary("opened").await;
        }
        Ok(control::OpenConnectionResult {
            accounts: vec![control::Account {
                key: control::Key::new("fixture", "account"),
                display_name: "Account".into(),
            }],
            icon: None,
        })
    }

    async fn discover_libraries(&self) -> control::Result<control::DiscoverLibrariesResult> {
        Ok(control::DiscoverLibrariesResult {
            libraries: vec![control::Library {
                key: control::Key::new("fixture", "library"),
                account_key: control::Key::new("fixture", "account"),
                display_name: "Library".into(),
                kind: control::Term {
                    namespace: "fixture".into(),
                    name: "library".into(),
                },
                availability: control::LibraryAvailability::Available,
                icon: None,
            }],
        })
    }

    async fn read_image(
        &self,
        request: control::ReadImageRequest,
    ) -> control::Result<control::Image> {
        Ok(control::Image {
            content: vec![42; request.maximum_bytes as usize],
            content_type: "image/png".into(),
        })
    }
}

fn waiting_authentication() -> control::AuthenticationProgress {
    control::AuthenticationProgress {
        authentication_id: format!("fixture-authentication-{}", std::process::id()),
        state: control::AuthenticationState::Waiting {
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
        .is_some_and(|name| name == PROVIDER || name == "provider")
        || args.next().as_deref() == Some("--provider".as_ref())
    {
        let launch = read_launch_request(io::stdin().lock()).unwrap();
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
            .unwrap();
        let failure = format!("fail-retirement-{}", launch.process_instance_id);
        if tokio::net::UnixStream::connect(failure).await.is_ok() {
            std::process::exit(1);
        }
    } else {
        tokio::time::timeout(Duration::from_secs(30), exercise_process())
            .await
            .unwrap();
        #[cfg(feature = "embedded-database")]
        tokio::time::timeout(
            Duration::from_secs(30),
            authentication::exercise_authentication_admission(),
        )
        .await
        .unwrap();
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
        .open_connection(control::ConnectionConfiguration::default())
        .await
        .unwrap();
    let discovered = control
        .discover_libraries(&[opened.accounts[0].key.clone()])
        .await
        .unwrap();
    assert_eq!(
        discovered.libraries[0].key,
        control::Key::new("fixture", "library")
    );

    let image = control
        .read_image(control::ReadImageRequest {
            image: control::ImageReference::ConnectionIcon("large".into()),
            maximum_bytes: control::MAX_IMAGE_BYTES,
        })
        .await
        .unwrap();
    assert_eq!(image.content.len() as u64, control::MAX_IMAGE_BYTES);

    let client = &mut provider.library;
    let library = library::Key::new("fixture", "library");
    assert!(matches!(
        client.describe(library.clone(), "describe").await,
        Err(ClientError::Provider(failure)) if failure == rate_limit()
    ));
    let (page, ()) = tokio::join!(
        client.list_items(library, "list", Some("refresh".into()), 1),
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
