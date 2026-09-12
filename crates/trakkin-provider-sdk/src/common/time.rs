use std::time::Duration;

pub(crate) const MAX_DURATION_SECONDS: u64 = 315_576_000_000;

pub(crate) fn nonnegative_duration(value: &prost_types::Duration) -> Option<Duration> {
    let seconds = u64::try_from(value.seconds).ok()?;
    if seconds > MAX_DURATION_SECONDS || !(0..1_000_000_000).contains(&value.nanos) {
        return None;
    }
    Some(Duration::new(seconds, value.nanos as u32))
}
