use std::{fmt::Display, future::Future, time::Duration};

use tokio::sync::watch;

pub struct IdleWait {
    minimum: Duration,
    delay: Duration,
}

impl Default for IdleWait {
    fn default() -> Self {
        Self::new(Duration::from_millis(250))
    }
}

impl IdleWait {
    pub fn new(minimum: Duration) -> Self {
        Self {
            minimum,
            delay: minimum,
        }
    }

    pub async fn after_cycle(
        &mut self,
        worked: bool,
        shutdown: &mut watch::Receiver<bool>,
    ) -> bool {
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

pub async fn run_worker<Cycle, Work, Error>(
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
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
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
                    std::future::pending::<Result<bool, &str>>().await
                })
                .await;
            })
        };
        entered.notified().await;
        sender.send(true).unwrap();
        running.await.unwrap();
        assert!(dropped.load(Ordering::SeqCst));
    }
}
