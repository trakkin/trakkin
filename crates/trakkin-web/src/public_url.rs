use axum::{Router, extract::RawQuery, response::Redirect, routing::get};
use url::{Url, form_urlencoded::Serializer};

use crate::{LIVE_PATH, READY_PATH};

#[derive(Clone, Default)]
pub struct PublicUrl(Option<Url>);

impl PublicUrl {
    pub fn parse(value: &str) -> Option<Self> {
        let url = Url::parse(value).ok()?;
        // Url::parse silently removes dot segments. The cookie path must match what was configured.
        let (_, rest) = value.split_once("://")?;
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        if !url.has_host()
            || !matches!(url.scheme(), "http" | "https")
            || url.fragment().is_some()
            || url.query().is_some()
            || authority.is_empty()
            || authority.contains(['@', '\\'])
            || value.bytes().any(|b| b.is_ascii_control() || b == b' ')
            || url.path().strip_prefix('/') != Some(path)
            || url.path().contains("//")
            || !path
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/-._~".contains(&b))
        {
            return None;
        }
        Some(Self(Some(url)))
    }

    pub fn configured(&self) -> Option<&Url> {
        self.0.as_ref()
    }

    pub fn origin(&self) -> Option<String> {
        self.configured()
            .map(|url| url.origin().ascii_serialization())
    }

    pub fn secure_cookies(&self) -> bool {
        self.configured().is_none_or(|url| url.scheme() == "https")
    }

    pub fn prefix(&self) -> &str {
        self.configured()
            .map_or("", |url| url.path().trim_end_matches('/'))
    }

    pub fn path(&self, path: &str) -> String {
        format!("{}{path}", self.prefix())
    }

    pub fn base(&self) -> Option<&str> {
        self.configured()
            .map(|url| url.as_str().trim_end_matches('/'))
    }

    pub fn href(&self, path: &str, params: &[(&str, &str)]) -> String {
        with_query(self.path(path), params)
    }

    pub fn absolute(&self, path: &str) -> Option<String> {
        Some(format!("{}{path}", self.base()?))
    }

    pub fn mount<S: Clone + Send + Sync + 'static>(&self, router: Router<S>) -> Router<S> {
        let prefix = self.prefix();
        if prefix.is_empty() {
            return router;
        }
        let root = self.path("/");
        let mounted = Router::new().nest(&root, router);
        if matches!(prefix, LIVE_PATH | READY_PATH) {
            return mounted;
        }
        mounted.route(
            prefix,
            get(async move |RawQuery(query): RawQuery| {
                let mut location = root;
                if let Some(query) = query {
                    location.push('?');
                    location.push_str(&query);
                }
                Redirect::permanent(&location)
            }),
        )
    }
}

pub fn with_query(mut path: String, params: &[(&str, &str)]) -> String {
    if params.is_empty() {
        return path;
    }
    path.push('?');
    let start = path.len();
    Serializer::for_suffix(path, start)
        .extend_pairs(params)
        .finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_root_and_nested_public_urls() {
        assert_eq!(PublicUrl::default().path("/activity"), "/activity");
        for (base, prefix) in [
            ("https://example.test", ""),
            ("https://example.test/", ""),
            ("http://trakkin.lan/app", "/app"),
            ("http://127.0.0.1:8725/team/reader/", "/team/reader"),
            ("http://[::1]:8725/a-1/b_c.~", "/a-1/b_c.~"),
        ] {
            let url = PublicUrl::parse(base).unwrap();
            assert_eq!(url.prefix(), prefix);
            assert_eq!(url.path("/"), format!("{prefix}/"));
            assert_eq!(url.base(), Some(base.trim_end_matches('/')));
            assert_eq!(
                url.absolute("/login").unwrap(),
                format!("{}/login", base.trim_end_matches('/'))
            );
            assert_eq!(
                url.href("/entity", &[("q", "a & b")]),
                format!("{prefix}/entity?q=a+%26+b")
            );
        }
    }

    #[test]
    fn rejects_ambiguous_mounts() {
        for base in [
            "",
            "/preview",
            "https:///video",
            "https://example.test/:runner",
            "file://example.test/app",
            "ftp://localhost/app",
            "https://user@example.test/app",
            "https://@example.test/app",
            "https://example.test/app?",
            "https://example.test/app#fragment",
            "https://example.test/app//child",
            "https://example.test//",
            "https://example.test//other.example",
            "https://example.test/a/../b",
            "https://example.test/./b",
            "https://example.test/%2e%2e",
            "https://example.test/a%2fb",
            "https://example.test/a\\b",
            "https://example.test/a;Domain=example.test",
            "https://example.test/{route}",
            "https://example.test/\"><script>",
            "https://example.test/\napp",
        ] {
            assert!(PublicUrl::parse(base).is_none(), "{base}");
        }
    }
}
