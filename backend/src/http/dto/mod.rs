pub(super) mod activity;
pub(super) mod auth;
pub(super) mod catalog;
pub(super) mod connections;
pub(super) mod images;
pub(super) mod logs;
pub(super) mod mappings;
pub(super) mod providers;
pub(super) mod scalars;
pub(super) mod sync;

use time::OffsetDateTime;

pub(super) fn timestamp(value: OffsetDateTime) -> i64 {
    value.unix_timestamp_nanos().div_euclid(1_000_000) as i64
}
