use std::time::Duration;

use tonic::transport::Channel;

use super::{ConfigurationField, ConfigurationValue, Source};
use crate::{
    LaunchToken,
    common::ClientError,
    wire::{
        call,
        trakkin::control::v1::{
            DescribeConnectionRequest, DiscoverSourcesRequest, OpenConnectionRequest,
            control_service_client::ControlServiceClient, describe_connection_response,
            discover_sources_response, open_connection_response,
        },
    },
};

#[derive(Clone)]
pub struct Client {
    client: ControlServiceClient<Channel>,
    token: LaunchToken,
    timeout: Duration,
}

impl Client {
    pub fn new(channel: Channel, token: LaunchToken, timeout: Duration) -> Self {
        Self {
            client: ControlServiceClient::new(channel),
            token,
            timeout,
        }
    }

    pub async fn describe_connection(&mut self) -> Result<Vec<ConfigurationField>, ClientError> {
        let description = call!(
            self,
            describe_connection,
            describe_connection_response,
            DescribeConnectionRequest {}
        )?;
        Ok(description.fields)
    }

    pub async fn open_connection(
        &mut self,
        settings: Vec<ConfigurationValue>,
    ) -> Result<(), ClientError> {
        call!(
            self,
            open_connection,
            open_connection_response,
            OpenConnectionRequest { settings }
        )
    }

    pub async fn discover_sources(&mut self) -> Result<Vec<Source>, ClientError> {
        let sources = call!(
            self,
            discover_sources,
            discover_sources_response,
            DiscoverSourcesRequest {}
        )?;
        Ok(sources.sources)
    }
}
