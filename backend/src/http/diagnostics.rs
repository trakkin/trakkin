use std::time::Duration;

use axum::{
    extract::{MatchedPath, Request},
    http::{HeaderValue, Method},
    middleware::Next,
    response::{IntoResponse, Response},
};
use tower_http::trace::{HttpMakeClassifier, MakeSpan, OnRequest, OnResponse, TraceLayer};
use uuid::Uuid;

use crate::runtime::diagnostics::with_request_id;

#[derive(Clone, Copy)]
pub(super) struct HttpEvents;

impl<Body> MakeSpan<Body> for HttpEvents {
    fn make_span(&mut self, request: &axum::http::Request<Body>) -> tracing::Span {
        let request_id = request
            .extensions()
            .get::<Uuid>()
            .expect("request ID was assigned");
        let route = request
            .extensions()
            .get::<MatchedPath>()
            .map_or("unmatched", MatchedPath::as_str);
        tracing::info_span!("http.request", request.id = %request_id, http.route = route, http.request.method = %request.method(), http.response.status_code = tracing::field::Empty)
    }
}

impl<Body> OnRequest<Body> for HttpEvents {
    fn on_request(&mut self, request: &axum::http::Request<Body>, _: &tracing::Span) {
        if !matches!(
            *request.method(),
            Method::GET | Method::HEAD | Method::OPTIONS
        ) {
            tracing::info!(event.name = "http.request.started", "User action received");
        }
    }
}

impl<Body> OnResponse<Body> for HttpEvents {
    fn on_response(
        self,
        response: &axum::http::Response<Body>,
        latency: Duration,
        span: &tracing::Span,
    ) {
        let status = response.status().as_u16();
        span.record("http.response.status_code", u64::from(status));
        let elapsed = latency.as_secs_f64() * 1000.0;
        let failure = response
            .extensions()
            .get::<super::error::HttpFailureContext>();
        let error_code = failure.map_or("", |failure| failure.code());
        let error_message = failure.map(|failure| failure.message());
        if response.status().is_server_error() {
            tracing::error!(
                event.name = "http.request.failed",
                http.response.status_code = status,
                duration_ms = elapsed,
                error.code = error_code,
                error.message = error_message,
                "Request failed"
            );
        } else if response.status().is_client_error() {
            tracing::warn!(
                event.name = "http.request.rejected",
                http.response.status_code = status,
                duration_ms = elapsed,
                error.code = error_code,
                "Request rejected"
            );
        } else {
            tracing::debug!(
                event.name = "http.request.completed",
                http.response.status_code = status,
                duration_ms = elapsed,
                "Request completed"
            );
        }
    }
}

pub(super) fn layer()
-> TraceLayer<HttpMakeClassifier, HttpEvents, HttpEvents, HttpEvents, (), (), ()> {
    TraceLayer::new_for_http()
        .make_span_with(HttpEvents)
        .on_request(HttpEvents)
        .on_response(HttpEvents)
        .on_body_chunk(())
        .on_eos(())
        .on_failure(())
}

pub(super) async fn correlate(mut request: Request, next: Next) -> Response {
    let request_id = match crate::random_uuid() {
        Ok(id) => id,
        Err(error) => return super::error::HttpError::from(error).into_response(),
    };
    request.extensions_mut().insert(request_id);
    let mut response = with_request_id(Some(request_id), next.run(request)).await;
    response.headers_mut().insert(
        "x-request-id",
        HeaderValue::from_str(&request_id.to_string()).expect("UUID is a valid HTTP header"),
    );
    response
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::{Arc, Mutex},
    };

    use tower::ServiceExt;
    use tracing::{Instrument, instrument::WithSubscriber};
    use tracing_subscriber::{fmt, layer::SubscriberExt};

    use super::*;
    use crate::runtime::diagnostics::{log_filter, request_id};

    #[tokio::test]
    async fn error_only_logs_keep_request_identity_and_route_context() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("errors.jsonl");
        let file = fs::File::create(&path).unwrap();
        let subscriber = tracing_subscriber::registry()
            .with(log_filter("error").unwrap())
            .with(
                fmt::layer()
                    .json()
                    .with_writer(move || file.try_clone().unwrap()),
            );
        let router = axum::Router::new()
            .route(
                "/api/v1/connections/{connection_id}",
                axum::routing::post(|| async {
                    crate::http::error::HttpError(crate::error::ApplicationError::new(
                        crate::error::ApplicationErrorCode::Internal,
                        "Synthetic handler failure",
                    ))
                }),
            )
            .layer(layer())
            .layer(axum::middleware::from_fn(correlate));
        let response = router
            .oneshot(
                axum::http::Request::post("/api/v1/connections/private-account")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .with_subscriber(crate::testing::capture(subscriber))
            .await
            .unwrap();
        let request_id = response.headers()["x-request-id"].to_str().unwrap();
        let logs = fs::read_to_string(path).unwrap();
        let records: Vec<serde_json::Value> = logs
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(records.len(), 1);
        for record in records {
            assert_eq!(record["level"], "ERROR");
            assert_eq!(record["span"]["request.id"], request_id);
            assert_eq!(
                record["fields"]["error.message"],
                "Synthetic handler failure"
            );
            assert_eq!(
                record["span"]["http.route"],
                "/api/v1/connections/{connection_id}"
            );
        }
        assert!(!logs.contains("private-account"));
    }

    #[tokio::test]
    async fn user_actions_are_correlated_without_dumping_request_values() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("requests.jsonl");
        let file = fs::File::create(&path).unwrap();
        let subscriber = fmt()
            .json()
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .with_writer(move || file.try_clone().unwrap())
            .finish();
        let dispatch = crate::testing::capture(subscriber);
        let captured = Arc::new(Mutex::new(None));
        let handler_context = captured.clone();
        let router = axum::Router::new()
            .route(
                "/api/v1/connections/{connection_id}",
                axum::routing::post(move || {
                    let context = handler_context.clone();
                    async move {
                        *context.lock().unwrap() = request_id();
                        axum::http::StatusCode::ACCEPTED
                    }
                }),
            )
            .layer(layer())
            .layer(axum::middleware::from_fn(correlate));
        let response = router
            .oneshot(
                axum::http::Request::post(
                    "/api/v1/connections/private-account?token=private-query",
                )
                .header("authorization", "Bearer private-token")
                .body(axum::body::Body::from("private-body"))
                .unwrap(),
            )
            .with_subscriber(dispatch.clone())
            .await
            .unwrap();
        let expected =
            Uuid::parse_str(response.headers()["x-request-id"].to_str().unwrap()).unwrap();
        let queued = *captured.lock().unwrap();
        assert_eq!(queued, Some(expected));
        let downstream = with_request_id(queued, async {
            let inherited = request_id();
            let span = tracing::info_span!("job.dispatch", request.id = %inherited.unwrap());
            async {
                tracing::info!("Background task completed");
            }
            .instrument(span)
            .await;
            with_request_id(None, async {
                assert_eq!(request_id(), None);
            })
            .await;
            assert_eq!(request_id(), inherited);
            inherited
        })
        .with_subscriber(dispatch)
        .await;
        assert_eq!(downstream, Some(expected));
        assert_eq!(request_id(), None);
        let logs = fs::read_to_string(path).unwrap();
        let events: Vec<serde_json::Value> = logs
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let started = events
            .iter()
            .find(|event| event["fields"]["event.name"] == "http.request.started")
            .unwrap();
        assert_eq!(started["level"], "INFO");
        let completed = events
            .iter()
            .find(|event| event["fields"]["event.name"] == "http.request.completed")
            .unwrap();
        assert_eq!(completed["level"], "DEBUG");
        assert_eq!(completed["fields"]["http.response.status_code"], 202);
        assert!(completed["fields"]["duration_ms"].is_number());
        let background = events
            .iter()
            .find(|event| event["fields"]["message"] == "Background task completed")
            .unwrap();
        assert_eq!(background["span"]["request.id"], expected.to_string());
        for private in [
            "private-account",
            "private-query",
            "private-token",
            "private-body",
        ] {
            assert!(!logs.contains(private));
        }
    }
}
