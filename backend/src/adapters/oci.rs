use std::{collections::BTreeSet, net::IpAddr, sync::Arc, time::Duration};

use oci_client::{
    Client, Reference,
    client::{ClientConfig, ClientProtocol},
    errors::{OciDistributionError, OciErrorCode},
    secrets::RegistryAuth,
};
use url::Url;

const TAG_PAGE: usize = 1000;
const ACCESS_DENIED: &str = "The registry denied access. Check that the repository is public.";

#[derive(Clone)]
pub(crate) struct OciTransport {
    https: Arc<Client>,
    http: Arc<Client>,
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

impl Default for OciTransport {
    fn default() -> Self {
        let client = |protocol| {
            Arc::new(Client::new(ClientConfig {
                protocol,
                connect_timeout: Some(Duration::from_secs(5)),
                read_timeout: Some(Duration::from_secs(30)),
                ..Default::default()
            }))
        };
        Self {
            https: client(ClientProtocol::Https),
            http: client(ClientProtocol::Http),
        }
    }
}

impl OciTransport {
    fn client(&self, protocol: RepositoryProtocol) -> &Client {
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
}

fn registry_error(error: OciDistributionError) -> String {
    match error {
        OciDistributionError::UnauthorizedError { .. }
        | OciDistributionError::AuthenticationFailure(_)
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
    use super::*;

    async fn tags_from(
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
        let tags = OciTransport::default()
            .list_tags(&repository, maximum)
            .await;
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
        assert_eq!(tags_from(paged, 5).await.unwrap(), expected);
        assert!(tags_from(paged, 4).await.is_err());
        assert_eq!(tags_from(|_| PUSHED.to_vec(), 5).await.unwrap(), expected);
    }

    #[test]
    fn repository_locations_reject_credentials_traversal_and_nonlocal_plaintext() {
        for location in [
            "http://registry.example/team/data",
            "https://user:password@registry.example/team/data",
            "https://registry.example/team/%2e%2e/data",
            "https://registry.example/team/data?token=value",
        ] {
            assert!(parse_repository_url(location).is_err());
        }
        assert!(parse_repository_url("https://registry.example/team/data").is_ok());
        assert!(parse_repository_url("http://127.0.0.1:5000/team/data").is_ok());
    }
}
