use futures_util::future::BoxFuture;
use tokio::sync::OwnedSemaphorePermit;
use trakkin_provider_sdk::{
    ClientError,
    control::{
        self, AuthenticationMethod, AuthenticationProgress, CancelAuthenticationRequest,
        ConfigurationField, ConnectionConfiguration, ContinueAuthenticationRequest,
        DiscoverLibrariesResult, FieldProblem, Health, Image, Key, OpenConnectionResult,
        ReadImageRequest, Secrets, Session, StartAuthenticationRequest,
    },
    library,
};
use uuid::Uuid;

use super::{
    ProviderProcessError,
    child::{ImageClient, ProcessIdentity, ProviderChild, Retirement},
    transport::ProviderChannel,
};

/// What the provider answered. The outer error means that it didn't.
pub type Answer<T> = Result<control::Result<T>, ProviderProcessError>;

pub type ProviderLibraryClient = library::Client<ProviderChannel>;

pub struct ConnectionSchema {
    pub fields: Vec<ConfigurationField>,
    pub authentication_methods: Vec<AuthenticationMethod>,
}

pub struct ProviderProcess {
    child: ProviderChild,
    account_keys: Vec<Key>,
}

#[derive(Clone)]
pub struct ImageReader {
    client: ImageClient,
}

impl ProviderProcess {
    pub(super) fn new(child: ProviderChild) -> Self {
        Self {
            child,
            account_keys: Vec::new(),
        }
    }

    pub fn identity(&self) -> &ProcessIdentity {
        self.child.identity()
    }

    pub fn artifact_id(&self) -> Uuid {
        self.child.artifact_id()
    }

    pub(crate) fn exited(&mut self) -> bool {
        self.child.exited()
    }

    pub(crate) fn take_session(&mut self) -> Session {
        self.child.take_session()
    }

    pub fn library_client(&self) -> ProviderLibraryClient {
        self.child.library_client()
    }

    pub fn image_reader(&self) -> ImageReader {
        ImageReader {
            client: self.child.image_client(),
        }
    }

    pub async fn health(&mut self) -> Result<Health, ProviderProcessError> {
        self.child
            .client()
            .health()
            .await
            .map_err(|error| ProviderProcessError::control("Health", error))
    }

    pub fn connection_schema(&self) -> BoxFuture<'static, Answer<ConnectionSchema>> {
        let mut client = self.child.control_client();
        Box::pin(async move {
            let fields = match answer("DescribeConnection", client.describe_connection().await)? {
                Ok(fields) => fields,
                Err(failure) => return Ok(Err(failure)),
            };
            let methods = answer(
                "ListAuthenticationMethods",
                client.list_authentication_methods().await,
            )?;
            Ok(methods.map(|authentication_methods| ConnectionSchema {
                fields,
                authentication_methods,
            }))
        })
    }

    pub async fn validate_connection(
        &mut self,
        configuration: ConnectionConfiguration<Secrets>,
    ) -> Answer<Vec<FieldProblem>> {
        let client = self.child.client();
        answer(
            "ValidateConnection",
            client.validate_connection(configuration).await,
        )
    }

    pub async fn start_authentication(
        &mut self,
        request: StartAuthenticationRequest<Secrets>,
    ) -> Answer<AuthenticationProgress> {
        let client = self.child.client();
        answer(
            "StartAuthentication",
            client.start_authentication(request).await,
        )
    }

    pub async fn continue_authentication(
        &mut self,
        request: ContinueAuthenticationRequest<Secrets>,
    ) -> Answer<AuthenticationProgress> {
        let client = self.child.client();
        answer(
            "ContinueAuthentication",
            client.continue_authentication(request).await,
        )
    }

    pub async fn cancel_authentication(
        &mut self,
        request: CancelAuthenticationRequest<Secrets>,
    ) -> Answer<()> {
        let client = self.child.client();
        answer(
            "CancelAuthentication",
            client.cancel_authentication(request).await,
        )
    }

    pub async fn open_connection(
        &mut self,
        configuration: ConnectionConfiguration<Secrets>,
    ) -> Answer<OpenConnectionResult> {
        let client = self.child.client();
        let opened = answer(
            "OpenConnection",
            client.open_connection(configuration).await,
        )?;
        if let Ok(opened) = &opened {
            self.account_keys = opened
                .accounts
                .iter()
                .map(|account| account.key.clone())
                .collect();
        }
        Ok(opened)
    }

    pub async fn discover_libraries(&mut self) -> Answer<DiscoverLibrariesResult> {
        if self.account_keys.is_empty() {
            return Err(ProviderProcessError::ConnectionNotOpen);
        }
        let client = self.child.client();
        answer(
            "DiscoverLibraries",
            client.discover_libraries(&self.account_keys).await,
        )
    }

    pub async fn retire(self) -> Result<Retirement, ProviderProcessError> {
        self.child.retire().await
    }
}

impl ImageReader {
    pub(crate) async fn reserve(&self) -> Result<OwnedSemaphorePermit, ProviderProcessError> {
        self.client
            .reserve()
            .await
            .map_err(|error| ProviderProcessError::control("ReadImage", error))
    }

    pub(crate) async fn read(
        &mut self,
        permit: &OwnedSemaphorePermit,
        request: ReadImageRequest,
    ) -> Answer<Image> {
        answer("ReadImage", self.client.read(permit, request).await)
    }
}

fn answer<T>(operation: &'static str, result: Result<T, ClientError>) -> Answer<T> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(ClientError::Provider(failure)) => Ok(Err(failure)),
        Err(error) => Err(ProviderProcessError::control(operation, error)),
    }
}
