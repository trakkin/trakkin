use std::{
    collections::VecDeque,
    convert::Infallible,
    path::{Path, PathBuf},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    http::HeaderMap,
    http::header::{CONTENT_DISPOSITION, CONTENT_TYPE},
    response::Response,
    response::sse::{Event, KeepAlive, Sse},
    routing::get,
};
use futures_util::{Stream, StreamExt, stream};

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    http::{
        auth::session_token,
        dto::logs::{
            LogEntryResponse, LogPageResponse, LogQueryParameters, LogStreamQueryParameters,
        },
        error::{ErrorResponse, HttpError},
        state::HttpState,
    },
    runtime::logs::{LogReadError, LogRecord, LogStore, LogTail},
};

const DEFAULT_LOG_LIMIT: usize = 200;
const MAXIMUM_LOG_LIMIT: usize = 1_000;
const STREAM_POLL_INTERVAL: Duration = Duration::from_millis(750);

struct LogStreamState {
    data_directory: PathBuf,
    cursor: Option<String>,
    pending: VecDeque<LogRecord>,
    reset_pending: bool,
}

pub(super) fn router() -> Router<HttpState> {
    Router::new()
        .route("/api/v1/logs", get(list_logs))
        .route("/api/v1/logs/download", get(download_logs))
        .route("/api/v1/logs/stream", get(stream_logs))
}

#[utoipa::path(
    get, path = "/api/v1/logs/download",
    tag = "logs",
    summary = "Download retained logs",
    description = "Streams one JSON object per line, oldest first. The download includes rotated log \
        files that Trakkin still retains.",
    responses(
        (
            status = 200,
            description = "An NDJSON attachment named `trakkin.logs.jsonl`.",
            body = String,
            content_type = "application/x-ndjson"
        ),
        (status = 500, description = "Trakkin could not read the retained logs.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn download_logs(
    State(state): State<HttpState>,
) -> Result<Response, HttpError> {
    retained_log_download(&state.data_directory).await
}

async fn retained_log_download(data_directory: &Path) -> Result<Response, HttpError> {
    let content = LogStore::new(data_directory)
        .export()
        .await
        .map_err(log_error)?;
    let mut response = Response::new(axum::body::Body::from_stream(content));
    response.headers_mut().insert(
        CONTENT_TYPE,
        "application/x-ndjson".parse().expect("static content type"),
    );
    response.headers_mut().insert(
        CONTENT_DISPOSITION,
        "attachment; filename=\"trakkin.logs.jsonl\""
            .parse()
            .expect("static download filename"),
    );
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        "no-store".parse().expect("static cache control"),
    );
    Ok(response)
}

#[utoipa::path(
    get, path = "/api/v1/logs",
    tag = "logs",
    summary = "Read diagnostic logs",
    description = "Without a cursor, the page ends at the newest retained entry. Use `before` or \
        `after` to page in one direction at a time.",
    params(LogQueryParameters),
    responses(
        (status = 200, description = "Log entries in chronological order.", body = LogPageResponse),
        (
            status = 400,
            description = "The cursor is invalid or no longer retained, or both directions were requested.",
            body = ErrorResponse
        ),
        (status = 500, description = "Trakkin could not read the retained logs.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn list_logs(
    State(state): State<HttpState>,
    query: Result<Query<LogQueryParameters>, QueryRejection>,
) -> Result<Json<LogPageResponse>, HttpError> {
    let Query(query) = query.map_err(|error| HttpError::invalid_request(error.body_text()))?;
    let limit = query
        .limit
        .unwrap_or(DEFAULT_LOG_LIMIT)
        .clamp(1, MAXIMUM_LOG_LIMIT);
    Ok(Json(
        read_logs(
            &state.data_directory,
            query.before.as_deref(),
            query.after.as_deref(),
            limit,
        )
        .await?,
    ))
}

#[utoipa::path(
    get, path = "/api/v1/logs/stream",
    tag = "logs",
    summary = "Follow the diagnostic log",
    description = "Each `log` event carries a JSON entry and uses its cursor as the event ID. With no \
        cursor, the stream starts at the end of the log. A `reset` event means the cursor expired. \
        Fetch a fresh page before resuming.",
    params(
        LogStreamQueryParameters,
        ("Last-Event-ID" = Option<String>, Header, description = "Resume after this event ID. A nonempty header takes precedence over `after`.")
    ),
    responses(
        (
            status = 200,
            description = "A server-sent event stream.",
            body = LogEntryResponse,
            content_type = "text/event-stream"
        ),
        (status = 400, description = "The stream parameters are invalid.", body = ErrorResponse),
        (status = 500, description = "Trakkin could not read the retained logs.", body = ErrorResponse)
    )
)]
pub(in crate::http) async fn stream_logs(
    State(state): State<HttpState>,
    headers: HeaderMap,
    query: Result<Query<LogStreamQueryParameters>, QueryRejection>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, HttpError> {
    let Query(query) = query.map_err(|error| HttpError::invalid_request(error.body_text()))?;
    let after = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .or(query.after.as_deref());
    let cursor = initial_stream_state(state.data_directory.clone(), after).await?;
    let auth = state.application.auth.clone();
    let token = session_token(&headers).map(str::to_owned);
    let stream = stream::unfold(cursor, next_stream_event).take_until(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(15)).await;
            if !matches!(auth.current_user(token.as_deref()).await, Ok(Some(user)) if user.admin) {
                break;
            }
        }
    });

    Ok(Sse::new(stream).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(15))
            .text("keep-alive"),
    ))
}

async fn next_stream_event(
    mut state: LogStreamState,
) -> Option<(Result<Event, Infallible>, LogStreamState)> {
    loop {
        if state.reset_pending {
            state.reset_pending = false;
            return Some((
                Ok(Event::default().event("reset").data("cursor_expired")),
                state,
            ));
        }
        if let Some(record) = state.pending.pop_front() {
            let entry = LogEntryResponse::from(record);
            state.cursor = Some(entry.cursor.clone());
            let data = serde_json::to_string(&entry).unwrap_or_else(|_| "{}".to_owned());
            let event = Event::default()
                .event("log")
                .id(entry.cursor.clone())
                .data(data);
            return Some((Ok(event), state));
        }

        tokio::time::sleep(STREAM_POLL_INTERVAL).await;
        let store = LogStore::new(&state.data_directory);
        match state.cursor.as_deref() {
            Some(cursor) => match store.tail(cursor).await {
                Ok(LogTail::Entries(entries)) => state.pending = entries.into(),
                Ok(LogTail::Reset) | Err(LogReadError::Cursor) => {
                    state = initial_stream_state(state.data_directory.clone(), None)
                        .await
                        .ok()?;
                    state.reset_pending = true;
                }
                Err(LogReadError::Io(_)) => return None,
            },
            None => match store.page(None, None, DEFAULT_LOG_LIMIT).await {
                Ok(page) if page.has_more_before => {
                    state.cursor = page.entries.last().map(|entry| entry.cursor.clone());
                    state.reset_pending = true;
                }
                Ok(page) => state.pending = page.entries.into(),
                Err(_) => return None,
            },
        }
    }
}

async fn initial_stream_state(
    data_directory: PathBuf,
    after: Option<&str>,
) -> Result<LogStreamState, HttpError> {
    let store = LogStore::new(&data_directory);
    if let Some(after) = after {
        match store.tail(after).await {
            Ok(LogTail::Entries(entries)) => {
                return Ok(LogStreamState {
                    data_directory,
                    cursor: Some(after.to_owned()),
                    pending: entries.into(),
                    reset_pending: false,
                });
            }
            Ok(LogTail::Reset) | Err(LogReadError::Cursor) => {}
            Err(error) => return Err(log_error(error)),
        }
    }
    let latest = store.page(None, None, 1).await.map_err(log_error)?;
    Ok(LogStreamState {
        data_directory,
        cursor: latest.entries.last().map(|entry| entry.cursor.clone()),
        pending: VecDeque::new(),
        reset_pending: after.is_some(),
    })
}

async fn read_logs(
    data_directory: &Path,
    before: Option<&str>,
    after: Option<&str>,
    limit: usize,
) -> Result<LogPageResponse, HttpError> {
    if before.is_some() && after.is_some() {
        return Err(HttpError::invalid_field(
            "before",
            "mutually_exclusive",
            "before and after cannot be used together",
        ));
    }

    let page = LogStore::new(data_directory)
        .page(before, after, limit)
        .await
        .map_err(log_error)?;
    Ok(LogPageResponse {
        entries: page.entries.into_iter().map(Into::into).collect(),
        has_more_before: page.has_more_before,
        has_more_after: page.has_more_after,
    })
}

fn log_error(error: LogReadError) -> HttpError {
    match error {
        LogReadError::Cursor => HttpError::invalid_field(
            "cursor",
            "cursor_not_found",
            "log cursor is invalid or no longer retained",
        ),
        LogReadError::Io(_) => ApplicationError::new(
            ApplicationErrorCode::Internal,
            "retained diagnostic logs could not be read",
        )
        .into(),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use axum::response::IntoResponse;
    use futures_util::StreamExt;
    use serde_json::{Value, json};
    use tempfile::tempdir;

    use crate::http::routes::logs::read_logs;

    #[tokio::test]
    async fn pages_retained_logs_in_both_directions_and_skips_incomplete_lines() {
        let directory = tempdir().expect("temporary data directory");
        let log_directory = directory.path().join("logs");
        fs::create_dir(&log_directory).expect("log directory is created");
        fs::write(
            log_directory.join("trakkin.jsonl.1"),
            concat!(
                "{\"timestamp\":\"2026-01-01T00:00:00Z\",\"level\":\"INFO\",\"fields\":{\"message\":\"oldest\"},\"target\":\"trakkin\"}\n",
                "{\"timestamp\":\"2026-01-01T00:00:01Z\",\"level\":\"WARN\",\"fields\":{\"message\":\"older\"},\"target\":\"trakkin\"}\n",
            ),
        )
        .expect("archive is written");
        fs::write(
            log_directory.join("trakkin.jsonl"),
            concat!(
                "{\"timestamp\":\"2026-01-01T00:00:02Z\",\"level\":\"INFO\",\"fields\":{\"message\":\"newer\"},\"target\":\"trakkin\"}\n",
                "{\"timestamp\":\"2026-01-01T00:00:03Z\",\"level\":\"ERROR\",\"fields\":{\"message\":\"newest\"},\"target\":\"trakkin\"}\n",
                "{\"timestamp\":",
            ),
        )
        .expect("active log is written");
        let download = super::retained_log_download(directory.path())
            .await
            .unwrap_or_else(|_| panic!("logs should be downloadable"));
        assert_eq!(
            download.headers()[axum::http::header::CONTENT_TYPE],
            "application/x-ndjson"
        );
        assert_eq!(
            download.headers()[axum::http::header::CACHE_CONTROL],
            "no-store"
        );
        let bytes = axum::body::to_bytes(download.into_body(), 128 * 1024)
            .await
            .unwrap();
        let exported: Vec<serde_json::Value> = std::str::from_utf8(&bytes)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(
            exported
                .iter()
                .map(|entry| entry["fields"]["message"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["oldest", "older", "newer", "newest"]
        );

        let latest_page = match read_logs(directory.path(), None, None, 2).await {
            Ok(page) => page,
            Err(_) => panic!("logs should be read"),
        };

        assert_eq!(latest_page.entries.len(), 2);
        assert_eq!(
            serde_json::to_value(&latest_page.entries[0].fields["message"]).unwrap(),
            r#""newer""#
        );
        assert_eq!(
            serde_json::to_value(&latest_page.entries[1].fields["message"]).unwrap(),
            r#""newest""#
        );
        assert!(latest_page.has_more_before);
        assert!(!latest_page.has_more_after);
        {
            let state =
                super::initial_stream_state(directory.path().to_path_buf(), Some("expired-cursor"))
                    .await
                    .unwrap_or_else(|_| panic!("expired streams should reset"));
            let events = futures_util::stream::unfold(state, super::next_stream_event).take(1);
            let response = axum::response::Sse::new(events).into_response();
            let body = axum::body::to_bytes(response.into_body(), 1024)
                .await
                .unwrap();
            let frame = std::str::from_utf8(&body).unwrap();
            assert!(frame.contains("event: reset"));
            assert!(frame.contains("data: cursor_expired"));
        }

        let before = latest_page.entries[0].cursor.as_str();
        let older_page = match read_logs(directory.path(), Some(before), None, 2).await {
            Ok(page) => page,
            Err(_) => panic!("older logs should be read"),
        };
        assert_eq!(
            serde_json::to_value(&older_page.entries[0].fields["message"]).unwrap(),
            r#""oldest""#
        );
        assert_eq!(
            serde_json::to_value(&older_page.entries[1].fields["message"]).unwrap(),
            r#""older""#
        );
        assert!(!older_page.has_more_before);
        assert!(older_page.has_more_after);

        let after = older_page.entries[1].cursor.as_str();
        let newer_page = match read_logs(directory.path(), None, Some(after), 2).await {
            Ok(page) => page,
            Err(_) => panic!("newer logs should be read"),
        };
        assert_eq!(
            serde_json::to_value(&newer_page.entries[0].fields["message"]).unwrap(),
            r#""newer""#
        );
        assert_eq!(
            serde_json::to_value(&newer_page.entries[1].fields["message"]).unwrap(),
            r#""newest""#
        );
        assert!(newer_page.has_more_before);
        assert!(!newer_page.has_more_after);
    }

    #[tokio::test]
    async fn lists_streams_and_downloads_exact_opaque_log_values() {
        let directory = tempdir().unwrap();
        let logs = directory.path().join("logs");
        fs::create_dir(&logs).unwrap();
        let nested = r#"[18446744073709551615, 18446744073709551616, {"signed":-9223372036854775808,"decimal":0.1234567890123456789,"exponent":1.2300e+5,"text":"18446744073709551615"}]"#;
        fs::write(logs.join("trakkin.jsonl"), format!(concat!(
            "{{\"timestamp\":\"time\",\"level\":\"INFO\",\"target\":\"test\",\"fields\":{{}}}}\n",
            "{{\"timestamp\":\"time\",\"level\":\"INFO\",\"target\":\"test\",\"fields\":{{\"nested\":{0}}},\"span\":{{\"ordinal\":-9223372036854775808}},\"spans\":[{{\"n\":18446744073709551615}}]}}\n",
        ), nested)).unwrap();

        let page = read_logs(directory.path(), None, None, 2)
            .await
            .unwrap_or_else(|_| panic!("logs should be read"));
        let plain = serde_json::to_value(&page.entries[0]).unwrap();
        assert_eq!(plain["fields"], json!({}));
        assert!(plain.get("span").is_none());
        assert!(plain.get("spans").is_none());
        let log = serde_json::to_value(&page.entries[1]).unwrap();
        assert_eq!(log["fields"], json!({"nested": nested}));
        assert_eq!(log["span"], json!({"ordinal": "-9223372036854775808"}));
        assert_eq!(log["spans"], json!([{"n": "18446744073709551615"}]));

        let state =
            super::initial_stream_state(directory.path().to_owned(), Some(&page.entries[0].cursor))
                .await
                .unwrap_or_else(|_| panic!("retained cursor should start a stream"));
        let events = futures_util::stream::unfold(state, super::next_stream_event).take(1);
        let response = axum::response::Sse::new(events).into_response();
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let data = std::str::from_utf8(&body)
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("data: "))
            .unwrap();
        assert_eq!(serde_json::from_str::<Value>(data).unwrap(), log);

        let download = super::retained_log_download(directory.path())
            .await
            .unwrap_or_else(|_| panic!("logs should be downloadable"));
        let body = axum::body::to_bytes(download.into_body(), 4096)
            .await
            .unwrap();
        let line = std::str::from_utf8(&body).unwrap().lines().nth(1).unwrap();
        assert!(line.contains(&format!(r#""nested":{nested}"#)));
        assert!(line.contains(r#""span":{"ordinal":-9223372036854775808}"#));
        assert!(line.contains(r#""spans":[{"n":18446744073709551615}]"#));
    }
}
