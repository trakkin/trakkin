use std::{
    future::pending,
    io::{self, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use tokio::{
    sync::{Notify, oneshot},
    task::JoinHandle,
};
use tonic::{Code, Request, transport::Channel};
use trakkin_provider_sdk::{
    BOOTSTRAP_VERSION, ClientError, LaunchRequest, LaunchToken, ServeError, async_trait,
    common::{ValidationError, remaining_budget},
    control::{self, *},
    library::{self, LibraryProvider},
    parse_ready_message, serve_provider,
    wire::trakkin::control::v1 as control_wire,
};

const TIMEOUT: Duration = Duration::from_secs(5);
const INSTANCE: &str = "control-fixture";

#[derive(Default)]
struct State {
    credentials: Mutex<Option<Credentials>>,
    budgets: Mutex<Vec<Duration>>,
    start_calls: AtomicUsize,
    started: Notify,
    cancelled: Notify,
    grace_period: Mutex<Option<Duration>>,
    image_started: Notify,
    image_dropped: Notify,
}

struct NotifyOnDrop<'a>(&'a Notify);

struct Fixture(Arc<State>);

struct ReadyWriter {
    ready: Option<oneshot::Sender<Vec<u8>>>,
    bytes: Vec<u8>,
}

struct Running {
    channel: Channel,
    token: LaunchToken,
    state: Arc<State>,
    task: JoinHandle<std::result::Result<(), ServeError>>,
}

impl State {
    fn record_budget(&self) {
        self.budgets.lock().unwrap().extend(remaining_budget());
    }
}

impl Drop for NotifyOnDrop<'_> {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

#[async_trait]
impl LibraryProvider for Fixture {
    async fn list_items(
        &self,
        library: Key,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<library::ItemPage> {
        use library::{Item, ItemPage, Observation, State, field, value};
        assert_eq!(library, Key::new("fixture", "library"));
        assert!(cursor.is_none());
        assert_eq!(limit, 20);
        Ok(ItemPage {
            items: vec![Item {
                key: "episode/1".into(),
                capability_profile: "episode".into(),
                title: "First episode".into(),
                addresses: vec![library::ContentAddress::reference("fixture://episode/1")],
                state: Some(State {
                    tracked: true,
                    fields: vec![Observation::new(
                        field::Kind::Completed(()),
                        value::Kind::Flag(true),
                    )],
                    revision: None,
                }),
                ..Default::default()
            }],
            cursor: None,
            complete: true,
        })
    }

    async fn write(&self, library: Key, writes: Vec<library::Write>) -> Result<library::Writes> {
        assert_eq!(library, Key::new("fixture", "library"));
        assert_eq!(
            writes[0].fields[0].field.as_ref().unwrap().kind,
            Some(library::field::Kind::Progress("chapter".into()))
        );
        assert_eq!(
            writes[0].fields[1].field.as_ref().unwrap().kind,
            Some(library::field::Kind::Progress("volume".into()))
        );
        Ok(library::Writes::default())
    }
}

fn account_key() -> Key {
    Key::new("fixture", "account")
}

fn image_request(key: &str) -> ReadImageRequest {
    ReadImageRequest {
        image: ImageReference::ItemArtwork {
            library: Key::new("fixture", "library"),
            item: "item".into(),
            key: key.into(),
        },
        maximum_bytes: 3,
    }
}

fn failure() -> Failure {
    Failure {
        kind: FailureKind::RateLimited,
        code: "native_rate_limit".into(),
        message: "Try again later".into(),
        retry: FailureRetryAdvice::retry_after(Duration::new(2, 3)),
        field_problems: vec![FieldProblem {
            path: "method".into(),
            code: "busy".into(),
            message: "This method is busy".into(),
        }],
    }
}

#[async_trait]
impl ControlProvider for Fixture {
    const PROVIDER_ID: &'static str = "fixture";
    const PROVIDER_VERSION: &'static str = "0.0.0";

    async fn health(&self) -> Health {
        Health::Degraded(failure())
    }

    async fn validate_connection(
        &self,
        configuration: ConnectionConfiguration,
    ) -> Result<Vec<FieldProblem>> {
        assert_eq!(
            configuration.credentials.current().values[0].value,
            vec![0, 128, 255]
        );
        Ok(failure().field_problems)
    }

    async fn list_authentication_methods(&self) -> Result<Vec<AuthenticationMethod>> {
        Ok(vec![AuthenticationMethod {
            key: "enter".into(),
            display_name: "Enter credentials".into(),
            interactions: Vec::new(),
            fields: vec![ConfigurationField::new(
                "value",
                "Value",
                ConfigurationValueKind::Integer,
            )],
        }])
    }

    async fn start_authentication(
        &self,
        request: StartAuthenticationRequest,
    ) -> Result<AuthenticationProgress> {
        self.0.record_budget();
        self.0.start_calls.fetch_add(1, Ordering::SeqCst);
        match request.method.as_str() {
            "blocked" => {
                let _cancelled = NotifyOnDrop(&self.0.cancelled);
                self.0.started.notify_one();
                pending().await
            }
            "enter" => {
                assert_eq!(request.values[0].value, ScalarValue::Integer(i64::MAX));
                Ok(AuthenticationProgress {
                    authentication_id: "id".into(),
                    state: AuthenticationState::InputRequired {
                        prompt: AuthenticationPrompt {
                            message: "Please enter credentials".into(),
                            ..Default::default()
                        },
                        retry_after: Some(Duration::new(1, 27)),
                    },
                })
            }
            _ => Err(failure()),
        }
    }

    async fn continue_authentication(
        &self,
        request: ContinueAuthenticationRequest,
    ) -> Result<AuthenticationProgress> {
        let mut authentication_id = request.authentication_id;
        let state = match authentication_id.as_str() {
            "mismatch" => {
                authentication_id = "other".into();
                AuthenticationState::Cancelled
            }
            "expired" => AuthenticationState::Expired,
            "cancelled" => AuthenticationState::Cancelled,
            _ => {
                request
                    .credentials
                    .update(vec![
                        SecretPatch::Set {
                            key: "token".into(),
                            value: vec![0, 128, 255],
                        },
                        SecretPatch::Remove {
                            key: "old_token".into(),
                        },
                    ])
                    .await?;
                AuthenticationState::Completed {
                    accounts: self
                        .open_connection(ConnectionConfiguration {
                            settings: Vec::new(),
                            credentials: request.credentials,
                        })
                        .await?
                        .accounts,
                }
            }
        };
        Ok(AuthenticationProgress {
            authentication_id,
            state,
        })
    }

    async fn cancel_authentication(
        &self,
        CancelAuthenticationRequest {
            authentication_id, ..
        }: CancelAuthenticationRequest,
    ) -> Result<()> {
        assert_eq!(authentication_id, "id");
        Ok(())
    }

    async fn open_connection(
        &self,
        configuration: ConnectionConfiguration,
    ) -> Result<OpenConnectionResult> {
        self.0.record_budget();
        *self.0.credentials.lock().unwrap() = Some(configuration.credentials);
        Ok(OpenConnectionResult {
            accounts: vec![Account {
                key: account_key(),
                display_name: "Fixture account".into(),
            }],
            icon: None,
        })
    }

    async fn discover_libraries(&self) -> Result<DiscoverLibrariesResult> {
        self.0.record_budget();
        Ok(DiscoverLibrariesResult {
            libraries: vec![Library {
                key: Key::new("fixture", "library"),
                account_key: account_key(),
                display_name: "Fixture library".into(),
                kind: Term {
                    namespace: "fixture".into(),
                    name: "library".into(),
                },
                availability: LibraryAvailability::Unavailable,
                icon: None,
            }],
        })
    }

    async fn read_image(&self, request: ReadImageRequest) -> Result<Image> {
        self.0.record_budget();
        let ImageReference::ItemArtwork { library, item, key } = request.image else {
            panic!("the fixture only has item artwork");
        };
        assert_eq!(library, Key::new("fixture", "library"));
        assert_eq!(item, "item");
        if key == "blocked" {
            let _dropped = NotifyOnDrop(&self.0.image_dropped);
            self.0.image_started.notify_one();
            return pending().await;
        }
        let content_type = if key == "vector" {
            "image/svg+xml"
        } else {
            "image/png"
        };
        Ok(Image {
            content: vec![0, 128, 255],
            content_type: content_type.into(),
        })
    }

    async fn shutdown(&self, grace_period: Option<Duration>) {
        *self.0.grace_period.lock().unwrap() = grace_period;
    }
}

impl Write for ReadyWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.bytes.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.ready
            .take()
            .unwrap()
            .send(std::mem::take(&mut self.bytes))
            .unwrap();
        Ok(())
    }
}

impl Running {
    async fn start() -> Self {
        let launch = LaunchRequest {
            bootstrap_version: BOOTSTRAP_VERSION,
            process_instance_id: INSTANCE.into(),
            bind_address: "127.0.0.1:0".into(),
            launch_token: "fixture-token".into(),
        };
        let (ready_tx, ready_rx) = oneshot::channel();
        let state = Arc::new(State::default());
        let task = tokio::spawn({
            let launch = launch.clone();
            let state = state.clone();
            async move {
                serve_provider(
                    &launch,
                    Fixture(state),
                    ReadyWriter {
                        ready: Some(ready_tx),
                        bytes: Vec::new(),
                    },
                )
                .await
            }
        });
        let ready = tokio::time::timeout(TIMEOUT, ready_rx)
            .await
            .unwrap()
            .unwrap();
        let (_, address) = parse_ready_message(&ready, &launch).unwrap();
        let channel = Channel::from_shared(format!("http://{address}"))
            .unwrap()
            .connect_timeout(TIMEOUT)
            .connect()
            .await
            .unwrap();
        Self {
            channel,
            token: LaunchToken::new(&launch.launch_token).unwrap(),
            state,
            task,
        }
    }

    fn client(&self) -> Client {
        Client::new(self.channel.clone(), self.token.clone(), TIMEOUT).unwrap()
    }

    fn library(&self) -> library::Client<Channel> {
        library::Client::new(self.channel.clone(), self.token.clone(), TIMEOUT)
    }

    async fn open_credentials(&self) -> (Client, control::Session, Credentials) {
        let mut client = self.client();
        let (_, session) = client.session(INSTANCE).await.unwrap();
        client
            .open_connection(ConnectionConfiguration::default())
            .await
            .unwrap();
        let credentials = self.state.credentials.lock().unwrap().clone().unwrap();
        (client, session, credentials)
    }

    fn request<T>(&self, value: T) -> Request<T> {
        let mut request = Request::new(value);
        self.token.apply(&mut request);
        request.set_timeout(TIMEOUT);
        request
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[tokio::test]
async fn provider_control_shares_bootstrap_and_typed_boundaries() {
    let mut running = Running::start().await;
    let mut client = running.client();
    let wrong_instance = client.session("wrong").await;
    assert!(matches!(
        wrong_instance,
        Err(ClientError::Transport(error)) if error.code() == Code::FailedPrecondition
    ));
    let mut unauthorized = Client::new(
        running.channel.clone(),
        LaunchToken::new("wrong-token").unwrap(),
        TIMEOUT,
    )
    .unwrap();
    assert!(
        matches!(unauthorized.health().await, Err(ClientError::Transport(error)) if error.code() == Code::Unauthenticated)
    );
    assert_eq!(client.health().await.unwrap(), Health::Degraded(failure()));
    assert_eq!(
        client.list_authentication_methods().await.unwrap()[0].fields[0].value_kind,
        ConfigurationValueKind::Integer
    );

    let (handshake, mut session) = client.session(INSTANCE).await.unwrap();
    assert_eq!(handshake.provider_id, Fixture::PROVIDER_ID);
    assert_eq!(handshake.provider_version, Fixture::PROVIDER_VERSION);
    let rejected = client
        .start_authentication(StartAuthenticationRequest {
            credentials: Secrets::default(),
            method: "limited".into(),
            values: Vec::new(),
        })
        .await;
    assert!(matches!(rejected, Err(ClientError::Provider(found)) if found == failure()));
    let started = client
        .start_authentication(StartAuthenticationRequest {
            credentials: Secrets::default(),
            method: "enter".into(),
            values: vec![ConfigurationValue {
                key: "value".into(),
                value: ScalarValue::Integer(i64::MAX),
            }],
        })
        .await
        .unwrap();
    assert_eq!(started.authentication_id, "id");
    assert!(
        matches!(started.state, AuthenticationState::InputRequired { prompt, retry_after }
        if prompt.message == "Please enter credentials" && retry_after == Some(Duration::new(1, 27)))
    );
    for (id, expected) in [
        ("expired", AuthenticationState::Expired),
        ("cancelled", AuthenticationState::Cancelled),
    ] {
        let result = client
            .continue_authentication(ContinueAuthenticationRequest {
                credentials: Secrets::default(),
                authentication_id: id.into(),
                values: Vec::new(),
            })
            .await
            .unwrap();
        assert_eq!(result.state, expected);
    }
    let completed = client.continue_authentication(ContinueAuthenticationRequest {
        credentials: Secrets::default(),
        authentication_id: started.authentication_id.clone(),
        values: Vec::new(),
    });
    let (completed, patches) = tokio::join!(completed, async {
        let update = session.next_update().await.unwrap().unwrap();
        assert_eq!(update.base_revision, 0);
        session.ack(update.request_id, 1).await.unwrap();
        update.patches
    });
    let AuthenticationState::Completed { accounts } = completed.unwrap().state else {
        panic!("authentication did not complete")
    };
    assert_eq!(accounts[0].key, account_key());
    assert_eq!(
        patches,
        vec![
            SecretPatch::Set {
                key: "token".into(),
                value: vec![0, 128, 255]
            },
            SecretPatch::Remove {
                key: "old_token".into()
            },
        ]
    );
    assert_eq!(
        client
            .validate_connection(ConnectionConfiguration {
                settings: Vec::new(),
                credentials: Secrets {
                    revision: 1,
                    values: vec![SecretValue {
                        key: "token".into(),
                        value: vec![0, 128, 255]
                    }]
                }
            })
            .await
            .unwrap(),
        failure().field_problems
    );
    client
        .cancel_authentication(CancelAuthenticationRequest {
            authentication_id: started.authentication_id,
            credentials: Secrets::default(),
        })
        .await
        .unwrap();

    client.shutdown(Some(Duration::new(2, 7))).await.unwrap();
    tokio::time::timeout(TIMEOUT, &mut running.task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(
        *running.state.grace_period.lock().unwrap(),
        Some(Duration::new(2, 7))
    );
}

#[tokio::test]
async fn control_calls_know_how_much_time_is_left() {
    let running = Running::start().await;
    let (mut client, _session, _) = running.open_credentials().await;
    client.discover_libraries(&[account_key()]).await.unwrap();
    client.read_image(image_request("cover")).await.unwrap();
    client
        .start_authentication(StartAuthenticationRequest {
            credentials: Secrets::default(),
            method: "enter".into(),
            values: vec![ConfigurationValue {
                key: "value".into(),
                value: ScalarValue::Integer(i64::MAX),
            }],
        })
        .await
        .unwrap();
    let budgets = running.state.budgets.lock().unwrap();
    assert_eq!(budgets.len(), 4);
    for left in budgets.iter() {
        assert!(*left <= TIMEOUT && *left > TIMEOUT / 2, "{left:?}");
    }
}

#[tokio::test]
async fn credentials_follow_the_host_even_when_refreshes_race() {
    let running = Running::start().await;
    let (mut client, mut session, credentials) = running.open_credentials().await;
    let patch = || {
        vec![SecretPatch::Set {
            key: "token".into(),
            value: vec![42],
        }]
    };
    let snapshot = |revision| Secrets {
        revision,
        values: vec![SecretValue {
            key: "token".into(),
            value: vec![revision as u8],
        }],
    };
    let (result, ()) = tokio::join!(credentials.update(patch()), async {
        let request = session.next_update().await.unwrap().unwrap();
        assert_eq!(request.base_revision, 0);
        assert_eq!(credentials.current(), Secrets::default());
        session
            .stale(request.request_id, snapshot(1))
            .await
            .unwrap();
    });
    assert!(matches!(result, Err(CredentialsError::Stale { current }) if current == snapshot(1)));
    let calls = AtomicUsize::new(0);
    let renew = |current: Secrets| async move {
        assert_eq!(current.revision, 1);
        Ok::<_, CredentialsError>(vec![SecretPatch::Remove {
            key: "token".into(),
        }])
    };
    let refresh = |current| {
        calls.fetch_add(1, Ordering::Relaxed);
        renew(current)
    };
    let (first, second, ()) = tokio::join!(
        credentials.refresh_with(1, refresh),
        credentials.refresh_with(1, refresh),
        async {
            let request = session.next_update().await.unwrap().unwrap();
            assert_eq!(request.base_revision, 1);
            session.changed(snapshot(3)).await.unwrap();
            session
                .stale(request.request_id, snapshot(2))
                .await
                .unwrap();
        }
    );
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert_eq!(first.unwrap(), snapshot(3));
    assert_eq!(second.unwrap(), snapshot(3));
    client
        .open_connection(ConnectionConfiguration::default())
        .await
        .unwrap();
    assert_eq!(credentials.current(), snapshot(3));
    assert_eq!(
        credentials.refresh_with(1, refresh).await.unwrap(),
        snapshot(3)
    );
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert!(matches!(
        credentials.update_if_current(1, patch()).await,
        Err(CredentialsError::Stale { current }) if current == snapshot(3)
    ));
    drop(session);
    assert!(matches!(
        tokio::time::timeout(TIMEOUT, credentials.update(patch()))
            .await
            .unwrap(),
        Err(CredentialsError::Disconnected)
    ));
}

#[tokio::test]
async fn a_mismatched_acknowledgment_cannot_publish_credentials() {
    for (request_offset, revision) in [(1, 1), (0, 0), (0, 2)] {
        let running = Running::start().await;
        let (_, mut session, credentials) = running.open_credentials().await;
        let update = credentials.update(vec![SecretPatch::Set {
            key: "token".into(),
            value: vec![42],
        }]);
        let (result, ()) = tokio::join!(tokio::time::timeout(TIMEOUT, update), async {
            let sent = session.next_update().await.unwrap().unwrap();
            session
                .ack(sent.request_id + request_offset, revision)
                .await
                .unwrap();
        });
        assert!(matches!(
            result.unwrap(),
            Err(CredentialsError::Disconnected)
        ));
        assert_eq!(credentials.current(), Secrets::default());
    }
}

#[tokio::test]
async fn control_rejects_bad_requests_results_and_images() {
    let running = Running::start().await;
    let mut raw =
        control_wire::control_service_client::ControlServiceClient::new(running.channel.clone());
    let malformed = raw
        .start_authentication(running.request(control_wire::StartAuthenticationRequest {
            revision: 0,
            secrets: Vec::new(),
            method: "enter".into(),
            values: vec![control_wire::ConfigurationValue {
                key: "value".into(),
                value: Some(trakkin_provider_sdk::wire::trakkin::common::v1::Scalar::default()),
            }],
        }))
        .await
        .unwrap_err();
    assert_eq!(malformed.code(), Code::InvalidArgument);
    assert_eq!(running.state.start_calls.load(Ordering::SeqCst), 0);
    let mut client = running.client();
    let early_update = control_wire::HostMessage {
        message: Some(control_wire::host_message::Message::CredentialsChanged(
            control_wire::CredentialsChanged::default(),
        )),
    };
    let error = raw
        .session(running.request(tokio_stream::once(early_update)))
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::FailedPrecondition);
    let (_, _session) = client.session(INSTANCE).await.unwrap();
    assert!(matches!(
        client.session(INSTANCE).await,
        Err(ClientError::Transport(status)) if status.code() == Code::AlreadyExists
    ));
    let setting = ConfigurationValue::text("server", "example");
    assert!(matches!(
        client
            .open_connection(ConnectionConfiguration {
                settings: vec![setting.clone(), setting],
                credentials: Secrets::default(),
            })
            .await,
        Err(ClientError::Request(ValidationError::Duplicate(
            "configuration key"
        )))
    ));
    let invalid = Secrets {
        revision: -1,
        values: Vec::new(),
    };
    assert!(matches!(
        client
            .cancel_authentication(CancelAuthenticationRequest {
                authentication_id: "attempt".into(),
                credentials: invalid.clone()
            })
            .await,
        Err(ClientError::Request(_))
    ));
    assert!(matches!(
        client
            .open_connection(ConnectionConfiguration {
                credentials: invalid,
                settings: Vec::new()
            })
            .await,
        Err(ClientError::Request(_))
    ));
    let malformed = raw
        .open_connection(running.request(control_wire::OpenConnectionRequest {
            settings: vec![control_wire::ConfigurationValue::default()],
            ..Default::default()
        }))
        .await
        .unwrap_err();
    assert_eq!(malformed.code(), Code::InvalidArgument);
    let oversized = client
        .start_authentication(StartAuthenticationRequest {
            credentials: Secrets::default(),
            method: "x".repeat(4 * 1024 * 1024),
            values: Vec::new(),
        })
        .await;
    assert!(matches!(oversized, Err(ClientError::Request(_))));
    assert_eq!(running.state.start_calls.load(Ordering::SeqCst), 0);
    let mismatched = client
        .continue_authentication(ContinueAuthenticationRequest {
            credentials: Secrets::default(),
            authentication_id: "mismatch".into(),
            values: Vec::new(),
        })
        .await;
    assert!(
        matches!(mismatched, Err(ClientError::Provider(error)) if error.kind == FailureKind::InvalidData)
    );

    let account = client
        .open_connection(ConnectionConfiguration::default())
        .await
        .unwrap()
        .accounts
        .remove(0);
    let discovered = client.discover_libraries(&[account.key]).await.unwrap();
    assert_eq!(
        discovered.libraries[0].availability,
        LibraryAvailability::Unavailable
    );
    assert!(matches!(
        client
            .discover_libraries(&[Key::new("fixture", "other")])
            .await,
        Err(ClientError::Response(ValidationError::UnknownAccount))
    ));

    let request = image_request("cover");
    let image = client.read_image(request.clone()).await.unwrap();
    assert_eq!(image.content, vec![0, 128, 255]);
    let too_small = ReadImageRequest {
        maximum_bytes: 2,
        ..request
    };
    for request in [too_small, image_request("vector")] {
        assert!(matches!(
            client.read_image(request).await,
            Err(ClientError::Provider(error)) if error.kind == FailureKind::InvalidData
        ));
    }
    assert!(matches!(
        client.read_image(image_request("")).await,
        Err(ClientError::Request(ValidationError::Empty("image key")))
    ));
}

#[tokio::test]
async fn dropping_control_client_call_cancels_dispatched_provider_future() {
    let running = Running::start().await;
    let mut client = running.client();
    let (_, _session) = client.session(INSTANCE).await.unwrap();
    let call = tokio::spawn(async move {
        client
            .start_authentication(StartAuthenticationRequest {
                credentials: Secrets::default(),
                method: "blocked".into(),
                values: Vec::new(),
            })
            .await
    });
    tokio::time::timeout(TIMEOUT, running.state.started.notified())
        .await
        .unwrap();
    call.abort();
    assert!(call.await.unwrap_err().is_cancelled());
    tokio::time::timeout(TIMEOUT, running.state.cancelled.notified())
        .await
        .unwrap();
}

#[tokio::test]
async fn library_reads_share_the_provider_connection() {
    let running = Running::start().await;
    let mut client = running.library();
    let library = Key::new("fixture", "library");
    let page = client
        .list_items(library.clone(), "list", None, 20)
        .await
        .unwrap();
    assert!(page.complete);
    assert_eq!(
        page.items[0].addresses,
        [library::ContentAddress::reference("fixture://episode/1")]
    );
    assert!(page.items[0].state.as_ref().unwrap().tracked);
    assert!(matches!(
        client.list_items(library.clone(), "invalid", None, 0).await,
        Err(ClientError::Request(_))
    ));
    assert!(matches!(
        client.describe(library, "not implemented").await,
        Err(ClientError::Provider(error)) if error.kind == FailureKind::Unsupported
    ));
}

#[tokio::test]
async fn library_rejects_duplicate_write_fields_and_missing_results() {
    let running = Running::start().await;
    let mut client = running.library();
    let library = Key::new("fixture", "library");
    let progress = |axis: &str| {
        library::FieldValue::new(
            library::field::Kind::Progress(axis.into()),
            library::value::Kind::Count(2),
        )
    };
    let write = |second| library::Write {
        operation: library::Operation::Update as i32,
        operation_id: "fixture-1".into(),
        item: "manga/1".into(),
        fields: vec![progress("chapter"), progress(second)],
        ..Default::default()
    };
    assert!(matches!(
        client
            .write(library.clone(), "duplicate", vec![write("chapter")])
            .await,
        Err(ClientError::Request(_))
    ));
    assert!(matches!(
        client.write(library, "distinct", vec![write("volume")]).await,
        Err(ClientError::Provider(error)) if error.kind == FailureKind::InvalidData
    ));
}

#[tokio::test]
async fn dropping_an_artwork_request_releases_capacity_without_closing_the_connection() {
    let running = Running::start().await;
    let mut reads = tokio::task::JoinSet::new();
    for _ in 0..control::MAX_CONCURRENT_IMAGE_READS {
        let mut client = running.client();
        reads.spawn(async move { client.read_image(image_request("blocked")).await });
        tokio::time::timeout(TIMEOUT, running.state.image_started.notified())
            .await
            .unwrap();
    }
    let mut client = running.client();
    assert_eq!(client.health().await.unwrap(), Health::Degraded(failure()));
    reads.shutdown().await;
    tokio::time::timeout(TIMEOUT, running.state.image_dropped.notified())
        .await
        .unwrap();
    let cover = client.read_image(image_request("cover")).await.unwrap();
    assert_eq!(cover.content, [0, 128, 255]);
}

#[tokio::test]
async fn serve_provider_shutdown_cancels_pending_image_reads() {
    let mut running = Running::start().await;
    let mut image_client = running.client();
    let image =
        tokio::spawn(async move { image_client.read_image(image_request("blocked")).await });
    tokio::time::timeout(TIMEOUT, running.state.image_started.notified())
        .await
        .unwrap();
    running.client().shutdown(None).await.unwrap();
    tokio::time::timeout(TIMEOUT, running.state.image_dropped.notified())
        .await
        .unwrap();
    assert!(matches!(
        tokio::time::timeout(TIMEOUT, image).await.unwrap().unwrap(),
        Err(ClientError::Transport(error)) if error.code() == Code::Cancelled
    ));
    tokio::time::timeout(TIMEOUT, &mut running.task)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
