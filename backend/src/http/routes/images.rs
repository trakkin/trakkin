use axum::{
    Extension, Router,
    body::Body,
    extract::State,
    http::{
        HeaderValue,
        header::{
            CONTENT_LENGTH, CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG, X_CONTENT_TYPE_OPTIONS,
        },
    },
    response::Response,
    routing::get,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use trakkin_provider_sdk::control::Image;
use trakkin_web::ApiPath;
use utoipa::openapi::schema::{KnownFormat, ObjectBuilder, SchemaFormat, Type};
use uuid::Uuid;

use super::catalog::decode_item_key;
use crate::{
    http::{
        error::{HttpError, ProviderProblem},
        state::HttpState,
    },
    models::{auth::User, catalog::ArtworkShape},
    services::images::ReadImage,
};

struct ImageBody;

#[derive(Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Path)]
pub(super) struct ArtworkPath {
    /// Library that contains the item.
    library_id: Uuid,
    /// Hex-encoded UTF-8 item key. For example, `42` becomes `3432`.
    item_key: String,
    /// Shape of the picture.
    #[param(inline)]
    shape: ArtworkShape,
}

impl utoipa::PartialSchema for ImageBody {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        ObjectBuilder::new()
            .schema_type(Type::String)
            .description(Some(
                "A JPEG, PNG, WebP or GIF image. Read `Content-Type` to determine the format.",
            ))
            .format(Some(SchemaFormat::KnownFormat(KnownFormat::Binary)))
            .into()
    }
}

impl utoipa::ToSchema for ImageBody {}

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route(
            "/api/v1/providers/{provider_id}/icon",
            get(get_provider_icon),
        )
        .route(
            "/api/v1/connections/{connection_id}/icon",
            get(get_connection_icon),
        )
        .route("/api/v1/libraries/{library_id}/icon", get(get_library_icon))
        .route(
            "/api/v1/libraries/{library_id}/items/{item_key}/artwork/{shape}",
            get(get_item_artwork),
        )
}

#[utoipa::path(
    get, path = "/api/v1/providers/{provider_id}/icon",
    tag = "providers",
    summary = "Fetch a provider's icon",
    description = "Returns the picture embedded in the installed release.",
    params(
        ("provider_id" = String, Path, description = "Provider ID in the form `<source UUID>/<published ID>`.")
    ),
    responses(
        (status = 200, description = "The icon.", body = ImageBody, content_type = "*/*"),
        (status = 404, description = "The provider is not installed or has no icon.", body = ProviderProblem)
    )
)]
pub(super) async fn get_provider_icon(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(provider_id): ApiPath<String>,
) -> Result<Response, HttpError> {
    read(&state, &user, ReadImage::ProviderIcon(provider_id)).await
}

#[utoipa::path(
    get, path = "/api/v1/connections/{connection_id}/icon",
    tag = "connections",
    summary = "Fetch a connection's icon",
    params(
        ("connection_id" = Uuid, Path, description = "Connection ID.")
    ),
    responses(
        (status = 200, description = "The icon.", body = ImageBody, content_type = "*/*"),
        (status = 400, description = "The connection ID is invalid.", body = ProviderProblem),
        (status = 404, description = "The connection was not found or has no icon.", body = ProviderProblem),
        (status = 409, description = "The connection cannot serve images right now.", body = ProviderProblem),
        (status = 502, description = "The provider returned an invalid image.", body = ProviderProblem)
    )
)]
pub(super) async fn get_connection_icon(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(connection_id): ApiPath<Uuid>,
) -> Result<Response, HttpError> {
    read(&state, &user, ReadImage::ConnectionIcon(connection_id)).await
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/icon",
    tag = "catalog",
    summary = "Fetch a library's icon",
    params(
        ("library_id" = Uuid, Path, description = "ID of the library returned by the connection's sources endpoint.")
    ),
    responses(
        (status = 200, description = "The icon.", body = ImageBody, content_type = "*/*"),
        (status = 400, description = "The library ID is invalid.", body = ProviderProblem),
        (status = 404, description = "The library was not found or has no icon.", body = ProviderProblem),
        (status = 409, description = "The connection cannot serve images right now.", body = ProviderProblem),
        (status = 502, description = "The provider returned an invalid image.", body = ProviderProblem)
    )
)]
pub(super) async fn get_library_icon(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(library_id): ApiPath<Uuid>,
) -> Result<Response, HttpError> {
    read(&state, &user, ReadImage::LibraryIcon(library_id)).await
}

#[utoipa::path(
    get, path = "/api/v1/libraries/{library_id}/items/{item_key}/artwork/{shape}",
    tag = "catalog",
    summary = "Fetch a picture of an item",
    description = "The item's `artwork` contains ready-to-use paths for the shapes that exist.",
    params(ArtworkPath),
    responses(
        (status = 200, description = "The picture.", body = ImageBody, content_type = "*/*"),
        (status = 400, description = "The item key or shape is invalid.", body = ProviderProblem),
        (status = 404, description = "The item was not found or has no picture of this shape.", body = ProviderProblem),
        (status = 409, description = "The connection cannot serve images right now.", body = ProviderProblem),
        (status = 502, description = "The provider returned an invalid image.", body = ProviderProblem)
    )
)]
pub(super) async fn get_item_artwork(
    State(state): State<HttpState>,
    Extension(user): Extension<User>,
    ApiPath(path): ApiPath<ArtworkPath>,
) -> Result<Response, HttpError> {
    let command = ReadImage::ItemArtwork {
        library_id: path.library_id,
        item_key: decode_item_key(&path.item_key)?,
        shape: path.shape,
    };
    read(&state, &user, command).await
}

async fn read(state: &HttpState, user: &User, command: ReadImage) -> Result<Response, HttpError> {
    let image = state.application.images.read(user.id, command).await?;
    respond(image)
}

fn respond(image: Image) -> Result<Response, HttpError> {
    let header = |value: &str| {
        HeaderValue::from_str(value)
            .map_err(|_| HttpError::invalid_provider_data("image content type is invalid"))
    };
    let digest = hex::encode(Sha256::digest(&image.content));
    let headers = [
        (CONTENT_TYPE, header(&image.content_type)?),
        (CONTENT_LENGTH, HeaderValue::from(image.content.len())),
        (
            CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; sandbox"),
        ),
        (ETAG, header(&format!("\"{digest}\""))?),
        (X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
    ];
    let mut response = Response::new(Body::from(image.content));
    response.headers_mut().extend(headers);
    Ok(response)
}
