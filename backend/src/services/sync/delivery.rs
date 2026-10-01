use std::time::Duration;

use super::{ProposedWrite, SyncService, policy::allowed, same_values};
use crate::{
    adapters::provider::library::{ItemResult, SourceTarget, Write, WriteOutcome},
    error::{ApplicationError, ApplicationErrorCode, IntoApplicationError},
    models::{
        catalog::{FieldValue, Item, Profile},
        sync::Operation,
    },
    services::catalog::provider_error,
    storage::sync::{ClaimedWrite, WriteStatus},
};

const MAXIMUM_ATTEMPTS: i32 = 6;
const FIRST_RETRY: Duration = Duration::from_secs(15);

struct Settlement {
    status: WriteStatus,
    outcome: Option<&'static str>,
    explanation: Option<String>,
    revised: Option<Box<ProposedWrite>>,
}

enum Prepared {
    Dispatch(Write),
    Settle(Settlement),
}

impl Settlement {
    fn applied(outcome: &'static str) -> Self {
        Self {
            status: WriteStatus::Applied,
            outcome: Some(outcome),
            explanation: None,
            revised: None,
        }
    }

    fn report(status: WriteStatus, explanation: impl Into<String>) -> Self {
        Self {
            status,
            outcome: None,
            explanation: Some(explanation.into()),
            revised: None,
        }
    }

    fn review(write: &ClaimedWrite, current: &Item, explanation: &str) -> Self {
        if current.interpretation() != write.document.interpretation
            || !current.state.as_ref().is_some_and(|state| {
                state.tracked != (write.document.operation == Operation::Create)
            })
        {
            return Self::report(
                WriteStatus::Blocked,
                format!("{explanation}. Refresh the plan to re-evaluate this operation."),
            );
        }
        let mut revised = Box::new(write.document.clone());
        revised.before = current.observed(&revised.fields);
        Self {
            status: WriteStatus::Review,
            outcome: None,
            explanation: Some(explanation.into()),
            revised: Some(revised),
        }
    }
}

impl SyncService {
    pub async fn execute_next(&self) -> Result<bool, ApplicationError> {
        let Some(write) = self.store.claim_write().await? else {
            return Ok(false);
        };
        let settlement = match self.deliver(&write).await {
            Ok(settlement) => settlement,
            Err(error) => {
                if let Some(delay) = retry_delay(&error, write.attempts) {
                    tracing::info!(run.id = %write.run_id, ?delay, %error, "waiting to write");
                    self.store
                        .postpone_writes(&write, delay, &error.message)
                        .await?;
                    return Ok(true);
                }
                Settlement::report(WriteStatus::Failed, error.message)
            }
        };
        tracing::debug!(run.id=%write.run_id,write.id=%write.id,write.attempt=write.attempts,write.status=?settlement.status,"Settling synchronization write");
        self.store
            .finish_write(
                &write,
                settlement.status,
                settlement.outcome,
                settlement.explanation.as_deref(),
                settlement.revised.as_deref(),
            )
            .await?;
        Ok(true)
    }

    async fn deliver(&self, write: &ClaimedWrite) -> Result<Settlement, ApplicationError> {
        let target = self.catalog.target(write.source_id).await?;
        let profile = self.catalog.profile(&target).await?;
        let current = self
            .read_item(&target, &profile, &write.document.item_key)
            .await?;
        let request = match self.prepare(&target, write, current, &profile).await? {
            Prepared::Dispatch(request) => request,
            Prepared::Settle(settlement) => return Ok(settlement),
        };
        let mut outcome = self
            .catalog
            .gateway
            .write_batch(&target, vec![request])
            .await
            .map_err(provider_error)?
            .remove(&write.document.item_key);
        if let Some(
            WriteOutcome::Applied(item)
            | WriteOutcome::Unchanged(item)
            | WriteOutcome::Conflicted(item),
        ) = &mut outcome
        {
            profile.apply_to(item);
            self.catalog.store.record(&target, item).await?;
        }
        match outcome {
            Some(WriteOutcome::Applied(item)) if matches_fields(&item, &write.document.fields) => {
                Ok(Settlement::applied("changed"))
            }
            Some(WriteOutcome::Unchanged(item))
                if matches_fields(&item, &write.document.fields) =>
            {
                Ok(Settlement::applied("unchanged"))
            }
            Some(WriteOutcome::Conflicted(item)) => Ok(Settlement::review(
                write,
                &item,
                "Destination changed during dispatch",
            )),
            Some(WriteOutcome::Rejected(message)) => {
                Ok(Settlement::report(WriteStatus::Failed, message))
            }
            Some(WriteOutcome::Uncertain(message)) => Err(unconfirmed(message)),
            _ => Err(unconfirmed("The provider did not confirm the write")),
        }
    }

    async fn prepare(
        &self,
        target: &SourceTarget,
        write: &ClaimedWrite,
        current: Option<Item>,
        profile: &Profile,
    ) -> Result<Prepared, ApplicationError> {
        let Some(current) = current else {
            return Ok(blocked("The provider did not return the destination item"));
        };
        if profile.maximum_writes == 0 {
            return Ok(blocked("The destination does not accept writes"));
        }
        self.catalog.store.record(target, &current).await?;
        if current.interpretation() != write.document.interpretation {
            return Ok(blocked(
                "The destination item or its supported fields changed after planning. Preview the policy again.",
            ));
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
        if profile.mutation != write.document.mutation {
            return Ok(blocked(
                "The provider changed how it applies this update. Preview the policy again.",
            ));
        }
        if matches_fields(&current, &write.document.fields) {
            return Ok(Prepared::Settle(Settlement::applied("unchanged")));
        }
        if !same_values(
            &current.observed(&write.document.fields),
            &write.document.before,
        ) {
            return Ok(Prepared::Settle(Settlement::review(
                write,
                &current,
                "Destination state changed after planning",
            )));
        }
        let Some(capabilities) = profile.capabilities_for(&current) else {
            return Ok(blocked(
                "The provider no longer lists the capabilities for this item.",
            ));
        };
        let create = current.state.as_ref().is_some_and(|state| !state.tracked);
        if current.state.is_none() || create != (write.document.operation == Operation::Create) {
            return Ok(blocked(
                "The item was added to or removed from the destination after planning.",
            ));
        }
        if create && (!capabilities.creatable || !write.rules.create_entries) {
            return Ok(blocked("Entry creation is not permitted"));
        }
        for value in &write.document.fields {
            if !capabilities.can_write(value) {
                return Ok(blocked(
                    "The provider cannot write one of the selected fields",
                ));
            }
            if !allowed(&write.rules, current.state.as_ref(), value) {
                return Ok(blocked(
                    "A safeguard blocked this change after Trakkin checked the destination.",
                ));
            }
        }
        Ok(Prepared::Dispatch(Write {
            operation_id: write.id,
            item: current.key,
            fields: write.document.fields.clone(),
            operation: write.document.operation,
            expected_revision: current.state.and_then(|state| state.revision),
        }))
    }

    async fn read_item(
        &self,
        target: &SourceTarget,
        profile: &Profile,
        key: &str,
    ) -> Result<Option<Item>, ApplicationError> {
        let mut items = self
            .catalog
            .gateway
            .get_items(target, vec![key.to_owned()])
            .await
            .map_err(provider_error)?;
        match items.remove(key) {
            Some(ItemResult::Found(mut item)) if item.key == key => {
                profile.apply_to(&mut item);
                Ok(Some(*item))
            }
            Some(ItemResult::Found(_)) => Err(ApplicationError::new(
                ApplicationErrorCode::InvalidProviderData,
                "The provider returned a different item",
            )),
            Some(ItemResult::Absent) => {
                self.catalog.store.retire(target, key).await?;
                Ok(None)
            }
            Some(ItemResult::Unavailable(error)) => Err(error.into_application_error()),
            None => Ok(None),
        }
    }
}

fn matches_fields(item: &Item, fields: &[FieldValue]) -> bool {
    item.state.as_ref().is_some_and(|state| {
        state.tracked
            && fields
                .iter()
                .all(|value| state.value(&value.field) == Some(&value.value))
    })
}

fn blocked(message: &str) -> Prepared {
    Prepared::Settle(Settlement::report(WriteStatus::Blocked, message))
}

fn unconfirmed(message: impl Into<String>) -> ApplicationError {
    ApplicationError::new(ApplicationErrorCode::ProviderUnavailable, message)
}

fn retry_delay(error: &ApplicationError, attempts: i32) -> Option<Duration> {
    let temporary = matches!(
        error.code,
        ApplicationErrorCode::ProviderUnavailable | ApplicationErrorCode::ProviderRateLimited
    );
    if attempts >= MAXIMUM_ATTEMPTS || !temporary {
        return None;
    }
    let exponent = attempts.saturating_sub(1).unsigned_abs();
    let advised = error
        .retry()
        .and_then(|advice| advice.after.as_ref())
        .and_then(|after| u64::try_from(after.seconds).ok())
        .map(Duration::from_secs);
    Some(advised.unwrap_or(FIRST_RETRY * 2_u32.pow(exponent)))
}
