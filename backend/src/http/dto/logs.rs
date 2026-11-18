use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use utoipa::{IntoParams, ToSchema};

use super::scalars::OpaqueJson;

#[derive(Clone, Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct LogQueryParameters {
    #[doc = "Read entries older than this cursor. Omit `after` when using `before`."]
    pub before: Option<String>,
    #[doc = "Read entries newer than this cursor. Omit `before` when using `after`."]
    pub after: Option<String>,
    #[doc = "Maximum entries to return. Defaults to 200 and is clamped to 1\u{2013}1,000."]
    #[param(minimum = 1, maximum = 1000)]
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Default, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct LogStreamQueryParameters {
    #[doc = "Resume after the cursor of the last log entry you received."]
    pub after: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[schema(description = "One structured diagnostic record.")]
pub struct LogEntryResponse {
    #[doc = "Opaque position used for paging and as the server-sent event ID."]
    pub cursor: String,
    pub timestamp: String,
    pub level: String,
    #[doc = "The component that emitted the record."]
    pub target: String,
    #[doc = "Values are JSON encoded as strings. Parse each value separately to recover its original type."]
    pub fields: BTreeMap<String, OpaqueJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[doc = "The active tracing span, when recorded."]
    pub span: Option<BTreeMap<String, OpaqueJson>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[doc = "The surrounding tracing spans."]
    pub spans: Vec<BTreeMap<String, OpaqueJson>>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A chronological slice of the retained log.")]
pub struct LogPageResponse {
    pub entries: Vec<LogEntryResponse>,
    #[doc = "Use the first entry's cursor as `before` to read older entries."]
    pub has_more_before: bool,
    #[doc = "Use the last entry's cursor as `after` to read newer entries."]
    pub has_more_after: bool,
}

impl From<crate::runtime::logs::LogRecord> for LogEntryResponse {
    fn from(record: crate::runtime::logs::LogRecord) -> Self {
        let encode_fields = |fields: BTreeMap<String, Box<RawValue>>| {
            fields
                .into_iter()
                .map(|(key, raw)| (key, raw.into()))
                .collect()
        };
        Self {
            cursor: record.cursor,
            timestamp: record.timestamp,
            level: record.level,
            target: record.target,
            fields: encode_fields(record.fields),
            span: record.span.map(encode_fields),
            spans: record.spans.into_iter().map(encode_fields).collect(),
        }
    }
}
