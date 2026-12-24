use std::sync::LazyLock;

use tracing::{Dispatch, Subscriber, subscriber::NoSubscriber};

#[cfg(feature = "embedded-database")]
#[path = "../tests/support/database.rs"]
mod database;

#[cfg(feature = "embedded-database")]
pub(crate) use database::prepared_directory;

static INERT: LazyLock<[Dispatch; 2]> = LazyLock::new(|| {
    [
        Dispatch::new(NoSubscriber::new()),
        Dispatch::new(NoSubscriber::new()),
    ]
});

pub(crate) fn capture(subscriber: impl Subscriber + Send + Sync + 'static) -> Dispatch {
    LazyLock::force(&INERT);
    let dispatch = Dispatch::new(subscriber);
    tracing::callsite::rebuild_interest_cache();
    dispatch
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    use super::*;

    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_call_site_first_reached_without_a_subscriber_still_reaches_a_capture() {
        let output = Shared::default();
        let writer = output.clone();
        let dispatch = capture(
            tracing_subscriber::fmt()
                .with_writer(move || writer.clone())
                .finish(),
        );
        let reach = || tracing::warn!(event.name = "testing.reached", "Reached");
        std::thread::spawn(reach).join().unwrap();
        tracing::dispatcher::with_default(&dispatch, reach);
        let logged = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
        assert!(logged.contains("testing.reached"), "{logged:?}");
    }
}
