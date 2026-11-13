use std::{future::Future, time::Duration};

use tokio::{
    task::{AbortHandle, JoinSet},
    time::timeout,
};

#[derive(Default)]
pub(super) struct RuntimeWorkers {
    tasks: JoinSet<()>,
    pub(super) handles: Vec<AbortHandle>,
}

impl RuntimeWorkers {
    pub(super) fn spawn(&mut self, task: impl Future<Output = ()> + Send + 'static) {
        self.handles.push(self.tasks.spawn(task));
    }

    pub(super) fn len(&self) -> usize {
        self.tasks.len()
    }

    pub(super) async fn finish(mut self, grace_period: Duration) {
        let graceful = timeout(grace_period, async {
            while self.tasks.join_next().await.is_some() {}
        })
        .await;
        if graceful.is_err() {
            tracing::warn!(
                workers = self.tasks.len(),
                "workers exceeded the shutdown deadline; aborting"
            );
            self.tasks.shutdown().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{future::pending, sync::Arc};

    use super::*;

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
        workers.spawn(async {});
        workers.spawn(pending);

        workers.finish(Duration::from_millis(10)).await;
        assert_eq!(Arc::strong_count(&owned), 1);
    }
}
