use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

use tokio::task::JoinSet;

use super::CatalogService;
use crate::{error::ApplicationErrorCode, storage::catalog::WatchKey};

#[derive(Default)]
struct Admission {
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
        sources
            .into_iter()
            .filter(|source| {
                self.failures
                    .get(source)
                    .is_none_or(|(next, _)| *next <= self.tick)
            })
            .collect()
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
    use uuid::Uuid;

    use super::*;

    #[test]
    fn failures_back_off_and_deployment_changes_clear_unsupported() {
        let mut policy = Admission::default();
        let mut sources = (1..=3)
            .map(|id| WatchKey {
                source: Uuid::from_u128(id),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        assert_eq!(policy.select(sources.clone()).len(), sources.len());
        let slow = sources[1];
        policy.stopped(sources[0], true);
        policy.stopped(slow, false);
        policy.stopped(slow, false);
        assert!(!policy.select(sources.clone()).contains(&slow));
        for _ in 0..30 {
            assert!(!policy.select(sources.clone()).contains(&sources[0]));
        }
        assert!(policy.select(sources.clone()).contains(&slow));
        sources[0].generation += 1;
        assert!(policy.select(sources.clone()).contains(&sources[0]));
    }
}
