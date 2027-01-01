use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use tokio::{
    sync::watch,
    task::{AbortHandle, Id, JoinError, JoinSet},
    time::{MissedTickBehavior, interval},
};
use uuid::Uuid;

use super::CatalogService;
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    storage::catalog::FollowKey,
};

const REFRESH_INTERVAL: Duration = Duration::from_secs(45);
const CAPACITY: usize = 128;
const ROTATE: usize = 16;

#[derive(Default)]
struct Admission {
    cursor: Option<Uuid>,
    failures: BTreeMap<FollowKey, (u64, u32)>,
    tick: u64,
}

#[derive(Default)]
struct Followers {
    admission: Admission,
    desired: BTreeSet<FollowKey>,
    active: BTreeMap<FollowKey, AbortHandle>,
    tasks: JoinSet<Result<(), ApplicationError>>,
}

impl Admission {
    fn stopped(&mut self, key: FollowKey, unsupported: bool) {
        let (next, count) = self.failures.entry(key).or_default();
        *next = if unsupported {
            // A new provider release changes the follow key and makes the library eligible again.
            u64::MAX
        } else {
            self.tick + (1 << (*count).min(6))
        };
        *count += 1;
    }

    fn select(&mut self, libraries: Vec<FollowKey>) -> BTreeSet<FollowKey> {
        self.tick += 1;
        self.failures
            .retain(|key, _| libraries.binary_search(key).is_ok());
        let mut ready = libraries
            .into_iter()
            .filter(|key| {
                self.failures
                    .get(key)
                    .is_none_or(|(next, _)| *next <= self.tick)
            })
            .collect::<Vec<_>>();
        if ready.len() > CAPACITY {
            if let Some(cursor) = self.cursor {
                let offset = ready.partition_point(|key| key.library_id <= cursor);
                ready.rotate_left(offset);
            }
            self.cursor = Some(ready[ROTATE - 1].library_id);
            ready.truncate(CAPACITY);
        }
        ready.into_iter().collect()
    }
}

impl Followers {
    fn refresh(&mut self, libraries: Vec<FollowKey>) {
        self.desired = self.admission.select(libraries);
        for (key, handle) in &self.active {
            if !self.desired.contains(key) {
                handle.abort();
            }
        }
    }

    fn stopped(&mut self, result: Result<(Id, Result<(), ApplicationError>), JoinError>) {
        let id = match &result {
            Ok((id, _)) => *id,
            Err(error) => error.id(),
        };
        let Some(key) = self
            .active
            .iter()
            .find_map(|(key, handle)| (handle.id() == id).then_some(*key))
        else {
            return;
        };
        self.active.remove(&key);
        let unsupported = match result {
            Ok((_, Ok(()))) => false,
            Ok((_, Err(error))) => {
                let unsupported = error.code == ApplicationErrorCode::ProviderUnsupported;
                tracing::debug!(
                    library.id = %key.library_id,
                    unsupported,
                    %error,
                    "library following stopped"
                );
                unsupported
            }
            // Rotation should not count against the next attempt.
            Err(error) if error.is_cancelled() => return,
            Err(error) => {
                tracing::error!(library.id = %key.library_id, %error, "library follower failed");
                false
            }
        };
        self.admission.stopped(key, unsupported);
        self.desired.remove(&key);
    }

    fn start_ready(&mut self, service: &CatalogService) {
        for &key in &self.desired {
            if self.tasks.len() >= CAPACITY {
                break;
            }
            self.active.entry(key).or_insert_with(|| {
                let service = service.clone();
                self.tasks
                    .spawn(async move { service.follow_library(key.user_id, key.library_id).await })
            });
        }
    }
}

impl CatalogService {
    pub async fn run_following(self, mut shutdown: watch::Receiver<bool>) {
        let mut schedule = interval(REFRESH_INTERVAL);
        schedule.set_missed_tick_behavior(MissedTickBehavior::Skip);
        let mut followers = Followers::default();
        while !*shutdown.borrow() {
            tokio::select! {
                _ = shutdown.changed() => break,
                _ = schedule.tick() => {
                    match self.store.followed_libraries().await {
                        Ok(libraries) => followers.refresh(libraries),
                        Err(error) => {
                            tracing::warn!(%error, "loading followed libraries failed");
                            continue;
                        }
                    }
                }
                Some(result) = followers.tasks.join_next_with_id() => followers.stopped(result),
            }
            followers.start_ready(&self);
        }
        followers.tasks.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permanent_streams_rotate_and_release_changes_clear_unsupported() {
        let mut policy = Admission::default();
        let mut libraries = (1..=417)
            .map(|id| FollowKey {
                library_id: Uuid::from_u128(id),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let first = policy.select(libraries.clone());
        for key in first.iter().take(52) {
            policy.stopped(*key, true);
        }
        let mut served = first;
        let slow = libraries[120];
        policy.stopped(slow, false);
        policy.stopped(slow, false);
        for turn in 0..30 {
            let selected = policy.select(libraries.clone());
            assert_eq!(selected.len(), CAPACITY);
            assert!(!selected.contains(&libraries[0]));
            if turn == 0 {
                assert!(!selected.contains(&slow));
            }
            served.extend(selected);
        }
        assert_eq!(served.len(), libraries.len());
        libraries[0].artifact = Uuid::from_u128(1);
        assert!((0..30).any(|_| policy.select(libraries.clone()).contains(&libraries[0])));
    }
}
