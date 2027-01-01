use std::{
    collections::{BTreeSet, HashMap},
    io,
    net::IpAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};

use oci_client::{
    Client, Reference,
    client::{ClientConfig, ClientProtocol},
    errors::{OciDistributionError, OciErrorCode},
    manifest::OciDescriptor,
    secrets::RegistryAuth,
    token_cache::RegistryOperation,
};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWrite;
use url::Url;

const TAG_PAGE: usize = 1000;
const ACCESS_DENIED: &str = "The registry denied access. Check that the repository is public.";

#[derive(Clone)]
pub(crate) struct OciTransport {
    https: Arc<Client>,
    http: Arc<Client>,
    manifests: reqwest::Client,
}

#[derive(Clone, Copy)]
pub(crate) enum RepositoryProtocol {
    Https,
    Http,
}

pub(crate) struct ParsedRepository {
    pub protocol: RepositoryProtocol,
    pub reference: String,
}

struct BoundedBuffer {
    bytes: Vec<u8>,
    maximum: usize,
}

pub(crate) fn valid_digest(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|digest| {
        digest.len() == 64
            && digest
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
    })
}

impl Default for OciTransport {
    fn default() -> Self {
        Self::with_root_certificates(Vec::new())
            .expect("default OCI transport configuration is valid")
    }
}

impl OciTransport {
    pub fn with_root_certificates(
        certificates: Vec<oci_client::client::Certificate>,
    ) -> Result<Self, String> {
        let mut manifests = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(std::time::Duration::from_secs(5))
            .timeout(std::time::Duration::from_secs(30));
        for certificate in &certificates {
            let root = match certificate.encoding {
                oci_client::client::CertificateEncoding::Der => {
                    reqwest::Certificate::from_der(&certificate.data)
                }
                oci_client::client::CertificateEncoding::Pem => {
                    reqwest::Certificate::from_pem(&certificate.data)
                }
            }
            .map_err(|error| error.to_string())?;
            manifests = manifests.add_root_certificate(root);
        }
        Ok(Self {
            https: Arc::new(Client::new(ClientConfig {
                // GitLab signs in through its main host.
                trusted_token_origins: HashMap::from([(
                    "registry.gitlab.com".into(),
                    vec![Url::parse("https://gitlab.com").expect("GitLab URL is valid")],
                )]),
                extra_root_certificates: certificates,
                connect_timeout: Some(std::time::Duration::from_secs(5)),
                read_timeout: Some(std::time::Duration::from_secs(30)),
                ..Default::default()
            })),
            http: Arc::new(Client::new(ClientConfig {
                protocol: ClientProtocol::Http,
                connect_timeout: Some(std::time::Duration::from_secs(5)),
                read_timeout: Some(std::time::Duration::from_secs(30)),
                ..Default::default()
            })),
            manifests: manifests.build().map_err(|error| error.to_string())?,
        })
    }

    pub fn client(&self, protocol: RepositoryProtocol) -> &Client {
        match protocol {
            RepositoryProtocol::Https => &self.https,
            RepositoryProtocol::Http => &self.http,
        }
    }

    pub async fn list_tags(
        &self,
        repository: &ParsedRepository,
        maximum: usize,
    ) -> Result<BTreeSet<String>, String> {
        let reference = repository
            .reference
            .parse::<Reference>()
            .map_err(|error| error.to_string())?;
        let mut tags = BTreeSet::new();
        let mut last = None;
        loop {
            let page = self
                .client(repository.protocol)
                .list_tags(
                    &reference,
                    &RegistryAuth::Anonymous,
                    Some(TAG_PAGE),
                    last.as_deref(),
                )
                .await
                .map_err(registry_error)?
                .tags;
            last = page.last().cloned();
            let known = tags.len();
            tags.extend(page);
            if tags.len() == known {
                return Ok(tags);
            }
            if tags.len() > maximum {
                return Err(format!("The repository has more than {maximum} tags."));
            }
        }
    }

    pub async fn pull_manifest(
        &self,
        repository: &ParsedRepository,
        digest: &str,
        maximum: usize,
        media_type: &str,
    ) -> Result<Vec<u8>, String> {
        let bytes = self
            .fetch_document(
                repository,
                digest,
                maximum,
                media_type,
                &format!("manifests/{digest}"),
            )
            .await?
            .ok_or("OCI manifest not found")?;
        if format!("sha256:{}", hex::encode(Sha256::digest(&bytes))) != digest {
            return Err("OCI manifest digest mismatch".into());
        }
        Ok(bytes)
    }

    pub async fn referrers(
        &self,
        repository: &ParsedRepository,
        digest: &str,
        maximum: usize,
    ) -> Result<Vec<u8>, String> {
        let accept = oci_client::manifest::OCI_IMAGE_INDEX_MEDIA_TYPE;
        if let Some(bytes) = self
            .fetch_document(
                repository,
                digest,
                maximum,
                accept,
                &format!("referrers/{digest}"),
            )
            .await?
        {
            return Ok(bytes);
        }
        let tag = digest.replace(':', "-");
        self.fetch_document(
            repository,
            digest,
            maximum,
            accept,
            &format!("manifests/{tag}"),
        )
        .await?
        .ok_or_else(|| "OCI attestation index not found".into())
    }

    async fn fetch_document(
        &self,
        repository: &ParsedRepository,
        digest: &str,
        maximum: usize,
        media_type: &str,
        path: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        use futures_util::StreamExt;
        if !valid_digest(digest) {
            return Err("invalid OCI manifest digest".into());
        }
        let reference = format!("{}@{digest}", repository.reference)
            .parse::<Reference>()
            .map_err(|error| error.to_string())?;
        let token = self
            .client(repository.protocol)
            .auth(
                &reference,
                &RegistryAuth::Anonymous,
                RegistryOperation::Pull,
            )
            .await
            .map_err(registry_error)?;
        let scheme = match repository.protocol {
            RepositoryProtocol::Https => "https",
            RepositoryProtocol::Http => "http",
        };
        let url = format!(
            "{scheme}://{}/v2/{}/{path}",
            reference.resolve_registry(),
            reference.repository()
        );
        let mut request = self
            .manifests
            .get(url)
            .header(reqwest::header::ACCEPT, media_type);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(|error| error.to_string())?;
        match response.status() {
            reqwest::StatusCode::NOT_FOUND => return Ok(None),
            reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN => {
                return Err(ACCESS_DENIED.into());
            }
            _ => {}
        }
        if !response.status().is_success()
            || response
                .content_length()
                .is_some_and(|size| size > maximum as u64)
        {
            return Err("OCI manifest request failed or exceeded its size limit".into());
        }
        let mut stream = response.bytes_stream();
        let mut bytes = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|error| error.to_string())?;
            if chunk.len() > maximum.saturating_sub(bytes.len()) {
                return Err("OCI manifest exceeds its byte limit".into());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(Some(bytes))
    }

    pub async fn pull_blob(
        client: &Client,
        reference: &Reference,
        descriptor: &OciDescriptor,
        maximum: usize,
    ) -> Result<Vec<u8>, String> {
        let size = usize::try_from(descriptor.size).map_err(|_| "invalid OCI blob size")?;
        if size > maximum {
            return Err("OCI blob exceeds byte limit".into());
        }
        let mut writer = BoundedBuffer {
            bytes: Vec::with_capacity(size),
            maximum: size,
        };
        client
            .pull_blob(reference, descriptor, &mut writer)
            .await
            .map_err(registry_error)?;
        if writer.bytes.len() != size
            || format!("sha256:{}", hex::encode(Sha256::digest(&writer.bytes))) != descriptor.digest
        {
            return Err("OCI blob does not match its descriptor".into());
        }
        Ok(writer.bytes)
    }
}

impl AsyncWrite for BoundedBuffer {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if bytes.len() > self.maximum.saturating_sub(self.bytes.len()) {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "OCI blob exceeds its declared size",
            )));
        }
        self.bytes.extend_from_slice(bytes);
        Poll::Ready(Ok(bytes.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

pub(super) fn registry_error(error: OciDistributionError) -> String {
    match error {
        OciDistributionError::UnauthorizedError { .. }
        | OciDistributionError::AuthenticationFailure { .. }
        | OciDistributionError::ServerError {
            code: 401 | 403, ..
        } => ACCESS_DENIED.into(),
        OciDistributionError::RegistryError { envelope, .. }
            if envelope.errors.iter().any(|entry| {
                matches!(
                    entry.code,
                    OciErrorCode::Unauthorized | OciErrorCode::Denied
                )
            }) =>
        {
            ACCESS_DENIED.into()
        }
        OciDistributionError::UntrustedTokenRealm { .. } => {
            "The registry signs in through another host, which is not supported.".into()
        }
        OciDistributionError::RequestError(error) if error.is_timeout() => {
            "The registry took too long to respond.".into()
        }
        OciDistributionError::RequestError(error) if error.is_connect() => {
            "Could not connect to the registry.".into()
        }
        other => format!("Registry request failed: {other}"),
    }
}

pub(crate) fn parse_repository_url(value: &str) -> Result<ParsedRepository, String> {
    let url = Url::parse(value).map_err(|_| "invalid OCI repository URL")?;
    let host = url
        .host_str()
        .filter(|host| {
            !host.is_empty()
                && host.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'.' | b'-')
                })
        })
        .ok_or("invalid OCI registry host")?;
    let protocol = match url.scheme() {
        "https" => RepositoryProtocol::Https,
        "http"
            if host == "localhost"
                || host
                    .parse::<IpAddr>()
                    .is_ok_and(|address| address.is_loopback()) =>
        {
            RepositoryProtocol::Http
        }
        _ => {
            return Err(
                "OCI repositories require HTTPS; HTTP is permitted only on loopback".into(),
            );
        }
    };
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || value.contains([' ', '\r', '\n', '%'])
    {
        return Err("invalid OCI repository URL components".into());
    }
    let path = url
        .path()
        .strip_prefix('/')
        .filter(|path| !path.is_empty() && !path.ends_with('/'))
        .ok_or("missing OCI repository path")?;
    if !path.split('/').all(|part| {
        !part.is_empty()
            && part.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'_' | b'-')
            })
    }) {
        return Err("invalid OCI repository path".into());
    }
    let registry = url
        .port()
        .map_or_else(|| host.into(), |port| format!("{host}:{port}"));
    let reference = format!("{registry}/{path}");
    if value != format!("{}://{reference}", url.scheme()) {
        return Err("OCI repository URL must be canonical".into());
    }
    Ok(ParsedRepository {
        protocol,
        reference,
    })
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncWriteExt;

    use super::*;

    async fn tags_from(
        transport: &OciTransport,
        list: impl Fn(Option<String>) -> Vec<&'static str> + Clone + Send + Sync + 'static,
        maximum: usize,
    ) -> Result<Vec<String>, String> {
        use std::collections::HashMap;

        use axum::{Json, Router, extract::Query, routing::get};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let repository = ParsedRepository {
            protocol: RepositoryProtocol::Http,
            reference: format!("{}/books", listener.local_addr().unwrap()),
        };
        let registry = Router::new().route("/v2/", get(|| async {})).route(
            "/v2/books/tags/list",
            get(
                move |Query(mut query): Query<HashMap<String, String>>| async move {
                    let tags = list(query.remove("last"));
                    Json(serde_json::json!({
                        "name": "books",
                        "tags": (!tags.is_empty()).then_some(tags),
                    }))
                },
            ),
        );
        let server = tokio::spawn(async move { axum::serve(listener, registry).await.unwrap() });
        let tags = transport.list_tags(&repository, maximum).await;
        server.abort();
        tags.map(|tags| tags.into_iter().collect())
    }

    #[tokio::test]
    async fn tags_are_read_from_every_page_whatever_order_the_registry_uses() {
        const PUSHED: [&str; 5] = ["b_v1.0.0", "a_v1.9.0", "a_v1.10.0", "latest", "b_v0.9.0"];
        let paged = |last: Option<String>| {
            let start = last.map_or(0, |last| {
                PUSHED.iter().position(|tag| *tag == last).unwrap() + 1
            });
            PUSHED[start..].iter().copied().take(2).collect()
        };
        let mut expected = PUSHED.map(String::from).to_vec();
        expected.sort();
        let transport = OciTransport::default();
        assert_eq!(tags_from(&transport, paged, 5).await.unwrap(), expected);
        assert!(tags_from(&transport, paged, 4).await.is_err());
        let unpaged = |_| PUSHED.to_vec();
        assert_eq!(tags_from(&transport, unpaged, 5).await.unwrap(), expected);
    }

    #[tokio::test]
    async fn redirected_blob_download_never_forwards_registry_credentials_to_another_origin() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        use axum::{
            Router,
            http::{HeaderMap, StatusCode},
            response::{IntoResponse, Redirect},
            routing::get,
        };
        let payload = b"verified redirected OCI bytes";
        let digest = format!("sha256:{}", hex::encode(Sha256::digest(payload)));
        let target_calls = Arc::new(AtomicUsize::new(0));
        let target_credentials = Arc::new(AtomicBool::new(false));
        let target_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let location = format!(
            "http://localhost:{}/blob",
            target_listener.local_addr().unwrap().port()
        );
        let calls = target_calls.clone();
        let credentials = target_credentials.clone();
        let target = Router::new().route(
            "/blob",
            get(move |headers: HeaderMap| {
                let calls = calls.clone();
                let credentials = credentials.clone();
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    credentials.store(headers.contains_key("authorization"), Ordering::SeqCst);
                    payload.to_vec()
                }
            }),
        );
        let target_server =
            tokio::spawn(async move { axum::serve(target_listener, target).await.unwrap() });
        let registry_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let registry_address = registry_listener.local_addr().unwrap();
        let registry_credentials = Arc::new(AtomicBool::new(false));
        let credentials = registry_credentials.clone();
        let registry = Router::new().route(
            "/v2/maps/blobs/{digest}",
            get(move |headers: HeaderMap| {
                let location = location.clone();
                let credentials = credentials.clone();
                async move {
                    if !headers.contains_key("authorization") {
                        return (
                            StatusCode::UNAUTHORIZED,
                            [("www-authenticate", "Basic realm=\"fixture\"")],
                        )
                            .into_response();
                    }
                    credentials.store(true, Ordering::SeqCst);
                    Redirect::temporary(&location).into_response()
                }
            }),
        );
        let registry_server =
            tokio::spawn(async move { axum::serve(registry_listener, registry).await.unwrap() });
        let transport = OciTransport::default();
        let client = transport.client(RepositoryProtocol::Http);
        let reference: Reference = format!("{registry_address}/maps@{digest}").parse().unwrap();
        client
            .store_auth_if_needed(
                reference.resolve_registry(),
                &RegistryAuth::Basic("fixture-owner".into(), "synthetic-registry-secret".into()),
            )
            .await;
        let bytes = OciTransport::pull_blob(
            client,
            &reference,
            &OciDescriptor {
                digest,
                size: payload.len() as i64,
                media_type: "application/octet-stream".into(),
                ..Default::default()
            },
            payload.len(),
        )
        .await
        .unwrap();
        assert_eq!(bytes, payload);
        assert!(registry_credentials.load(Ordering::SeqCst));
        assert_eq!(target_calls.load(Ordering::SeqCst), 1);
        assert!(!target_credentials.load(Ordering::SeqCst));
        registry_server.abort();
        target_server.abort();
    }

    #[tokio::test]
    async fn blob_buffer_never_allocates_beyond_its_declared_limit() {
        let mut writer = BoundedBuffer {
            bytes: Vec::new(),
            maximum: 4,
        };
        writer.write_all(b"1234").await.unwrap();
        assert!(writer.write_all(b"5").await.is_err());
        assert_eq!(writer.bytes, b"1234");
    }

    #[test]
    fn digests_require_lowercase_sha256() {
        assert!(valid_digest(&format!("sha256:{}", "a".repeat(64))));
        assert!(!valid_digest(&format!("sha256:{}", "A".repeat(64))));
        assert!(!valid_digest(&format!("sha512:{}", "a".repeat(64))));
    }

    #[test]
    fn repository_locations_require_a_registry_and_an_untagged_path() {
        for location in [
            "registry.example/team/data",
            "ftp://registry.example/team/data",
            "https://registry.example/team/data:latest",
            "http://registry.example/team/data",
            "https://user:password@registry.example/team/data",
            "https://registry.example/team/%2e%2e/data",
            "https://registry.example/team/data?token=value",
            "https://registry.example/team/data/",
            "https://registry.example/",
        ] {
            assert!(parse_repository_url(location).is_err());
        }
        assert!(parse_repository_url("https://registry.example/team/data").is_ok());
        assert!(parse_repository_url("http://127.0.0.1:5000/team/data").is_ok());
        assert!(parse_repository_url("http://localhost:5000/team/data").is_ok());
    }
}
