use std::time::Duration;

use tokio::{task_local, time::Instant};

use super::{Failure, FailureKind, Result};

task_local! {
    /// When the caller of the current call stops waiting for an answer.
    pub(crate) static DEADLINE: Instant;
}

/// The time left to answer the current call, or nothing outside of one.
pub fn remaining_budget() -> Option<Duration> {
    DEADLINE
        .try_with(|deadline| deadline.saturating_duration_since(Instant::now()))
        .ok()
}

/// Call this before each write to a service, so the last one isn't cut off and left uncertain.
pub fn require_budget(minimum: Duration) -> Result<()> {
    if remaining_budget().is_some_and(|remaining| remaining < minimum) {
        return Err(Failure::new(
            FailureKind::Unavailable,
            "There wasn't enough time left for another change.",
        ));
    }
    Ok(())
}
