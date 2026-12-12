use axum::{
    body::{Body, Bytes},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::prelude::{BASE64_STANDARD, Engine as _};
use rust_embed::EmbeddedFile;
use sha2::{Digest, Sha256};

use crate::PublicUrl;

const BASE: &str = "/__TRAKKIN_BASE__";

#[derive(Clone)]
pub struct Frontend {
    index: Bytes,
    hash: [u8; 32],
    load: fn(&str) -> Option<EmbeddedFile>,
}

impl Frontend {
    pub fn new(public_url: &PublicUrl, load: fn(&str) -> Option<EmbeddedFile>) -> Option<Self> {
        let file = load("index.html")?;
        let template = std::str::from_utf8(&file.data).expect("UTF-8 index.html");
        let index = render(template, public_url.prefix());
        Some(Self {
            hash: Sha256::digest(&index).into(),
            index: index.into(),
            load,
        })
    }

    pub fn serve(&self, name: &str, method: &Method, headers: &HeaderMap) -> Response {
        let (data, hash) = if name == "index.html" {
            (self.index.clone(), self.hash)
        } else if let Some(file) = (self.load)(name) {
            (Bytes::from_owner(file.data), file.metadata.sha256_hash())
        } else {
            return StatusCode::NOT_FOUND.into_response();
        };
        respond(name, method, headers, data, hash)
    }
}

fn render(template: &str, prefix: &str) -> String {
    let script = template
        .split_once("<script>")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .map(|(script, _)| script)
        .expect("SvelteKit startup script");
    // SvelteKit hashed the script before we knew where the app would be mounted.
    let hash = |script: &str| BASE64_STANDARD.encode(Sha256::digest(script));
    template
        .replace(&hash(script), &hash(&script.replace(BASE, prefix)))
        .replace(BASE, prefix)
}

fn respond(
    name: &str,
    method: &Method,
    request: &HeaderMap,
    data: Bytes,
    hash: [u8; 32],
) -> Response {
    let tag = format!("\"{}\"", hex::encode(hash));
    let cache = if name.starts_with("_app/immutable/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let headers = [(header::ETAG, tag.as_str()), (header::CACHE_CONTROL, cache)];
    let matches = request
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|value| value == "*" || value.strip_prefix("W/").unwrap_or(value) == tag);
    if matches {
        return (StatusCode::NOT_MODIFIED, headers).into_response();
    }

    let mime = mime_guess::from_path(name).first_or_octet_stream();
    let length = data.len();
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from(data)
    };
    let mut response =
        (headers, [(header::CONTENT_TYPE, mime.essence_str())], body).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_LENGTH, length.into());
    response.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}
