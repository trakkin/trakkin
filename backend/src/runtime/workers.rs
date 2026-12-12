use std::{collections::HashMap, future::Future, time::Duration};

use thiserror::Error;
use tokio::{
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

#[cfg(test)]
mod tests {
    use std::{future::pending, sync::Arc};

    use super::*;

    #[tokio::test]
    async fn worker_supervision_reports_unexpected_exit_by_name() {
        let mut workers = RuntimeWorkers::default();
        workers.spawn("watch", async {});
        let failure = workers.wait_for_failure().await;
        assert_eq!(failure.worker, "watch");
        assert!(failure.error.is_none());
    }

    #[tokio::test]
    async fn worker_supervision_reports_panic_by_name() {
        let mut workers = RuntimeWorkers::default();
        workers.spawn("apply", async { panic!("test worker failure") });
        let failure = workers.wait_for_failure().await;
        assert_eq!(failure.worker, "apply");
        assert!(failure.error.unwrap().is_panic());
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
