use std::{collections::BTreeMap, time::Duration};

use uuid::Uuid;

use super::{
    ProposedWrite, SyncService, WriteEffects, history::HISTORY_TOLERANCE, policy::allowed, routes,
    same_values,
};
use crate::{
    adapters::provider::library::{ItemResult, LibraryTarget, Write, WriteOutcome},
    error::{ApplicationError, ApplicationErrorCode},
    models::{
        catalog::{Event, EventKind, Field, FieldValue, Item, ItemValue, Moment, Profile},
        sync::{Operation, WriteOrigin},
    },
    services::catalog::provider_error,
    storage::sync::{ClaimedWrite, Delivery, Dispatch, HistoryReservation, WriteStatus},
};

const MAX_BATCH: usize = 32;
const DELIVERY_TIMEOUT: Duration = Duration::from_secs(240);

struct Settlement {
    status: WriteStatus,
    explanation: Option<String>,
    revised: Option<Box<ProposedWrite>>,
    confirmed: Vec<crate::models::catalog::Field>,
    observed: Option<Box<(LibraryTarget, Item, bool)>>,
}

enum Prepared {
    Dispatch(Write),
    Settle(Settlement),
}

impl Settlement {
    fn applied() -> Self {
        Self {
            status: WriteStatus::Applied,
            explanation: None,
            revised: None,
            confirmed: vec![],
            observed: None,
        }
    }

    fn observed(mut self, target: &LibraryTarget, item: Item, changed: bool) -> Self {
        self.observed = Some(Box::new((target.clone(), item, changed)));
        self
    }

    fn report(status: WriteStatus, explanation: impl Into<String>) -> Self {
        Self {
            status,
            explanation: Some(explanation.into()),
            revised: None,
            confirmed: vec![],
            observed: None,
        }
    }

    fn outdated(write: &ClaimedWrite, reason: &str) -> Self {
        // A policy plans the item again from current data, so the user has nothing to decide.
        if write.document.origin == WriteOrigin::Policy {
            Self::report(
                WriteStatus::Cancelled,
                format!("{reason} The next run will check it again."),
            )
        } else {
            Self::report(
                WriteStatus::Blocked,
                format!("{reason} Check the current values and try again."),
            )
        }
    }

    fn review(write: &ClaimedWrite, current: &Item, explanation: &str) -> Self {
        if write.document.origin != WriteOrigin::Edit
            || write.document.operation == Operation::Remove
            || current.interpretation() != write.document.interpretation
            || !current.state.as_ref().is_some_and(|state| {
                state.tracked != (write.document.operation == Operation::Create)
            })
        {
            return Self::outdated(write, explanation);
        }
        let mut revised = Box::new(write.document.clone());
        revised.before = revised.effects.before(current, &revised.fields);
        Self {
            status: WriteStatus::Review,
            explanation: Some(explanation.into()),
            revised: Some(revised),
            confirmed: vec![],
            observed: None,
        }
    }
}

impl SyncService {
    pub async fn mark_dispatched(
        &self,
        delivery: &Delivery,
        ids: &[Uuid],
        events: &[HistoryReservation<'_>],
    ) -> Result<Dispatch, ApplicationError> {
        Ok(self
            .store
            .mark_dispatched(delivery, ids, events, super::replay)
            .await?)
    }

    pub async fn execute_next(&self) -> Result<bool, ApplicationError> {
        let Some(delivery) = self.store.claim_delivery().await? else {
            return Ok(false);
        };
        if let Ok(result) = tokio::time::timeout(DELIVERY_TIMEOUT, self.deliver(&delivery)).await {
            self.store.release_delivery(&delivery).await?;
            result?;
        } else {
            tracing::warn!(library.id = %delivery.library_id, "delivery timed out and awaits lease recovery");
        }
        Ok(true)
    }

    async fn deliver(&self, delivery: &Delivery) -> Result<(), ApplicationError> {
        let target = self
            .catalog
            .target(delivery.user_id, delivery.library_id)
            .await;
        let profile = match &target {
            Ok(target) => self.catalog.profile(target).await,
            Err(error) => Err(error.clone()),
        };
        let limit = profile
            .as_ref()
            .map(|profile| profile.maximum_writes as usize)
            .unwrap_or(MAX_BATCH)
            .clamp(1, MAX_BATCH);
        let writes = self.store.claim_writes(delivery, limit).await?;
        if writes.is_empty() {
            return Ok(());
        }
        let target = match target {
            Ok(target) => target,
            Err(error) => {
                for write in &writes {
                    self.settle(write, preparation_error(write, &error.message))
                        .await?;
                }
                return Ok(());
            }
        };
        let ready = self.prepare_batch(&target, &profile, &writes).await?;
        if ready.is_empty() {
            return Ok(());
        }
        let profile = profile?;
        self.dispatch_batch(delivery, &target, &profile, writes, ready)
            .await
    }

    async fn prepare_batch(
        &self,
        target: &LibraryTarget,
        profile: &Result<Profile, ApplicationError>,
        writes: &[ClaimedWrite],
    ) -> Result<BTreeMap<Uuid, Write>, ApplicationError> {
        let mut observed = self
            .read_items(
                target,
                profile.as_ref().ok(),
                writes
                    .iter()
                    .map(|write| write.document.item_key.clone())
                    .collect(),
            )
            .await;
        let mut ready = BTreeMap::new();
        for write in writes {
            let item = match &mut observed {
                Ok(items) => items.remove(&write.document.item_key).transpose(),
                Err(error) => Err(error.clone()),
            };
            let prepared = if write.status == WriteStatus::ReadingBack {
                self.read_back(
                    target,
                    write,
                    item.ok().flatten(),
                    "The sync stopped before Trakkin could confirm this change",
                )
                .await
                .map(Prepared::Settle)
            } else {
                match item {
                    Ok(current) => self.prepare(target, write, current, profile).await,
                    Err(error) => Err(error),
                }
            };
            match prepared {
                Ok(Prepared::Dispatch(route)) => {
                    ready.insert(write.id, route);
                }
                Ok(Prepared::Settle(result)) => self.settle(write, result).await?,
                Err(error) => {
                    if write.status == WriteStatus::Queued
                        && write.preflight_failures < 4
                        && let Some(advice) = error.retry().filter(|advice| advice.retryable)
                    {
                        let delay = advice
                            .after
                            .as_ref()
                            .map(|after| {
                                Duration::new(after.seconds as u64, after.nanoseconds as u32)
                            })
                            .unwrap_or_default()
                            .max(Duration::from_secs(2 << write.preflight_failures));
                        self.store
                            .defer_write(
                                write,
                                &error.message,
                                delay,
                                error.code == ApplicationErrorCode::ProviderRateLimited,
                            )
                            .await?;
                    } else {
                        self.settle(write, preparation_error(write, &error.message))
                            .await?;
                    }
                }
            }
        }
        Ok(ready)
    }

    async fn dispatch_batch(
        &self,
        delivery: &Delivery,
        target: &LibraryTarget,
        profile: &Profile,
        writes: Vec<ClaimedWrite>,
        mut ready: BTreeMap<Uuid, Write>,
    ) -> Result<(), ApplicationError> {
        let ids = ready.keys().copied().collect::<Vec<_>>();
        let reservations: Vec<_> = ready
            .iter()
            .filter_map(|(&write, route)| {
                let event = route.event.as_ref()?;
                Some(HistoryReservation {
                    write,
                    item: &route.item,
                    event: event.id.as_deref()?,
                    time: event.time.sort_timestamp()?,
                    tolerance: HISTORY_TOLERANCE,
                })
            })
            .collect();
        let marked = self.mark_dispatched(delivery, &ids, &reservations).await?;
        let mut requests = Vec::with_capacity(marked.attempts.len());
        let mut dispatched = Vec::with_capacity(marked.attempts.len());
        let mut waiting = Vec::new();
        for mut write in writes {
            let Some(route) = ready.remove(&write.id) else {
                continue;
            };
            if let Some(&attempts) = marked.attempts.get(&write.id) {
                write.status = WriteStatus::Dispatching;
                write.attempts = attempts;
                requests.push(route);
                dispatched.push(write);
            } else {
                waiting.push(write);
            }
        }
        if !requests.is_empty() {
            let outcomes = self.catalog.gateway.write_batch(target, requests).await;
            self.confirm_delivery(target, profile, dispatched, outcomes)
                .await?;
        }
        for mut write in waiting {
            let settlement = if marked.previously_reserved.contains(&write.id) {
                write.status = WriteStatus::ReadingBack;
                self.read_back(
                    target,
                    &write,
                    None,
                    "Trakkin won't send this play again because it may already be in the destination history",
                )
                .await?
            } else {
                Settlement::outdated(
                    &write,
                    "Your library or policy changed before Trakkin could send this.",
                )
            };
            self.settle(&write, settlement).await?;
        }
        Ok(())
    }

    async fn prepare(
        &self,
        target: &LibraryTarget,
        write: &ClaimedWrite,
        current: Option<Item>,
        profile: &Result<Profile, ApplicationError>,
    ) -> Result<Prepared, ApplicationError> {
        let outdated = |reason| Prepared::Settle(Settlement::outdated(write, reason));
        let events = &write.document.events;
        if let [event] = events.as_slice()
            && self
                .catalog
                .store
                .nearby_event(target.id, event, HISTORY_TOLERANCE)
                .await?
        {
            return Ok(blocked(
                "A play close to this time needs review. Trakkin didn't add another one.",
            ));
        }
        let Some(current) = current else {
            return Ok(blocked("The provider did not return the destination item"));
        };
        let profile = match profile {
            Ok(profile) if profile.maximum_writes > 0 => profile,
            Ok(_) => return Ok(blocked("The destination does not accept writes")),
            Err(error) => return Err(error.clone()),
        };
        {
            let cached = self
                .catalog
                .store
                .item(write.user_id, target.id, &current.key)
                .await?;
            if current.interpretation() != write.document.interpretation
                || !cached.same_interpretation(&current)
            {
                self.catalog.store.record(target, &current).await?;
                return Ok(outdated(
                    "The destination item or its supported fields changed after planning.",
                ));
            }
            if !same_values(
                &write.document.guarded_values(&cached),
                &write.document.before,
            ) {
                return Ok(outdated("The destination changed after planning."));
            }
        }
        if profile.mutation.as_ref().is_some_and(|m| m.checks_revision)
            && current
                .state
                .as_ref()
                .and_then(|s| s.revision.as_ref())
                .is_none()
        {
            return Ok(blocked("The provider requires a destination revision"));
        }
        let operations = write
            .document
            .fields
            .iter()
            .filter_map(|value| routes::channel(&value.field))
            .chain((!events.is_empty()).then_some(super::Channel::History));
        let effects = WriteEffects::new(
            Some(profile),
            operations,
            write.document.operation == Operation::Create,
        );
        if effects != write.document.effects || profile.mutation != write.document.mutation {
            return Ok(outdated("The provider changed how it applies this update."));
        }
        let locks = self
            .store
            .locks(write.library_id, &write.document.item_key)
            .await?;
        if write.document.blocked(&locks) {
            return Ok(outdated("A field this change would affect is now locked."));
        }
        if events.is_empty()
            && matches_write(&current, &write.document)
            && write.document.confirms_pass(&current)
        {
            return Ok(Prepared::Settle(
                Settlement::applied().observed(target, current, false),
            ));
        }
        if !same_values(
            &write.document.guarded_values(&current),
            &write.document.before,
        ) {
            self.catalog.store.record(target, &current).await?;
            return Ok(Prepared::Settle(Settlement::review(
                write,
                &current,
                "The destination changed after planning.",
            )));
        }
        let Some(capabilities) = profile.capabilities_for(&current) else {
            return Ok(blocked(
                "The provider no longer lists the capabilities for this item.",
            ));
        };
        let Some(state) = &current.state else {
            return Ok(blocked("The provider did not return the destination state"));
        };
        // Adding one episode can add its whole show, so later writes may find their entry in place.
        let operation = match write.document.operation {
            Operation::Create if state.tracked && events.is_empty() => Operation::Update,
            Operation::Create if state.tracked => Operation::AppendEvent,
            Operation::Create => Operation::Create,
            operation if state.tracked => operation,
            _ => {
                return Ok(outdated(
                    "The item was removed from the destination after planning.",
                ));
            }
        };
        if operation == Operation::Create
            && (!capabilities.creatable || !write.rules.create_entries)
        {
            return Ok(blocked("Entry creation is not permitted"));
        }
        self.catalog.store.record(target, &current).await?;
        if !events.is_empty() {
            let [event] = events.as_slice() else {
                return Ok(blocked("A history write must contain exactly one event"));
            };
            if !write.document.fields.is_empty()
                || !profile.write_events
                || !capabilities.append_history
            {
                return Ok(blocked("The destination cannot append this item's history"));
            }
            if event.id.is_none() || event.time.sort_timestamp().is_none() {
                return Ok(blocked("History is missing its origin or date"));
            }
            return Ok(Prepared::Dispatch(Write {
                operation_id: write.id,
                item: current.key,
                fields: Vec::new(),
                event: Some(event.clone()),
                operation,
                expected_revision: current.state.and_then(|state| state.revision),
            }));
        }
        if self.store.has_unconfirmed_write(write).await? {
            return Ok(Prepared::Settle(Settlement::report(
                WriteStatus::Uncertain,
                "The provider didn't confirm the previous change. Trakkin won't send it again.",
            )));
        }
        if write.document.operation == Operation::Remove
            && (!capabilities.removable
                || !write.document.fields.is_empty()
                || !profile.mutation.as_ref().is_some_and(|m| m.checks_revision))
        {
            return Ok(blocked("The provider cannot safely remove this entry"));
        }
        if write.document.operation == Operation::Remove
            && write.document.origin == WriteOrigin::Policy
        {
            let Some(source) = &write.document.removal_source else {
                return Ok(blocked("No confirmed source removal"));
            };
            if !write.rules.review_removals
                || !self
                    .removal_current(write.user_id, source, &current)
                    .await?
            {
                return Ok(blocked("The original source removal could not be verified"));
            }
        }
        if let Err(error) = super::engine::validate_fields(&current, &write.document.fields) {
            return Ok(blocked(&error.message));
        }
        let starting_repeat = write.document.starts_repeat();
        for value in &write.document.fields {
            if !capabilities.can_write(value) {
                return Ok(blocked(
                    "The provider cannot write one of the selected fields",
                ));
            }
            if write.document.origin == WriteOrigin::Policy
                && !allowed(&write.rules, current.state.as_ref(), value, starting_repeat)
            {
                return Ok(blocked(
                    "A safeguard blocked this change after Trakkin checked the destination.",
                ));
            }
        }
        Ok(Prepared::Dispatch(Write {
            operation_id: write.id,
            item: current.key,
            fields: write.document.fields.clone(),
            event: None,
            operation,
            expected_revision: current.state.and_then(|state| state.revision),
        }))
    }

    async fn confirm_delivery(
        &self,
        target: &LibraryTarget,
        profile: &Profile,
        writes: Vec<ClaimedWrite>,
        outcomes: Result<
            BTreeMap<String, WriteOutcome>,
            crate::adapters::provider::library::GatewayError,
        >,
    ) -> Result<(), ApplicationError> {
        let (mut outcomes, error) = match outcomes {
            Ok(outcomes) => (outcomes, None),
            Err(error) => (BTreeMap::new(), Some(provider_error(error).message)),
        };
        let mut pending = Vec::new();
        for write in writes {
            let mut outcome = outcomes.remove(&write.document.item_key);
            let changed = matches!(outcome, Some(WriteOutcome::Applied(_)));
            if let Some(
                WriteOutcome::Applied(item)
                | WriteOutcome::Unchanged(item)
                | WriteOutcome::Conflicted(item)
                | WriteOutcome::History {
                    result: Ok(item), ..
                },
            ) = &mut outcome
            {
                profile.apply_to(item);
            }
            let event = write.document.events.first();
            if event.is_some()
                && let Some(WriteOutcome::History { native_id, .. }) = &outcome
            {
                self.store.save_receipt(&write, native_id).await?;
            }
            if !self.store.same_destination(&write).await? {
                self.settle(
                    &write,
                    Settlement::report(
                        WriteStatus::Uncertain,
                        "The destination changed after Trakkin sent the update. Check the original account.",
                    ),
                )
                .await?;
                continue;
            }
            let settlement = match outcome {
                Some(WriteOutcome::History { native_id, result }) if event.is_some() => {
                    let item = match result {
                        Ok(item) => item,
                        Err(message) => {
                            pending.push((write, message));
                            continue;
                        }
                    };
                    let mut observed = event.expect("history dispatch has one event").clone();
                    observed.id = Some(native_id.clone());
                    self.catalog
                        .store
                        .record_events(target, &[observed])
                        .await?;
                    Settlement::report(
                        WriteStatus::Applied,
                        format!("The provider confirmed this play with receipt {native_id}."),
                    )
                    .observed(target, *item, true)
                }
                Some(WriteOutcome::Applied(item) | WriteOutcome::Unchanged(item))
                    if event.is_none()
                        && item.key == write.document.item_key
                        && matches_write(&item, &write.document)
                        && write.document.confirms_pass(&item) =>
                {
                    let cached = self
                        .catalog
                        .store
                        .item(write.user_id, target.id, &item.key)
                        .await?;
                    if item.interpretation() != write.document.interpretation
                        || !cached.same_interpretation(&item)
                    {
                        Settlement::report(
                            WriteStatus::Uncertain,
                            "Provider changed item identity after dispatch",
                        )
                    } else {
                        Settlement::applied().observed(target, *item, changed)
                    }
                }
                Some(WriteOutcome::Conflicted(item)) if item.key == write.document.item_key => {
                    self.catalog.store.record(target, &item).await?;
                    Settlement::review(
                        &write,
                        &item,
                        "The destination changed while Trakkin was sending this.",
                    )
                }
                Some(WriteOutcome::Rejected {
                    message,
                    retry_after,
                    rate_limited,
                }) => {
                    if let Some(delay) = retry_after.filter(|_| write.attempts < 5) {
                        let delay =
                            delay.max(Duration::from_secs(1u64 << write.attempts.clamp(0, 8)));
                        self.store
                            .defer_write(&write, &message, delay, rate_limited)
                            .await?;
                        continue;
                    }
                    Settlement::report(WriteStatus::Failed, message)
                }
                outcome => {
                    let message = match outcome {
                        Some(WriteOutcome::Uncertain(message)) => message,
                        _ => error
                            .clone()
                            .unwrap_or_else(|| "The provider did not confirm the write".into()),
                    };
                    pending.push((write, message));
                    continue;
                }
            };
            self.settle(&write, settlement).await?;
        }
        let keys: Vec<_> = pending
            .iter()
            .map(|(write, _)| write.document.item_key.clone())
            .collect();
        let mut observed = if keys.is_empty() {
            BTreeMap::new()
        } else {
            self.read_items(target, Some(profile), keys)
                .await
                .unwrap_or_default()
        };
        for (write, message) in pending {
            let current = observed
                .remove(&write.document.item_key)
                .and_then(Result::ok);
            let settlement = self.read_back(target, &write, current, &message).await?;
            self.settle(&write, settlement).await?;
        }
        Ok(())
    }

    async fn read_back(
        &self,
        target: &LibraryTarget,
        write: &ClaimedWrite,
        item: Option<Item>,
        message: &str,
    ) -> Result<Settlement, ApplicationError> {
        if !self.store.same_destination(write).await? {
            return Ok(Settlement::report(
                WriteStatus::Uncertain,
                "The destination changed after Trakkin sent the update. Check the original account.",
            ));
        }
        if let [event] = write.document.events.as_slice() {
            let message = message.trim_end_matches('.');
            if item.is_none_or(|observed| {
                observed.interpretation() != write.document.interpretation
                    || !observed.state.is_some_and(|state| state.tracked)
            }) {
                return Ok(Settlement::report(
                    WriteStatus::Uncertain,
                    format!(
                        "{message}. Trakkin couldn't verify the original destination. The play may still show the date it was added."
                    ),
                ));
            }
            return self.confirm_event(target, write, event, message).await;
        }
        if let Some(item) = item {
            let cached = self
                .catalog
                .store
                .item(write.user_id, target.id, &item.key)
                .await?;
            if item.interpretation() == write.document.interpretation
                && cached.same_interpretation(&item)
            {
                if !write.document.confirms_pass(&item) {
                    self.catalog.store.record(target, &item).await?;
                    return Ok(Settlement::report(
                        WriteStatus::Uncertain,
                        "The provider did not confirm the expected repeat status, progress and completion count.",
                    ));
                }
                let confirmed = write
                    .document
                    .fields
                    .iter()
                    .filter(|field| matches_fields(&item, std::slice::from_ref(field)))
                    .cloned()
                    .collect::<Vec<_>>();
                if matches_write(&item, &write.document) {
                    return Ok(Settlement::report(
                        WriteStatus::Applied,
                        "The values match. Trakkin may not have made the change.",
                    )
                    .observed(target, item, false));
                }
                let mut outcome = Settlement::report(WriteStatus::Uncertain, message);
                outcome.confirmed = confirmed.into_iter().map(|v| v.field).collect();
                return Ok(outcome.observed(target, item, false));
            }
        }
        Ok(Settlement::report(WriteStatus::Uncertain, message))
    }

    async fn confirm_event(
        &self,
        target: &LibraryTarget,
        write: &ClaimedWrite,
        event: &Event,
        message: &str,
    ) -> Result<Settlement, ApplicationError> {
        let Some(native_id) = self.store.receipt(write).await? else {
            return Ok(Settlement::report(
                WriteStatus::Uncertain,
                format!(
                    "{message}. Trakkin has no receipt for this play. It may still show the date it was added."
                ),
            ));
        };
        let Moment::Instant(time) = event.time else {
            return Ok(Settlement::report(WriteStatus::Uncertain, message));
        };
        let confirmed = |native: &Event| {
            native.id.as_ref() == Some(&native_id)
                && native.item == event.item
                && native.kind == EventKind::Completed
                && matches!(native.time,Moment::Instant(at) if at.div_euclid(1000)==time.div_euclid(1000))
        };
        let success = || {
            Settlement::report(
                WriteStatus::Applied,
                format!("The play and its timestamp match receipt {native_id}."),
            )
        };
        let unknown = || {
            Settlement::report(
                WriteStatus::Uncertain,
                format!(
                    "{message}. Trakkin couldn't confirm the requested time for receipt {native_id}. The play may still show the date it was added."
                ),
            )
        };
        use trakkin_provider_sdk::{ClientError, common::FailureKind};

        use crate::adapters::provider::library::GatewayError;
        match self
            .catalog
            .gateway
            .get_event(target, &write.document.item_key, &native_id)
            .await
        {
            Ok(found) if confirmed(&found) => {
                self.catalog.store.record_events(target, &[found]).await?;
                return Ok(success());
            }
            Err(GatewayError::Call(ClientError::Provider(error)))
                if error.kind == FailureKind::Unsupported => {}
            _ => return Ok(unknown()),
        }
        let mut cursor = None;
        for _ in 0..8 {
            let Ok(page) = self
                .catalog
                .gateway
                .list_events(
                    target,
                    cursor,
                    100,
                    Some(time.saturating_sub(HISTORY_TOLERANCE)),
                    None,
                )
                .await
            else {
                break;
            };
            if let Some(found) = page.events.into_iter().find(confirmed) {
                self.catalog.store.record_events(target, &[found]).await?;
                return Ok(success());
            }
            let Some(next) = page.cursor else { break };
            cursor = Some(next);
        }
        Ok(unknown())
    }

    pub(super) async fn read_items(
        &self,
        target: &LibraryTarget,
        profile: Option<&Profile>,
        keys: Vec<String>,
    ) -> Result<BTreeMap<String, Result<Item, ApplicationError>>, ApplicationError> {
        let items = self
            .catalog
            .gateway
            .get_items(target, keys)
            .await
            .map_err(provider_error)?;
        let mut found = BTreeMap::new();
        for (key, item) in items {
            match item {
                ItemResult::Found(mut item) if item.key == key => {
                    if let Some(profile) = profile {
                        profile.apply_to(&mut item);
                    }
                    found.insert(key, Ok(*item));
                }
                ItemResult::Found(_) => {
                    return Err(ApplicationError::new(
                        ApplicationErrorCode::InvalidProviderData,
                        "Item readback returned a different key",
                    ));
                }
                ItemResult::Absent => self.catalog.store.retire(target, &key).await?,
                ItemResult::Unavailable(error) => {
                    found.insert(key, Err(error.into()));
                }
            }
        }
        Ok(found)
    }

    async fn settle(
        &self,
        write: &ClaimedWrite,
        outcome: Settlement,
    ) -> Result<(), ApplicationError> {
        tracing::debug!(
            run.id = %write.run_id,
            write.id = %write.id,
            write.attempt = write.attempts,
            write.status = ?outcome.status,
            "settling synchronization write"
        );
        let receipts = receipts(&write.document, &outcome);
        self.store
            .complete_write(
                write,
                outcome.status,
                outcome.explanation.as_deref(),
                outcome.revised.as_deref(),
                &receipts,
                outcome.observed.as_deref(),
            )
            .await?;
        Ok(())
    }
}

fn receipts(
    write: &ProposedWrite,
    outcome: &Settlement,
) -> Vec<crate::storage::sync::EffectReceipt> {
    use crate::storage::sync::EffectReceipt;
    let applied = outcome.status == WriteStatus::Applied;
    let mut effects = write
        .fields
        .iter()
        .map(|v| EffectReceipt {
            channel: routes::channel(&v.field).expect("only writable fields have receipts"),
            field: Some(v.field.clone()),
            event: None,
            confirmed: applied || outcome.confirmed.contains(&v.field),
        })
        .collect::<Vec<_>>();
    effects.extend(write.events.iter().map(|event| EffectReceipt {
        channel: super::Channel::History,
        field: None,
        event: event.id.clone(),
        confirmed: applied,
    }));
    for &channel in &write.effects.channels {
        if !effects.iter().any(|e| e.channel == channel) {
            effects.push(EffectReceipt {
                channel,
                field: None,
                event: None,
                confirmed: false,
            });
        }
    }
    effects
}

fn matches_write(item: &Item, write: &ProposedWrite) -> bool {
    if write.operation == Operation::Remove {
        return item.state.as_ref().is_some_and(|state| !state.tracked);
    }
    matches_fields(item, &write.fields)
}

fn matches_fields(item: &Item, fields: &[FieldValue]) -> bool {
    item.state.as_ref().is_some_and(|state| {
        fields.iter().all(|value| {
            (state.tracked
                || matches!(value.field, Field::Membership { .. })
                    && value.value == Some(ItemValue::Flag(false)))
                && state.value(&value.field) == Some(&value.value)
        })
    })
}

fn blocked(message: &str) -> Prepared {
    Prepared::Settle(Settlement::report(WriteStatus::Blocked, message))
}

fn preparation_error(write: &ClaimedWrite, message: &str) -> Settlement {
    let status = if write.status == WriteStatus::ReadingBack {
        WriteStatus::Uncertain
    } else {
        WriteStatus::Failed
    };
    Settlement::report(status, message)
}
