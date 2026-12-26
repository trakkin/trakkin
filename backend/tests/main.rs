#![cfg(feature = "embedded-database")]

mod adapters {
    #[cfg(unix)]
    mod providers;
    #[cfg(unix)]
    mod transfer;
}

mod http {
    mod connections;
}

mod runtime {
    #[cfg(unix)]
    mod host;
    mod startup;
}

mod services {
    mod activity;
    mod library_preview;
    mod sync_queues;
    mod wire_replies;
}

mod storage {
    mod database;
    mod mapping_scale;
    mod providers;
}

mod support;

mod workers {
    mod discovery;
}
