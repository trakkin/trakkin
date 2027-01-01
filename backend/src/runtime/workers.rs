use std::{collections::HashMap, fmt::Display, future::Future, time::Duration};

use thiserror::Error;
use tokio::{
    sync::watch,
    task::{AbortHandle, Id, JoinError, JoinSet},
    time::timeout,
};

#[derive(Default)]
pub(super) struct RuntimeWorkers {
    tasks: JoinSet<()>,
    pub(super) handles: Vec<AbortHandle>,
    names: HashMap<Id, &'static str>,
}

#[derive(Debug, Error)]
#[error("background worker {worker} stopped unexpectedly")]
pub struct WorkerFailure {
    worker: &'static str,
    #[source]
    error: Option<JoinError>,
}

struct IdleWait {
    minimum: Duration,
    delay: Duration,
}

impl RuntimeWorkers {
    pub(super) fn spawn(
        &mut self,
        name: &'static str,
        task: impl Future<Output = ()> + Send + 'static,
    ) {
        let handle = self.tasks.spawn(task);
        self.names.insert(handle.id(), name);
        self.handles.push(handle);
    }

    pub(super) fn len(&self) -> usize {
        self.tasks.len()
    }

    pub(super) async fn wait_for_failure(&mut self) -> WorkerFailure {
        let exit = self
            .tasks
            .join_next_with_id()
            .await
            .expect("the running host owns workers");
        let (id, error) = match exit {
            Ok((id, ())) => (id, None),
            Err(error) => (error.id(), Some(error)),
        };
        WorkerFailure {
            worker: self.names.remove(&id).expect("worker is named"),
            error,
        }
    }

    pub(super) async fn finish(mut self, grace_period: Duration) -> Option<WorkerFailure> {
        let mut failure = None;
        let graceful = timeout(grace_period, async {
            while let Some(exit) = self.tasks.join_next_with_id().await {
                self.record_shutdown_exit(exit, &mut failure);
            }
        })
        .await;
        if graceful.is_err() {
            tracing::warn!(
                workers = self.tasks.len(),
                "workers exceeded the shutdown deadline; aborting"
            );
            self.tasks.abort_all();
            while let Some(exit) = self.tasks.join_next_with_id().await {
                self.record_shutdown_exit(exit, &mut failure);
            }
        }
        failure
    }

    fn record_shutdown_exit(
        &mut self,
        exit: Result<(Id, ()), JoinError>,
        failure: &mut Option<WorkerFailure>,
    ) {
        match exit {
            Ok((id, ())) => {
                self.names.remove(&id);
            }
            Err(error) => {
                let worker = self.names.remove(&error.id()).expect("worker is named");
                if !error.is_cancelled() {
                    let error = WorkerFailure {
                        worker,
                        error: Some(error),
                    };
                    tracing::error!(%error, "worker failed during shutdown");
                    failure.get_or_insert(error);
                }
            }
        }
    }
}

impl Default for IdleWait {
    fn default() -> Self {
        Self::new(Duration::from_millis(250))
    }
}

impl IdleWait {
    fn new(minimum: Duration) -> Self {
        Self {
            minimum,
            delay: minimum,
        }
    }

    async fn after_cycle(&mut self, worked: bool, shutdown: &mut watch::Receiver<bool>) -> bool {
        if *shutdown.borrow() || shutdown.has_changed().is_err() {
            return false;
        }
        if worked {
            self.delay = self.minimum;
            tokio::task::yield_now().await;
            return !*shutdown.borrow();
        }
        let delay = self.delay;
        self.delay = self.delay.saturating_mul(2).min(Duration::from_secs(2));
        tokio::select! {
            changed = shutdown.changed() => changed.is_ok() && !*shutdown.borrow(),
            _ = tokio::time::sleep(delay) => true,
        }
    }
}

pub(super) async fn run_worker<Cycle, Work, Error>(
    worker: &'static str,
    mut shutdown: watch::Receiver<bool>,
    mut cycle: Cycle,
) where
    Cycle: FnMut() -> Work,
    Work: Future<Output = Result<bool, Error>>,
    Error: Display,
{
    let mut idle = IdleWait::default();
    loop {
        if *shutdown.borrow() || shutdown.has_changed().is_err() {
            return;
        }
        let worked = tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() { return; }
                continue;
            }
            result = cycle() => match result {
                Ok(worked) => worked,
                Err(error) => {
                    tracing::error!(worker, error = %error, "worker cycle failed");
                    false
                }
            },
        };
        if !idle.after_cycle(worked, &mut shutdown).await {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        future::pending,
        sync::{
            Arc,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
    };

    use tokio::sync::Notify;

    use super::*;

    struct CycleGuard(Arc<AtomicBool>);

    impl Drop for CycleGuard {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn idle_wait_resets_after_work_and_stops_for_shutdown_or_closed_channels() {
        let (sender, mut receiver) = watch::channel(false);
        let mut idle = IdleWait {
            delay: Duration::from_secs(2),
            ..Default::default()
        };
        assert!(idle.after_cycle(true, &mut receiver).await);
        assert_eq!(idle.delay, idle.minimum);
        sender.send(true).unwrap();
        assert!(!idle.after_cycle(false, &mut receiver).await);
        let (sender, mut receiver) = watch::channel(false);
        drop(sender);
        assert!(!idle.after_cycle(false, &mut receiver).await);
    }

    #[tokio::test]
    async fn worker_recovers_after_failure_and_does_not_start_after_shutdown() {
        let attempts = AtomicUsize::new(0);
        let (sender, receiver) = watch::channel(false);
        run_worker("test", receiver, || async {
            if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err("cycle failed");
            }
            sender.send(true).unwrap();
            Ok(true)
        })
        .await;
        run_worker("test", sender.subscribe(), || async {
            attempts.fetch_add(1, Ordering::SeqCst);
            Ok::<_, &str>(true)
        })
        .await;
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn shutdown_drops_an_in_flight_cycle() {
        let dropped = Arc::new(AtomicBool::new(false));
        let entered = Arc::new(Notify::new());
        let (sender, receiver) = watch::channel(false);
        let running = {
            let dropped = dropped.clone();
            let entered = entered.clone();
            tokio::spawn(async move {
                run_worker("test", receiver, || async {
                    let _guard = CycleGuard(dropped.clone());
                    entered.notify_one();
                    pending::<Result<bool, &str>>().await
                })
                .await;
            })
        };
        entered.notified().await;
        sender.send(true).unwrap();
        running.await.unwrap();
        assert!(dropped.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn supervision_names_the_worker_that_stopped_or_panicked() {
        let mut workers = RuntimeWorkers::default();
        workers.spawn("watch", async {});
        let stopped = workers.wait_for_failure().await;
        assert_eq!(stopped.worker, "watch");
        assert!(stopped.error.is_none());
        workers.spawn("apply", async { panic!("test worker failure") });
        let panicked = workers.wait_for_failure().await;
        assert_eq!(panicked.worker, "apply");
        assert!(panicked.error.unwrap().is_panic());
    }

    #[tokio::test]
    async fn worker_shutdown_aborts_and_joins_tasks_that_miss_the_deadline() {
        let mut workers = RuntimeWorkers::default();
        let owned = Arc::new(());
        let pending = {
            let owned = owned.clone();
            async move {
                pending::<()>().await;
                drop(owned);
            }
        };
        workers.spawn("completed", async {});
        workers.spawn("stalled", pending);

        assert!(workers.finish(Duration::from_millis(10)).await.is_none());
        assert_eq!(Arc::strong_count(&owned), 1);
    }
}
