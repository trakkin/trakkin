use std::{future::Future, pin::Pin};

use trakkin_provider_sdk::control::MAXIMUM_IMAGE_BYTES;
use uuid::Uuid;

use crate::{
    adapters::{
        contract::{AdapterCallError, AdapterImage, ReadAdapterImage},
        provider::AdapterProcess,
        sessions::{ProcessSessionRegistry, SessionAdmissionError},
    },
    error::{ApplicationError, IntoApplicationError},
    models::catalog::ArtworkShape,
    storage::images::{ImageAccessError, ImageTarget, PostgresImageRepository},
};

pub type ImageFuture<'a> =
    Pin<Box<dyn Future<Output = Result<AdapterImage, ApplicationError>> + Send + 'a>>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReadImage {
    ProviderIcon(String),
    ConnectionIcon(Uuid),
    SourceIcon(Uuid),
    ItemArtwork {
        source_id: Uuid,
        item_key: String,
        shape: ArtworkShape,
    },
}

pub struct ImageService {
    repository: PostgresImageRepository,
    sessions: ProcessSessionRegistry<AdapterProcess>,
}

#[derive(Debug)]
enum ImageServiceError {
    Admission(SessionAdmissionError),
    Access(ImageAccessError),
    Rejected(AdapterCallError),
    Adapter,
}

pub trait ImageInteraction: Send + Sync {
    fn read_image(&self, user_id: Uuid, command: ReadImage) -> ImageFuture<'_>;
}

impl ImageInteraction for ImageService {
    fn read_image(&self, user_id: Uuid, command: ReadImage) -> ImageFuture<'_> {
        Box::pin(async move {
            match command {
                ReadImage::ProviderIcon(provider_id) => self
                    .repository
                    .provider_icon(&provider_id)
                    .await
                    .map_err(ImageServiceError::Access),
                ReadImage::ConnectionIcon(connection_id) => {
                    self.read_target(|| self.repository.connection_icon(user_id, connection_id))
                        .await
                }
                ReadImage::SourceIcon(source_id) => {
                    self.read_target(|| self.repository.source_icon(user_id, source_id))
                        .await
                }
                ReadImage::ItemArtwork {
                    source_id,
                    item_key,
                    shape,
                } => {
                    self.read_target(|| {
                        self.repository
                            .item_artwork(user_id, source_id, &item_key, shape)
                    })
                    .await
                }
            }
            .map_err(IntoApplicationError::into_application_error)
        })
    }
}

impl ImageService {
    pub fn new(
        repository: PostgresImageRepository,
        sessions: ProcessSessionRegistry<AdapterProcess>,
    ) -> Self {
        Self {
            repository,
            sessions,
        }
    }

    async fn read_target<F: Future<Output = Result<ImageTarget, ImageAccessError>>>(
        &self,
        resolve: impl Fn() -> F,
    ) -> Result<AdapterImage, ImageServiceError> {
        let target = resolve().await?;
        let connection_id = target.access.connection_id;
        let access = self
            .sessions
            .read(connection_id)
            .await
            .map_err(ImageServiceError::Admission)?;
        let (mut reader, retired) = access
            .ready(
                &target.access.provider,
                target.access.artifact,
                AdapterProcess::image_reader,
            )
            .await
            .map_err(ImageServiceError::Admission)?;
        drop(access);
        let unavailable = || ImageServiceError::Admission(SessionAdmissionError::Unavailable);
        let permit = tokio::select! {
            biased;
            () = retired.cancelled() => return Err(unavailable()),
            permit = reader.reserve() => permit.map_err(|_| unavailable())?,
        };
        let _access = self
            .sessions
            .read(connection_id)
            .await
            .map_err(ImageServiceError::Admission)?;
        if retired.is_cancelled() {
            return Err(unavailable());
        }
        if resolve().await? != target {
            return Err(ImageAccessError::Changed.into());
        }
        self.sessions
            .require_artifact(&target.access.provider, target.access.artifact)
            .await
            .map_err(ImageServiceError::Admission)?;
        let command = ReadAdapterImage {
            image: target.image.clone(),
            maximum_bytes: MAXIMUM_IMAGE_BYTES,
        };
        let image = tokio::select! {
            biased;
            () = retired.cancelled() => return Err(unavailable()),
            image = reader.read_reserved(&permit, command) => image,
        }.map_err(|_| ImageServiceError::Adapter)?
            .map_err(|error| {
                tracing::warn!(connection.id = %connection_id, provider.operation = "ReadImage", failure.category = ?error.kind, failure.retry = ?error.retry, "provider rejected image read");
                ImageServiceError::Rejected(error)
            })?;
        self.sessions
            .require_artifact(&target.access.provider, target.access.artifact)
            .await
            .map_err(ImageServiceError::Admission)?;
        // A rescan can revoke access while the image is still in flight.
        if resolve().await? != target {
            return Err(ImageAccessError::Changed.into());
        }
        Ok(image)
    }
}

impl From<ImageAccessError> for ImageServiceError {
    fn from(error: ImageAccessError) -> Self {
        Self::Access(error)
    }
}

impl IntoApplicationError for ImageServiceError {
    fn into_application_error(self) -> ApplicationError {
        match self {
            Self::Admission(error) => error.into_application_error(),
            Self::Access(error) => error.into_application_error(),
            Self::Rejected(error) => error.into_application_error(),
            Self::Adapter => ApplicationError::internal("image adapter operation failed"),
        }
    }
}
