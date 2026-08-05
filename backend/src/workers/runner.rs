use std::{fmt::Display, future::Future, time::Duration};

use tokio::sync::{Notify, watch};

const IDLE_WAIT: Duration = Duration::from_secs(1);

pub async fn run_worker<Cycle, Work, Error>(
    worker: &'static str,
    wake: &Notify,
    mut shutdown: watch::Receiver<bool>,
    mut cycle: Cycle,
) where
    Cycle: FnMut() -> Work,
    Work: Future<Output = Result<bool, Error>>,
    Error: Display,
{
    loop {
        let worked = tokio::select! {
            biased;
            _ = shutdown.wait_for(|stop| *stop) => return,
            result = cycle() => result.unwrap_or_else(|error| {
                tracing::error!(worker, %error, "worker cycle failed");
                false
            }),
        };
        if !worked {
            tokio::select! {
                _ = shutdown.wait_for(|stop| *stop) => return,
                () = wake.notified() => {}
                () = tokio::time::sleep(IDLE_WAIT) => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_worker_recovers_after_a_failure_and_stops_on_shutdown() {
        let (sender, receiver) = watch::channel(false);
        let attempts = Cell::new(0);
        run_worker("test", &Notify::new(), receiver, async || {
            attempts.set(attempts.get() + 1);
            if attempts.get() == 1 {
                return Err("cycle failed");
            }
            sender.send(true).unwrap();
            Ok(true)
        })
        .await;
        assert_eq!(attempts.get(), 2);
    }
}
