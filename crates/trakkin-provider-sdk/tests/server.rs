use std::{io, sync::OnceLock, time::Duration};

use tokio::sync::oneshot;
use tonic::{
    Code,
    transport::{Channel, Endpoint},
};
use trakkin_provider_sdk::{
    BOOTSTRAP_VERSION, ClientError, ConfigurationField, ConfigurationValue, Failure, FailureKind,
    Item, ItemPage, LaunchRequest, LaunchToken, LibraryProvider, ProviderControl, Source, Write,
    control, library, parse_ready_message, serve_provider,
};

const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Default)]
struct Shelf(OnceLock<String>);

struct ReadyWriter(Option<oneshot::Sender<Vec<u8>>>);

impl io::Write for ReadyWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.take().unwrap().send(bytes.to_vec()).unwrap();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tonic::async_trait]
impl ProviderControl for Shelf {
    async fn describe_connection(&self) -> Result<Vec<ConfigurationField>, Failure> {
        Ok(vec![ConfigurationField {
            key: "name".to_owned(),
            display_name: "Library name".to_owned(),
            required: true,
            ..Default::default()
        }])
    }

    async fn open_connection(&self, settings: Vec<ConfigurationValue>) -> Result<(), Failure> {
        let [name] = settings.try_into().map_err(|_| {
            Failure::invalid("a library name is required").with_field_problem(
                "name",
                "required",
                "enter a name",
            )
        })?;
        let _ = self.0.set(name.value);
        Ok(())
    }

    async fn discover_sources(&self) -> Result<Vec<Source>, Failure> {
        let name = self.0.get().ok_or_else(|| {
            Failure::new(FailureKind::Unavailable, "the connection is not open")
                .with_retry_after(Duration::from_secs(2))
        })?;
        Ok(vec![Source {
            key: "films".to_owned(),
            display_name: name.clone(),
        }])
    }
}

#[tonic::async_trait]
impl LibraryProvider for Shelf {
    async fn list_items(&self, _: &str, cursor: Option<String>) -> Result<ItemPage, Failure> {
        let (title, cursor) = match cursor.as_deref() {
            None => ("Paprika", Some("2".to_owned())),
            Some("2") => ("Perfect Blue", None),
            Some(_) => return Err(Failure::invalid("unknown cursor")),
        };
        let item = Item {
            key: title.to_lowercase(),
            title: title.to_owned(),
            ..Default::default()
        };
        Ok(ItemPage {
            items: vec![item],
            cursor,
        })
    }
}

async fn serve(token: &str) -> Channel {
    let launch = LaunchRequest {
        bootstrap_version: BOOTSTRAP_VERSION,
        process_instance_id: "shelf".to_owned(),
        bind_address: "127.0.0.1:0".to_owned(),
        launch_token: token.to_owned(),
    };
    let (ready, receiver) = oneshot::channel();
    tokio::spawn({
        let launch = launch.clone();
        async move { serve_provider(&launch, Shelf::default(), ReadyWriter(Some(ready))).await }
    });
    let ready = receiver.await.unwrap();
    let (_, address) = parse_ready_message(&ready, &launch).unwrap();
    let endpoint = Endpoint::from_shared(format!("http://{address}")).unwrap();
    endpoint.connect().await.unwrap()
}

fn failure(error: ClientError) -> Failure {
    match error {
        ClientError::Provider(failure) => failure,
        ClientError::Transport(status) => panic!("{status}"),
    }
}

#[tokio::test]
async fn calls_need_the_launch_token() {
    let channel = serve("secret").await;
    let other = LaunchToken::new("other").unwrap();
    let mut control = control::Client::new(channel.clone(), other.clone(), TIMEOUT);
    let mut library = library::Client::new(channel, other, TIMEOUT);
    for error in [
        control.describe_connection().await.unwrap_err(),
        library.list_items(String::new(), None).await.unwrap_err(),
    ] {
        assert!(matches!(
            error,
            ClientError::Transport(status) if status.code() == Code::Unauthenticated
        ));
    }
}

#[tokio::test]
async fn a_connection_opens_with_the_settings_it_describes() {
    let channel = serve("secret").await;
    let token = LaunchToken::new("secret").unwrap();
    let mut control = control::Client::new(channel.clone(), token.clone(), TIMEOUT);
    let mut library = library::Client::new(channel, token, TIMEOUT);

    let unopened = failure(control.discover_sources().await.unwrap_err());
    assert_eq!(unopened.kind, FailureKind::Unavailable);
    assert_eq!(unopened.retry.delay(), Some(Duration::from_secs(2)));
    let invalid = failure(control.open_connection(Vec::new()).await.unwrap_err());
    assert_eq!(invalid.field_problems[0].path, "name");

    let fields = control.describe_connection().await.unwrap();
    let settings = vec![ConfigurationValue {
        key: fields[0].key.clone(),
        value: "Films".to_owned(),
    }];
    control.open_connection(settings).await.unwrap();
    let sources = control.discover_sources().await.unwrap();
    assert_eq!(sources[0].display_name, "Films");

    let source = &sources[0].key;
    let mut titles = Vec::new();
    let mut cursor = None;
    loop {
        let page = library.list_items(source.clone(), cursor).await.unwrap();
        titles.extend(page.items.into_iter().map(|item| item.title));
        cursor = page.cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(titles, ["Paprika", "Perfect Blue"]);

    let error = library.write(source.clone(), Write::default());
    assert_eq!(
        failure(error.await.unwrap_err()).kind,
        FailureKind::Unsupported
    );
}
