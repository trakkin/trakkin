use axum::http::{
    HeaderValue,
    header::{CACHE_CONTROL, CONTENT_SECURITY_POLICY, REFERRER_POLICY, X_CONTENT_TYPE_OPTIONS},
};
use tower_http::set_header::SetResponseHeaderLayer;

type HeaderLayer = SetResponseHeaderLayer<HeaderValue>;

/// Keeps other sites from framing the app, changing where its links lead or learning its
/// addresses. Forms can only be sent to the app itself and to `form_origins`.
/// A response with a stricter content security policy keeps its own.
pub fn security_headers(form_origins: &[&str]) -> (HeaderLayer, HeaderLayer, HeaderLayer) {
    let forms = [&["'self'"], form_origins].concat().join(" ");
    let policy = format!("base-uri 'none'; frame-ancestors 'none'; form-action {forms}");
    (
        SetResponseHeaderLayer::overriding(
            REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ),
        SetResponseHeaderLayer::overriding(
            X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ),
        SetResponseHeaderLayer::if_not_present(
            CONTENT_SECURITY_POLICY,
            policy.try_into().expect("origins are valid header text"),
        ),
    )
}

/// Keeps responses out of every cache unless they say how to cache them.
pub fn no_store() -> HeaderLayer {
    SetResponseHeaderLayer::if_not_present(CACHE_CONTROL, HeaderValue::from_static("no-store"))
}

#[cfg(test)]
mod tests {
    use axum::{Router, body::Body, http::Request, routing::get};
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn responses_keep_their_own_policy_and_caching() {
        let router = Router::new()
            .route("/page", get(async || "page"))
            .route(
                "/image",
                get(async || {
                    let headers = [
                        (CONTENT_SECURITY_POLICY, "default-src 'none'"),
                        (CACHE_CONTROL, "private, max-age=60"),
                    ];
                    (headers, "image")
                }),
            )
            .layer(no_store())
            .layer(security_headers(&["https://accounts.example"]));
        let default = "base-uri 'none'; frame-ancestors 'none'; \
                       form-action 'self' https://accounts.example";
        for (path, policy, caching) in [
            ("/page", default, "no-store"),
            ("/image", "default-src 'none'", "private, max-age=60"),
        ] {
            let request = Request::get(path).body(Body::empty()).unwrap();
            let response = router.clone().oneshot(request).await.unwrap();
            let headers = response.headers();
            assert_eq!(headers[CONTENT_SECURITY_POLICY], policy);
            assert_eq!(headers[CACHE_CONTROL], caching);
            assert_eq!(headers[X_CONTENT_TYPE_OPTIONS], "nosniff");
            assert_eq!(headers[REFERRER_POLICY], "no-referrer");
        }
    }
}
