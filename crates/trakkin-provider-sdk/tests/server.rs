use std::{future::pending, net::Ipv4Addr, sync::OnceLock};

use tokio::net::TcpListener;
use tokio_stream::iter;
use tonic::{Code, Request, Status};
use trakkin_provider_sdk::{
    ConfigurationField, ConfigurationValue, Item, ItemStream, LaunchToken, LibraryProvider,
    ProviderControl, Source,
    control::{ControlServiceClient, DescribeConnectionRequest, OpenConnectionRequest},
    library::{LibraryServiceClient, ListItemsRequest, ListSourcesRequest},
    serve_provider,
};

#[derive(Default)]
struct Shelf(OnceLock<String>);

#[tonic::async_trait]
impl ProviderControl for Shelf {
    async fn describe_connection(&self) -> Result<Vec<ConfigurationField>, Status> {
        Ok(vec![ConfigurationField {
            key: "name".to_owned(),
            display_name: "Library name".to_owned(),
            required: true,
            ..Default::default()
        }])
    }

    async fn open_connection(&self, settings: Vec<ConfigurationValue>) -> Result<(), Status> {
        let [name] = settings
            .try_into()
            .map_err(|_| Status::invalid_argument("a library name is required"))?;
        let _ = self.0.set(name.value);
        Ok(())
    }
}

#[tonic::async_trait]
impl LibraryProvider for Shelf {
    async fn list_sources(&self) -> Result<Vec<Source>, Status> {
        let name = self
            .0
            .get()
            .ok_or_else(|| Status::failed_precondition("the connection is not open"))?;
        Ok(vec![Source {
            key: "films".to_owned(),
            name: name.clone(),
        }])
    }

    async fn list_items(&self, source: &str) -> Result<ItemStream, Status> {
        if source != "films" {
            return Err(Status::not_found("unknown source"));
        }
        let items = ["Paprika", "Perfect Blue"].map(|title| {
            Ok(Item {
                key: title.to_lowercase(),
                title: title.to_owned(),
                ..Default::default()
            })
        });
        Ok(Box::pin(iter(items)))
    }
}

async fn serve(token: &LaunchToken) -> String {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let token = token.clone();
    tokio::spawn(async move {
        serve_provider(listener, &token, Shelf::default(), pending::<()>()).await
    });
    format!("http://{address}")
}

fn request<T>(token: &LaunchToken, message: T) -> Request<T> {
    let mut request = Request::new(message);
    token.apply(&mut request);
    request
}

#[tokio::test]
async fn calls_need_the_launch_token() {
    let token = LaunchToken::new("secret").unwrap();
    let address = serve(&token).await;

    let mut control = ControlServiceClient::connect(address.clone())
        .await
        .unwrap();
    let error = control
        .describe_connection(DescribeConnectionRequest {})
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::Unauthenticated);

    let mut library = LibraryServiceClient::connect(address).await.unwrap();
    let error = library
        .list_sources(ListSourcesRequest {})
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::Unauthenticated);
}

#[tokio::test]
async fn a_connection_opens_with_the_settings_it_describes() {
    let token = LaunchToken::new("secret").unwrap();
    let address = serve(&token).await;
    let mut control = ControlServiceClient::connect(address.clone())
        .await
        .unwrap();
    let mut library = LibraryServiceClient::connect(address).await.unwrap();

    let error = library
        .list_sources(request(&token, ListSourcesRequest {}))
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::FailedPrecondition);

    let fields = control
        .describe_connection(request(&token, DescribeConnectionRequest {}))
        .await
        .unwrap()
        .into_inner()
        .fields;
    let settings = vec![ConfigurationValue {
        key: fields[0].key.clone(),
        value: "Films".to_owned(),
    }];
    control
        .open_connection(request(&token, OpenConnectionRequest { settings }))
        .await
        .unwrap();

    let sources = library
        .list_sources(request(&token, ListSourcesRequest {}))
        .await
        .unwrap()
        .into_inner()
        .sources;
    assert_eq!(sources[0].name, "Films");

    let source = sources[0].key.clone();
    let mut items = library
        .list_items(request(&token, ListItemsRequest { source }))
        .await
        .unwrap()
        .into_inner();
    let mut titles = Vec::new();
    while let Some(response) = items.message().await.unwrap() {
        titles.push(response.item.unwrap().title);
    }
    assert_eq!(titles, ["Paprika", "Perfect Blue"]);
}
