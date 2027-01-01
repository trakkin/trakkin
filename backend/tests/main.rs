#![cfg(all(unix, feature = "embedded-database"))]

mod adapters {
    mod transfer;
}

mod runtime {
    mod host;
}

mod services {
    mod activity;
    mod catalog;
    mod connections;
    mod sync;
}

mod storage {
    mod discovery;
    mod mapping_sources;
    mod mappings;
    mod ownership;
}

mod support;
