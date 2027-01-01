use trakkin_provider_sdk::control::{Image, MAX_IMAGE_BYTES, ReadImageRequest};
use uuid::Uuid;

use crate::{
    adapters::{
        provider::ProviderProcess,
        sessions::{ProcessSessionRegistry, SessionAdmissionError},
    },
    error::ApplicationError,
    models::catalog::ArtworkShape,
    storage::images::{ImageError, ImageStore, ImageTarget},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ReadImage {
    ProviderIcon(String),
    ConnectionIcon(Uuid),
    LibraryIcon(Uuid),
    ItemArtwork {
        library_id: Uuid,
        item_key: String,
        shape: ArtworkShape,
    },
}

#[derive(Clone)]
pub struct ImageService {
    store: ImageStore,
    sessions: ProcessSessionRegistry,
}

impl ImageService {
    pub fn new(store: ImageStore, sessions: ProcessSessionRegistry) -> Self {
        Self { store, sessions }
    }

    pub async fn read(&self, user_id: Uuid, command: ReadImage) -> Result<Image, ApplicationError> {
        match command {
            ReadImage::ProviderIcon(provider_id) => {
                Ok(self.store.provider_icon(&provider_id).await?)
            }
            ReadImage::ConnectionIcon(connection_id) => {
                self.read_target(|| self.store.connection_icon(user_id, connection_id))
                    .await
            }
            ReadImage::LibraryIcon(library_id) => {
                self.read_target(|| self.store.library_icon(user_id, library_id))
                    .await
            }
            ReadImage::ItemArtwork {
                library_id,
                item_key,
                shape,
            } => {
                self.read_target(|| {
                    self.store
                        .item_artwork(user_id, library_id, &item_key, shape)
                })
                .await
            }
        }
    }

    async fn read_target<F: Future<Output = Result<ImageTarget, ImageError>>>(
        &self,
        resolve: impl Fn() -> F,
    ) -> Result<Image, ApplicationError> {
        let target = resolve().await?;
        let connection_id = target.access.connection_id;
        let access = self.sessions.read(connection_id).await?;
        let (mut reader, retired) = access
            .ready(
                &target.access.provider,
                target.access.artifact,
                ProviderProcess::image_reader,
            )
            .await?;
        drop(access);
        let permit = tokio::select! {
            biased;
            () = retired.cancelled() => return Err(SessionAdmissionError::Unavailable.into()),
            permit = reader.reserve() => {
                permit.map_err(|_| SessionAdmissionError::Unavailable)?
            }
        };
        let _access = self.sessions.read(connection_id).await?;
        if retired.is_cancelled() {
            return Err(SessionAdmissionError::Unavailable.into());
        }
        if resolve().await? != target {
            return Err(ImageError::Changed.into());
        }
        self.sessions
            .require_artifact(&target.access.provider, target.access.artifact)
            .await?;
        let request = ReadImageRequest {
            image: target.image.clone(),
            maximum_bytes: MAX_IMAGE_BYTES,
        };
        let image = tokio::select! {
            biased;
            () = retired.cancelled() => return Err(SessionAdmissionError::Unavailable.into()),
            image = reader.read(&permit, request) => image?,
        };
        let image = image.inspect_err(|failure| {
            tracing::warn!(
                connection.id = %connection_id,
                provider.operation = "ReadImage",
                failure.kind = ?failure.kind,
                failure.retryable = failure.retry.is_retryable(),
                "provider refused a request"
            );
        })?;
        self.sessions
            .require_artifact(&target.access.provider, target.access.artifact)
            .await?;
        // A rescan can revoke access while the image is still in flight.
        if resolve().await? != target {
            return Err(ImageError::Changed.into());
        }
        Ok(image)
    }
}
