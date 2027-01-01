use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, types::Json};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::{
        catalog::{Artwork, Event, Field, FieldValue, Item, ProgressCounter},
        sync::{FindingSummary, ProposedWrite},
    },
    storage::sync::{RunStatus, RunTrigger},
};

const COLUMNS: &str = r#"
a.id, a.kind, a.status, a.library_id, a.item_key, a.run_id, a.write_id,
COALESCE(item.title, a.title) AS title, a.summary,
floor(extract(epoch FROM a.occurred_at) * 1000)::bigint AS occurred_at,
CASE WHEN c.id IS NOT NULL THEN s.display_name END AS library_name,
c.id AS connection_id, c.display_name AS connection_name,
c.provider_id, installation.metadata -> 'icon' IS NOT NULL AS provider_icon,
picture.item_key AS artwork_item_key,
COALESCE(picture.artwork, '{}'::jsonb) AS artwork
"#;

const JOINS: &str = r#"
FROM activity a
LEFT JOIN libraries s ON s.id = a.library_id
LEFT JOIN connections c ON c.id = s.connection_id AND c.user_id = a.user_id
LEFT JOIN providers provider ON provider.provider_id = c.provider_id
LEFT JOIN provider_installations installation ON installation.artifact_id = provider.artifact_id
LEFT JOIN catalog_items item
    ON c.id IS NOT NULL AND item.library_id = s.id AND item.item_key = a.item_key
LEFT JOIN catalog_items parent
    ON parent.library_id = item.library_id AND parent.item_key = item.parent_key
LEFT JOIN LATERAL (
    SELECT candidate.item_key, to_jsonb(candidate.artwork) AS artwork
    FROM catalog_items candidate
    WHERE candidate.library_id = item.library_id AND candidate.removed_at IS NULL
        AND s.removed_at IS NULL AND s.included
        AND candidate.item_key IN (item.item_key, item.parent_key, parent.parent_key)
        AND (candidate.item_key = item.item_key OR (candidate.artwork).portrait IS NOT NULL)
    ORDER BY (candidate.artwork).portrait IS NOT NULL DESC,
        candidate.item_key = item.item_key DESC,
        candidate.item_key = item.parent_key DESC
    LIMIT 1
) picture ON TRUE
"#;

#[derive(Clone)]
pub struct ActivityStore {
    pool: PgPool,
}

#[derive(Debug, Serialize, FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    pub id: Uuid,
    pub kind: String,
    pub status: String,
    pub library_id: Option<Uuid>,
    pub library_name: Option<String>,
    pub connection_id: Option<Uuid>,
    pub connection_name: Option<String>,
    pub provider_id: Option<String>,
    pub provider_icon: bool,
    pub item_key: Option<String>,
    pub artwork_item_key: Option<String>,
    #[sqlx(json)]
    pub artwork: Artwork,
    pub run_id: Option<Uuid>,
    pub write_id: Option<Uuid>,
    pub title: String,
    pub summary: Option<String>,
    pub occurred_at: i64,
}

#[derive(Debug, Serialize)]
pub struct ActivityDetail {
    pub event: Activity,
    pub evidence: Option<ActivityEvidence>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum ActivityEvidence {
    Event(Event),
    Change(ObservedChange),
    Write(Box<ProposedWrite>),
    Scan(ScanEvidence),
    Run(RunEvidence),
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "Changes between two observations of a library item.")]
pub struct ObservedChange {
    pub(crate) previous_tracking: Option<bool>,
    pub(crate) tracking: Option<bool>,
    /// Only fields reported in the newer observation with a new or different value.
    pub(crate) fields: Vec<ObservedField>,
}

#[derive(Debug, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(
    description = "A field's value before and after a change. Each fractional progress value uses the counter recorded with that observation. A missing `before` means Trakkin had no prior observation."
)]
pub struct ObservedField {
    pub(crate) before: Option<FieldValue>,
    pub(crate) after: FieldValue,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) before_counter: Option<Box<ProgressCounter>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) after_counter: Option<Box<ProgressCounter>>,
}

#[derive(Debug, Deserialize, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ScanEvidence {
    pub(crate) scan_id: Uuid,
    pub(crate) item_count: i32,
}

#[derive(Debug, Serialize, FromRow, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(description = "A summary of a synchronization run at the time of the activity lookup.")]
pub struct RunEvidence {
    pub(crate) status: RunStatus,
    pub(crate) trigger: RunTrigger,
    pub(crate) policy_id: Option<Uuid>,

    /// Up to five of the largest finding groups.
    #[sqlx(json)]
    pub(crate) findings: Vec<FindingSummary>,
    pub(crate) finding_count: i64,

    /// Write counts by delivery status.
    #[sqlx(json)]
    pub(crate) writes: BTreeMap<String, i64>,
}

#[derive(FromRow)]
struct DetailRow {
    #[sqlx(flatten)]
    event: Activity,
    details: Option<Json<serde_json::Value>>,
    scan_id: Option<Uuid>,
    scan_item_count: Option<i32>,
}

#[derive(Clone, Copy, Default, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "`incoming` shows observations from providers. `review` shows pending decisions. Use `attention` for warnings, failures and uncertain or blocked writes."
)]
pub enum TimelineFilter {
    #[default]
    Highlights,
    All,
    Incoming,
    Review,
    Attention,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityPage {
    pub events: Vec<Activity>,
    pub next_cursor: Option<Uuid>,
}

impl ObservedChange {
    pub(super) fn between(previous: Option<&Item>, current: &Item) -> Option<Self> {
        let state = current.state.as_ref()?;
        let prior = previous.and_then(|item| item.state.as_ref());
        let previous_tracking = prior.map(|state| state.tracked);
        let tracking = Some(state.tracked);
        let mut fields = Vec::new();
        for after in &state.fields {
            if after.field == Field::Note {
                continue;
            }
            let before = prior.and_then(|s| s.fields.iter().find(|v| v.field == after.field));
            let before_counter = previous.and_then(|item| item.scaled_counter(&after.field));
            let after_counter = current.scaled_counter(&after.field);
            if before.is_some_and(|v| v.value == after.value)
                && (after.value.is_none() || before_counter == after_counter)
            {
                continue;
            }
            fields.push(ObservedField {
                before: before.cloned(),
                after: after.clone(),
                before_counter: before.and(before_counter).cloned().map(Box::new),
                after_counter: after_counter.cloned().map(Box::new),
            });
        }
        (tracking != previous_tracking || !fields.is_empty()).then_some(Self {
            previous_tracking,
            tracking,
            fields,
        })
    }
}

impl ActivityStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn page(
        &self,
        user_id: Uuid,
        filter: TimelineFilter,
        cursor: Option<Uuid>,
        from: Option<i64>,
        until: Option<i64>,
    ) -> Result<ActivityPage, ApplicationError> {
        if matches!((from, until), (Some(start), Some(end)) if start >= end) {
            return Err(ApplicationError::new(
                ApplicationErrorCode::InvalidRequest,
                "The start date must be before the end date.",
            ));
        }
        let condition = match filter {
            TimelineFilter::All => "TRUE",
            TimelineFilter::Highlights => {
                "a.kind IN ('event', 'write') OR a.status IN ('awaiting_review', 'failed', 'uncertain')"
            }
            TimelineFilter::Incoming => "a.kind IN ('event', 'change')",
            TimelineFilter::Review => {
                "a.status IN ('awaiting_review', 'review') AND EXISTS (
                    SELECT 1 FROM sync_writes w
                    WHERE w.run_id = a.run_id AND w.status = 'review'
                        AND (a.write_id IS NULL OR a.write_id = w.id)
                )"
            }
            TimelineFilter::Attention => {
                "a.kind = 'warning' OR a.status IN ('failed', 'uncertain', 'blocked')"
            }
        };
        let mut query = sqlx::QueryBuilder::new("SELECT ");
        query
            .push(COLUMNS)
            .push(JOINS)
            .push(" WHERE a.user_id = ")
            .push_bind(user_id)
            .push(" AND (")
            .push(condition)
            .push(")");
        if let Some(start) = from {
            query
                .push(" AND a.occurred_at >= ")
                .push_bind(timestamp(start)?);
        }
        if let Some(end) = until {
            query
                .push(" AND a.occurred_at < ")
                .push_bind(timestamp(end)?);
        }
        if let Some(cursor) = cursor {
            query.push(" AND (a.occurred_at, a.id) < (SELECT occurred_at, id FROM activity WHERE user_id = ")
                .push_bind(user_id).push(" AND id = ").push_bind(cursor).push(")");
        }
        query.push(" ORDER BY a.occurred_at DESC, a.id DESC LIMIT 51");
        let mut events: Vec<Activity> = query.build_query_as().fetch_all(&self.pool).await?;
        let more = events.len() == 51;
        events.truncate(50);
        let next_cursor = more.then(|| events.last().expect("page has entries").id);
        Ok(ActivityPage {
            events,
            next_cursor,
        })
    }

    pub async fn detail(
        &self,
        user_id: Uuid,
        id: Uuid,
    ) -> Result<ActivityDetail, ApplicationError> {
        let mut query = sqlx::QueryBuilder::new("SELECT ");
        query
            .push(COLUMNS)
            .push(", a.details, a.scan_id, a.scan_item_count")
            .push(JOINS)
            .push(" WHERE a.user_id = ")
            .push_bind(user_id)
            .push(" AND a.id = ")
            .push_bind(id);
        let DetailRow {
            event,
            details,
            scan_id,
            scan_item_count,
        } = query
            .build_query_as()
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| {
                ApplicationError::new(
                    ApplicationErrorCode::ActivityNotFound,
                    "This activity is no longer available.",
                )
            })?;
        let evidence = match (event.kind.as_str(), details.map(|value| value.0)) {
            ("event", Some(data)) => Some(ActivityEvidence::Event(
                serde_json::from_value(data).map_err(invalid_evidence)?,
            )),
            ("change", Some(data)) => Some(ActivityEvidence::Change(
                serde_json::from_value(data).map_err(invalid_evidence)?,
            )),
            ("write", Some(data)) => Some(ActivityEvidence::Write(Box::new(
                serde_json::from_value(data).map_err(invalid_evidence)?,
            ))),
            ("scan", _) => scan_id.zip(scan_item_count).map(|(scan_id, item_count)| {
                ActivityEvidence::Scan(ScanEvidence {
                    scan_id,
                    item_count,
                })
            }),
            ("run", _) => match event.run_id {
                Some(id) => self.run_evidence(user_id, id).await?,
                None => None,
            },
            _ => None,
        };
        Ok(ActivityDetail { event, evidence })
    }

    async fn run_evidence(
        &self,
        user_id: Uuid,
        id: Uuid,
    ) -> Result<Option<ActivityEvidence>, ApplicationError> {
        Ok(sqlx::query_as(
            r#"
SELECT
    r.status, r.trigger, r.policy_id,
    coalesce((
        SELECT sum(count) FROM sync_finding_groups WHERE run_id = r.id
    ), 0)::bigint AS finding_count,
    coalesce((
        SELECT
            jsonb_agg(
                jsonb_build_object(
                    'kind', f.kind, 'libraryId', f.library_id, 'count', f.count
                )
                ORDER BY f.count DESC, f.id
            )
        FROM (
            SELECT id, kind, library_id, count FROM sync_finding_groups
            WHERE run_id = r.id
            ORDER BY count DESC, id
            LIMIT 5
        ) f
    ), '[]'::jsonb) AS findings,
    coalesce((
        SELECT jsonb_object_agg(summary.status, summary.total)
        FROM (
            SELECT status, count(*) AS total
            FROM sync_writes
            WHERE run_id = r.id
            GROUP BY status
        ) summary
    ), '{}'::jsonb) AS writes
FROM sync_runs r
WHERE r.user_id = $1 AND r.id = $2
"#,
        )
        .bind(user_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .map(ActivityEvidence::Run))
    }
}

fn timestamp(milliseconds: i64) -> Result<OffsetDateTime, ApplicationError> {
    OffsetDateTime::from_unix_timestamp_nanos(i128::from(milliseconds) * 1_000_000).map_err(|_| {
        ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "Enter a valid date for the activity.",
        )
    })
}

fn invalid_evidence(error: serde_json::Error) -> ApplicationError {
    tracing::error!(%error, "activity evidence decoding failed");
    ApplicationError::internal("Trakkin couldn't read this activity.")
}
