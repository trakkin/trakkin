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
    reserved: &'static [&'static str],
    load: fn(&str) -> Option<EmbeddedFile>,
}

impl Frontend {
    pub fn new(
        public_url: &PublicUrl,
        reserved: &'static [&'static str],
        load: fn(&str) -> Option<EmbeddedFile>,
    ) -> Option<Self> {
        let file = load("index.html")?;
        let template = std::str::from_utf8(&file.data).expect("UTF-8 index.html");
        let index = render(template, public_url.prefix());
        Some(Self {
            hash: Sha256::digest(&index).into(),
            index: index.into(),
            reserved,
            load,
        })
    }

    pub fn serve(&self, path: &str, method: &Method, headers: &HeaderMap) -> Response {
        let Some(name) = self.asset_name(path) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let (data, hash) = if name == "index.html" {
            (self.index.clone(), self.hash)
        } else if let Some(file) = (self.load)(name) {
            (Bytes::from_owner(file.data), file.metadata.sha256_hash())
        } else {
            return StatusCode::NOT_FOUND.into_response();
        };
        respond(name, method, headers, data, hash)
    }

    fn asset_name<'a>(&self, path: &'a str) -> Option<&'a str> {
        let name = path.strip_prefix('/')?;
        let segment = name.split('/').next()?;
        if matches!(segment, "api" | "livez" | "readyz") || self.reserved.contains(&segment) {
            return None;
        }
        // The client router owns deep links. Missing assets must never return the HTML shell.
        if segment == "_app" || name.rsplit('/').next()?.contains('.') {
            Some(name)
        } else {
            Some("index.html")
        }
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

#[cfg(test)]
mod tests {
    use axum::body::to_bytes;

    use super::*;

    #[tokio::test]
    async fn cached_assets_are_revalidated_by_content() {
        let asset = |method: Method, headers: &HeaderMap, data: &'static [u8]| {
            respond(
                "_app/immutable/chunk.js",
                &method,
                headers,
                Bytes::from_static(data),
                Sha256::digest(data).into(),
            )
        };
        let original = b"first";
        let response = asset(Method::GET, &HeaderMap::new(), original);
        assert_eq!(
            response.headers()[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        let tag = response.headers()[header::ETAG].clone();
        let head = asset(Method::HEAD, &HeaderMap::new(), original);
        assert_eq!(
            head.headers()[header::CONTENT_LENGTH],
            original.len().to_string()
        );
        assert!(to_bytes(head.into_body(), 0).await.unwrap().is_empty());
        let mut headers = HeaderMap::new();
        headers.insert(
            header::IF_NONE_MATCH,
            format!("W/{}", tag.to_str().unwrap()).parse().unwrap(),
        );
        let cached = asset(Method::GET, &headers, original);
        assert_eq!(cached.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(cached.headers()[header::ETAG], tag);
        assert!(to_bytes(cached.into_body(), 0).await.unwrap().is_empty());
        let changed = asset(Method::GET, &headers, b"new");
        assert_eq!(changed.status(), StatusCode::OK);
        assert_ne!(changed.headers()[header::ETAG], tag);
    }
}
