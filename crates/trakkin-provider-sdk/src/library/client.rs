use std::time::Duration;

use tonic::{Request, transport::Channel};

use super::{library_service_client::LibraryServiceClient, *};
use crate::{LaunchToken, codec::Wire};

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error(transparent)]
    Provider(#[from] Failure),
    #[error(transparent)]
    Transport(#[from] tonic::Status),
}

#[derive(Clone)]
pub struct Client {
    client: LibraryServiceClient<Channel>,
    token: LaunchToken,
    timeout: Duration,
}

macro_rules! call {
    ($client:ident, $method:ident, $module:ident, $message:expr) => {{
        use $module::Outcome;
        let mut request = Request::new($message);
        $client.token.apply(&mut request);
        request.set_timeout($client.timeout);
        let response = $client.client.$method(request).await?.into_inner();
        match response.outcome {
            Some(Outcome::Result(value)) => Ok(value),
            Some(Outcome::Failure(failure)) => Err(Failure::from_wire(failure)?.into()),
            None => Err(tonic::Status::data_loss("missing library outcome").into()),
        }
    }};
}

impl Client {
    pub fn new(channel: Channel, token: LaunchToken, timeout: Duration) -> Self {
        Self {
            client: LibraryServiceClient::new(channel),
            token,
            timeout,
        }
    }

    pub async fn list_items(
        &mut self,
        source: Key,
        cursor: Option<String>,
    ) -> std::result::Result<ItemPage, ClientError> {
        let source = Some(source);
        call!(
            self,
            list_items,
            list_items_response,
            ListItemsRequest { source, cursor }
        )
    }

    pub async fn lookup(
        &mut self,
        source: Key,
        references: Vec<String>,
    ) -> std::result::Result<Vec<Item>, ClientError> {
        let source = Some(source);
        let items: std::result::Result<Items, ClientError> = call!(
            self,
            lookup,
            lookup_response,
            LookupRequest { source, references }
        );
        Ok(items?.items)
    }

    pub async fn write(
        &mut self,
        source: Key,
        write: Write,
    ) -> std::result::Result<WriteResult, ClientError> {
        call!(
            self,
            write,
            write_response,
            WriteRequest {
                source: Some(source),
                write: Some(write),
            }
        )
    }
}
