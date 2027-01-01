use axum::{
    Json,
    extract::{FromRequest, FromRequestParts, Path, Query, Request},
    http::{StatusCode, request::Parts},
};
use serde::de::DeserializeOwned;

use crate::Problem;

pub struct JsonBody<T>(pub T);

pub struct ApiPath<T>(pub T);

pub struct ApiQuery<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for JsonBody<T> {
    type Rejection = Problem;

    async fn from_request(request: Request, state: &S) -> Result<Self, Problem> {
        match Json::from_request(request, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(error) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => Err(Problem::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "body_too_large",
                "The request body is too large.",
            )),
            Err(_) => Err(Problem::invalid_request("The request body is invalid.")),
        }
    }
}

impl<S: Send + Sync, T: DeserializeOwned + Send> FromRequestParts<S> for ApiPath<T> {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Problem> {
        let Path(value) = Path::from_request_parts(parts, state)
            .await
            .map_err(|_| Problem::invalid_request("The path is invalid."))?;
        Ok(Self(value))
    }
}

impl<S: Send + Sync, T: DeserializeOwned> FromRequestParts<S> for ApiQuery<T> {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Problem> {
        let Query(value) = Query::from_request_parts(parts, state)
            .await
            .map_err(|_| Problem::invalid_request("The query parameters are invalid."))?;
        Ok(Self(value))
    }
}

#[cfg(test)]
mod tests {
    use axum::{
        Router,
        body::{Body, to_bytes},
        extract::DefaultBodyLimit,
        routing::post,
    };
    use serde::Deserialize;
    use serde_json::Value;
    use tower::ServiceExt;

    use super::*;
    use crate::api_fallback;

    #[derive(Deserialize)]
    struct Page {
        limit: u32,
    }

    #[tokio::test]
    async fn rejected_requests_report_the_same_problem_to_clients_and_middleware() {
        let handler = async |ApiPath(id): ApiPath<u32>,
                             ApiQuery(page): ApiQuery<Page>,
                             JsonBody(body): JsonBody<String>| {
            format!("{id} {} {body}", page.limit)
        };
        let router = api_fallback(Router::new().route("/api/v1/{id}/page", post(handler)))
            .layer(DefaultBodyLimit::max(8));
        for (path, body, status, code) in [
            ("/api", "", 404, "not_found"),
            ("/api/", "", 404, "not_found"),
            ("/api/v1/missing", "", 404, "not_found"),
            ("/api/v1/1/page?limit=1", "", 405, "method_not_allowed"),
            ("/api/v1/x/page?limit=1", "null", 400, "invalid_request"),
            ("/api/v1/1/page?limit=x", "null", 400, "invalid_request"),
            ("/api/v1/1/page?limit=1", "null", 400, "invalid_request"),
            (
                "/api/v1/1/page?limit=1",
                r#""oversized""#,
                413,
                "body_too_large",
            ),
        ] {
            let request = if body.is_empty() {
                Request::get(path)
            } else {
                Request::post(path)
            }
            .header("content-type", "application/json")
            .body(Body::from(body))
            .unwrap();
            let response = router.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), status, "{path}");
            let problem = response.extensions().get::<Problem>().unwrap();
            assert_eq!(problem.code(), code, "{path}");
            assert_eq!(problem.status(), status);
            let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(value["code"], code);
            assert_eq!(value["fieldProblems"], serde_json::json!([]));
            assert!(value.get("status").is_none());
        }
    }
}
