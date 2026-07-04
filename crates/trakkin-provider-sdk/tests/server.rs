use std::{future::pending, net::Ipv4Addr};

use tokio::net::TcpListener;
use tokio_stream::iter;
use tonic::{Code, Request, Status};
use trakkin_provider_sdk::{
    Item, ItemStream, LaunchToken, LibraryProvider, Source,
    library::{LibraryServiceClient, ListItemsRequest, ListSourcesRequest},
    serve_provider,
};

struct Shelf;

#[tonic::async_trait]
impl LibraryProvider for Shelf {
    async fn list_sources(&self) -> Result<Vec<Source>, Status> {
        Ok(vec![Source {
            key: "films".to_owned(),
            name: "Films".to_owned(),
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

#[tokio::test]
async fn calls_need_the_launch_token() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let token = LaunchToken::new("secret").unwrap();
    tokio::spawn({
        let token = token.clone();
        async move { serve_provider(listener, &token, Shelf, pending()).await }
    });

    let mut client = LibraryServiceClient::connect(format!("http://{address}"))
        .await
        .unwrap();
    let error = client
        .list_sources(ListSourcesRequest {})
        .await
        .unwrap_err();
    assert_eq!(error.code(), Code::Unauthenticated);

    let mut request = Request::new(ListSourcesRequest {});
    token.apply(&mut request);
    let sources = client
        .list_sources(request)
        .await
        .unwrap()
        .into_inner()
        .sources;

    let mut request = Request::new(ListItemsRequest {
        source: sources[0].key.clone(),
    });
    token.apply(&mut request);
    let mut items = client.list_items(request).await.unwrap().into_inner();
    let mut titles = Vec::new();
    while let Some(response) = items.message().await.unwrap() {
        titles.push(response.item.unwrap().title);
    }
    assert_eq!(titles, ["Paprika", "Perfect Blue"]);
}
