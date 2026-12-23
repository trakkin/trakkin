use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use tokio::task::JoinSet;
use uuid::Uuid;

use super::CatalogService;
use crate::{error::ApplicationErrorCode, storage::catalog::WatchKey};

const CAPACITY: usize = 128;
const ROTATE: usize = 16;

#[derive(Default)]
struct Admission {
    cursor: Option<Uuid>,
    failures: BTreeMap<WatchKey, (u64, u32)>,
    tick: u64,
}

impl Admission {
    fn stopped(&mut self, key: WatchKey, unsupported: bool) {
        let (next, count) = self.failures.entry(key).or_default();
        *next = if unsupported {
            u64::MAX
        } else {
            self.tick + (1 << (*count).min(6))
        };
        *count += 1;
    }

    fn select(&mut self, sources: Vec<WatchKey>) -> BTreeSet<WatchKey> {
        self.tick += 1;
        self.failures
            .retain(|key, _| sources.binary_search(key).is_ok());
        let mut ready = sources
            .into_iter()
            .filter(|source| {
                self.failures
                    .get(source)
                    .is_none_or(|(next, _)| *next <= self.tick)
            })
            .collect::<Vec<_>>();
        if ready.len() > CAPACITY {
            if let Some(cursor) = self.cursor {
                let offset = ready.partition_point(|key| key.source <= cursor);
                ready.rotate_left(offset);
            }
            self.cursor = Some(ready[ROTATE - 1].source);
            ready.truncate(CAPACITY);
        }
        ready.into_iter().collect()
    }
}

impl CatalogService {
    pub async fn run_watches(self, mut shutdown: tokio::sync::watch::Receiver<bool>) {
        let mut schedule = tokio::time::interval(Duration::from_secs(45));
        schedule.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut admission = Admission::default();
        let mut tasks = JoinSet::new();
        let mut active = BTreeMap::<WatchKey, tokio::task::AbortHandle>::new();
        let mut desired = BTreeSet::new();
        while !*shutdown.borrow() {
            tokio::select! {
                _=shutdown.changed()=>break,
                _=schedule.tick()=>{
                    let Ok(sources)=self.store.available_sources().await else{continue;};
                    desired=admission.select(sources);
                    for (key,handle) in &active {if !desired.contains(key){handle.abort();}}
                }
                Some(result)=tasks.join_next_with_id(),if !tasks.is_empty()=>{
                    let (id,unsupported)=match result{Ok((id,unsupported))=>(id,Some(unsupported)),Err(error)=>(error.id(),error.is_panic().then_some(false))};
                    if let Some(key)=active.iter().find_map(|(key,handle)|(handle.id()==id).then_some(*key)){
                        active.remove(&key);
                        if let Some(unsupported)=unsupported{admission.stopped(key,unsupported);desired.remove(&key);}
                    }
                }
            }
            for &key in &desired {
                if tasks.len() >= CAPACITY {
                    break;
                }
                active.entry(key).or_insert_with(||{
                    let service=self.clone();
                    tasks.spawn(async move{
                        let result=service.watch_source(key.user_id,key.source).await;
                        let unsupported=matches!(result,Err(ref error) if error.code==ApplicationErrorCode::ProviderUnsupported);
                        tracing::debug!(source=%key.source,unsupported,"Watch stopped; periodic scan remains enabled");
                        unsupported
                    })
                });
            }
        }
        tasks.shutdown().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permanent_streams_rotate_and_release_changes_clear_unsupported() {
        let mut policy = Admission::default();
        let mut sources = (1..=417)
            .map(|id| WatchKey {
                source: Uuid::from_u128(id),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let first = policy.select(sources.clone());
        for key in first.iter().take(52) {
            policy.stopped(*key, true);
        }
        let mut served = first;
        let slow = sources[120];
        policy.stopped(slow, false);
        policy.stopped(slow, false);
        for turn in 0..30 {
            let selected = policy.select(sources.clone());
            assert_eq!(selected.len(), CAPACITY);
            assert!(!selected.contains(&sources[0]));
            if turn == 0 {
                assert!(!selected.contains(&slow));
            }
            served.extend(selected);
        }
        assert_eq!(served.len(), sources.len());
        sources[0].artifact = Uuid::from_u128(1);
        assert!((0..30).any(|_| policy.select(sources.clone()).contains(&sources[0])));
    }
}
