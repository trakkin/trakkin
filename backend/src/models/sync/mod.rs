mod effects;
pub(crate) mod policy;
pub(crate) mod routes;

pub use crate::models::catalog::Selection;
pub use effects::WriteEffects;
pub use policy::{Policy, PolicyDraft, Resolver, Rules, Selected};
pub use routes::{policy_contract, validate_routes};
pub(crate) use routes::{validate_counting, validate_support};

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::models::catalog::{Event, Field, FieldValue, Item, ItemValue, ProgressCounter, Status};

// Bump this when the planner would choose different writes for the same libraries. Saved plans can
// wait days for a review, and nobody should be approving a decision the planner no longer makes.
const PLANNER_REVISION: u32 = 2;

#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema, sqlx::Type,
)]
#[serde(rename_all = "snake_case")]
#[sqlx(type_name = "text", rename_all = "snake_case")]
#[schema(
    description = "`previewed` and `awaiting_review` indicate a saved plan. While `applying`, individual writes may still need review."
)]
pub enum RunStatus {
    Queued,
    Planning,
    Previewed,
    AwaitingReview,
    Applying,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
pub struct ActiveRun {
    pub id: Uuid,
    pub status: RunStatus,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProgressCounting {
    #[default]
    Contiguous,
    Highest,
    Cumulative,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewRequest {
    pub sources: Vec<Uuid>,
    pub destinations: Vec<Uuid>,
    #[serde(default)]
    pub progress_counting: ProgressCounting,
    #[serde(default)]
    pub rules: Rules,
    #[serde(default = "policy::selections")]
    pub selections: Vec<Selected>,
    #[serde(default)]
    pub memberships: Vec<MembershipRoute>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MembershipRoute {
    pub source: Uuid,
    pub source_list: String,
    pub destination: Uuid,
    pub destination_list: String,
    #[serde(default)]
    pub mirror: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Contributor {
    pub source: Uuid,
    pub item_key: String,
    pub changed_at: Option<i64>,
    pub observation: Option<FieldValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress_counter: Option<Box<ProgressCounter>>,
    pub scale: Option<crate::models::catalog::RatingScale>,
    pub destination_field: Option<Field>,
    pub rounded: bool,
    pub matched_via: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "A `permanent` lock must be removed explicitly. `until_sources_change` lets synchronization resume when the sources propose a different value."
)]
pub enum LockMode {
    Permanent,
    UntilSourcesChange,
}

#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
#[schema(
    description = "A settled run, one retained item revision or a complete library checkpoint. Select saved fields by kind and axis, list or reference where applicable. Omit fields for all values."
)]
pub enum RecoveryTarget {
    Run {
        id: Uuid,
    },
    Item {
        source: Uuid,
        key: String,
        revision: i64,
        fields: Option<BTreeSet<Field>>,
    },
    Library {
        source: Uuid,
        checkpoint: Uuid,
    },
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "How confirmed recovery writes are protected. The default is until_sources_change. Unresolved baselines are flagged and proposed as permanent locks."
)]
pub enum Protection {
    #[default]
    UntilSourcesChange,
    Permanent,
    None,
}

#[derive(Clone, Debug, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(
    description = "A request for a reviewed comparison. Entry removals are excluded unless includeRemovals is true."
)]
pub struct RecoveryRequest {
    pub target: RecoveryTarget,
    #[serde(default)]
    pub protection: Protection,
    #[serde(default)]
    pub include_removals: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, utoipa::ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
#[schema(
    description = "`approve` queues ordinary changes. `confirm_removal` requires exactly one entry removal. `skip` rejects proposals. `skip_and_lock` also protects the current destination values."
)]
pub enum ReviewDecision {
    Approve,
    ConfirmRemoval,
    Skip,
    SkipAndLock { mode: LockMode },
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptAction {
    CheckAgain,
    Acknowledge,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lock {
    pub item_key: String,
    pub mode: LockMode,
    pub value: FieldValue,
    pub baseline: Option<FieldValue>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "The provider operation. Removal affects the library entry only and requires explicit confirmation."
)]
pub enum Operation {
    Update,
    Create,
    AppendEvent,
    Remove,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(
    description = "The action that produced a proposal, independent of the operation being sent."
)]
pub enum WriteOrigin {
    Policy,
    Edit,
    Recovery,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RemovalSource {
    pub source: Uuid,
    pub key: String,
    pub revision: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposedWrite {
    pub mutation: Option<crate::models::catalog::MutationContract>,
    pub interpretation: String,
    pub derived_status: bool,
    pub references: BTreeSet<String>,
    pub destination: Uuid,
    pub item_key: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub progress_counters: Vec<ProgressCounter>,
    pub fields: Vec<FieldValue>,
    #[serde(default)]
    pub events: Vec<Event>,
    pub contributors: BTreeSet<Contributor>,
    pub before: Vec<FieldValue>,
    pub removal_source: Option<RemovalSource>,
    pub guard_revision: Option<i64>,
    pub operation: Operation,
    pub origin: WriteOrigin,
    pub effects: WriteEffects,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locks: Vec<Lock>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize, sqlx::FromRow)]
pub(crate) struct LibraryRevision {
    pub id: Uuid,
    pub(crate) identity: String,
    pub profile: Option<String>,
    pub restore_pending: bool,
    pub(crate) addresses: i64,
    pub(crate) observations: i64,
    pub incomplete: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct PlanCoverage {
    pub items: usize,
    pub incremental: bool,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ContentEvidence {
    pub(crate) request: Option<PreviewRequest>,
    pub(crate) baseline_policies: BTreeMap<Uuid, i64>,
    pub(crate) basis: Vec<LibraryRevision>,
    pub(crate) inputs: Vec<Uuid>,
    #[serde(skip)]
    pub(crate) candidates: BTreeMap<Uuid, BTreeMap<String, [u8; 32]>>,
    pub(crate) mapping_revision: String,
    pub(crate) coverage: Option<PlanCoverage>,
    pub(crate) planner_revision: u32,
}

impl MembershipRoute {
    pub(crate) fn input(&self) -> Field {
        Field::Membership {
            list: self.source_list.clone(),
        }
    }

    pub(crate) fn output(&self) -> Field {
        Field::Membership {
            list: self.destination_list.clone(),
        }
    }

    pub(crate) fn includes(&self, source: Uuid, value: &FieldValue) -> bool {
        self.source == source
            && matches!(&value.field, Field::Membership { list } if list == &self.source_list)
            && value.value == Some(ItemValue::Flag(true))
    }
}

impl Contributor {
    pub(crate) fn observed(source: Uuid, item: &Item, value: &FieldValue) -> Self {
        Self {
            source,
            item_key: item.key.clone(),
            changed_at: value.changed_at,
            observation: Some(value.clone()),
            progress_counter: item.scaled_counter(&value.field).cloned().map(Box::new),
            scale: item
                .rating_scale
                .clone()
                .filter(|_| value.field == Field::Rating),
            destination_field: None,
            rounded: false,
            matched_via: None,
        }
    }
}

impl Lock {
    pub(crate) fn blocks_creation(&self, origin: WriteOrigin) -> bool {
        self.value.field == Field::Tracking
            && (origin != WriteOrigin::Policy
                || matches!(self.mode, LockMode::Permanent)
                || !self
                    .baseline
                    .as_ref()
                    .is_some_and(|b| b.value == Some(ItemValue::Flag(false))))
    }
}

impl ProposedWrite {
    pub(crate) fn guarded_values(&self, item: &Item) -> Vec<FieldValue> {
        if self.operation == Operation::Remove {
            return item
                .state
                .as_ref()
                .map(|s| s.fields.clone())
                .unwrap_or_default();
        }
        self.effects.before(item, &self.fields)
    }

    /// Compares this write with one planned again from current data.
    pub(crate) fn still_proposed(&self, next: &Self) -> bool {
        // New timestamps from the same items don't change what someone approved.
        let origins = |write: &Self| {
            write
                .contributors
                .iter()
                .map(|contributor| (contributor.source, contributor.item_key.clone()))
                .collect::<BTreeSet<_>>()
        };
        // The entry may exist by now. Dispatch still checks that the values it affects are unchanged.
        let added = self.operation == Operation::Create
            && matches!(next.operation, Operation::Update | Operation::AppendEvent);
        self.destination == next.destination
            && self.item_key == next.item_key
            && self.interpretation == next.interpretation
            && self.fields == next.fields
            && self.events == next.events
            && origins(self) == origins(next)
            && (added
                || (self.operation == next.operation
                    && self.effects == next.effects
                    && self.before == next.before))
    }

    pub(crate) fn blocked(&self, locks: &[Lock]) -> bool {
        (self.operation == Operation::Remove && !locks.is_empty())
            || (self.operation == Operation::Create
                && locks.iter().any(|l| l.blocks_creation(self.origin)))
            || self
                .effects
                .blocked_by_lock(locks, &self.fields, self.origin == WriteOrigin::Edit)
    }

    pub(crate) fn starts_repeat(&self) -> bool {
        self.fields.iter().any(|entry| {
            entry.field == Field::Status
                && entry.value == Some(ItemValue::Status(Status::Repeating))
        }) && self
            .fields
            .iter()
            .any(|entry| matches!(entry.field, Field::Progress { .. }))
    }

    pub(crate) fn repeat_sensitive(&self) -> bool {
        self.starts_repeat()
            || self.before.iter().any(|entry| {
                entry.field == Field::Status
                    && entry.value == Some(ItemValue::Status(Status::Repeating))
            })
    }

    pub(crate) fn confirms_pass(&self, item: &Item) -> bool {
        if self.origin != WriteOrigin::Policy || !self.repeat_sensitive() {
            return true;
        }
        let Some(state) = item.state.as_ref().filter(|state| state.tracked) else {
            return false;
        };
        let progress = self.before.iter().filter_map(|value| {
            matches!(value.field, Field::Progress { .. }).then_some(&value.field)
        });
        [&Field::Status, &Field::Completions]
            .into_iter()
            .chain(progress)
            .all(|field| {
                self.fields
                    .iter()
                    .chain(&self.before)
                    .find(|value| &value.field == field)
                    .is_some_and(|expected| state.value(field) == Some(&expected.value))
            })
    }

    pub fn affects(&self, channel: Selection) -> bool {
        self.effects.channels.contains(&channel)
    }

    /// Whether this finishes something without saying when.
    pub(crate) fn undated(&self) -> bool {
        let sets = |field, value| {
            let mut fields = self.fields.iter();
            fields.any(|change| change.field == field && change.value.as_ref() == Some(&value))
        };
        let finished = || {
            let mut fields = self.fields.iter().chain(&self.before);
            fields.any(|value| value.field == Field::Finished && value.value.is_some())
        };
        self.events.is_empty()
            && (self.affects(Selection::History) && sets(Field::Completed, ItemValue::Flag(true))
                || self.affects(Selection::Dates)
                    && sets(Field::Status, ItemValue::Status(Status::Completed))
                    && !finished())
    }

    pub(crate) fn removes_membership(&self) -> bool {
        self.fields.iter().any(|field| {
            matches!(field.field, Field::Membership { .. })
                && field.value == Some(ItemValue::Flag(false))
        })
    }

    fn replaces_note(&self) -> bool {
        self.fields.iter().any(|field| field.field == Field::Note)
            && self
                .before
                .iter()
                .any(|field| field.field == Field::Note && field.value.is_some())
    }

    /// Asks for approval even if the policy applies changes on its own, because these lose data.
    pub(crate) fn needs_review(&self) -> bool {
        self.operation == Operation::Remove
            || self.origin == WriteOrigin::Recovery
            || self.starts_repeat()
            || self.origin == WriteOrigin::Policy
                && (self.removes_membership() || self.replaces_note())
    }
}

impl LibraryRevision {
    pub fn same_catalog(&self, other: &Self) -> bool {
        self.id == other.id && self.identity == other.identity && self.profile == other.profile
    }

    pub fn compatible(&self, other: &Self) -> bool {
        self.same_catalog(other)
            && self.restore_pending == other.restore_pending
            && self.incomplete == other.incomplete
    }
}

impl ContentEvidence {
    pub(crate) fn from_basis(basis: Vec<LibraryRevision>) -> Self {
        Self {
            planner_revision: PLANNER_REVISION,
            basis,
            request: None,
            inputs: Vec::new(),
            candidates: Default::default(),
            mapping_revision: String::new(),
            coverage: None,
            baseline_policies: Default::default(),
        }
    }

    pub(crate) fn for_preview(
        basis: Vec<LibraryRevision>,
        request: &PreviewRequest,
        mapping_revision: String,
    ) -> Self {
        Self {
            request: Some(request.clone()),
            inputs: request.sources.clone(),
            mapping_revision,
            ..Self::from_basis(basis)
        }
    }

    pub(crate) fn candidate_digest(&self, write: &ProposedWrite) -> Option<&[u8]> {
        self.candidates
            .get(&write.destination)?
            .get(&write.item_key)
            .map(|digest| digest.as_slice())
    }

    pub(crate) fn compatible(&self) -> bool {
        self.planner_revision == PLANNER_REVISION
            && !self.basis.is_empty()
            && self.basis.iter().all(|row| !row.restore_pending)
    }
}

pub(crate) fn same_values(a: &[FieldValue], b: &[FieldValue]) -> bool {
    a.len() == b.len()
        && a.iter().all(|value| {
            b.iter()
                .any(|other| value.field == other.field && value.value == other.value)
        })
}
