use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::ValidationError;

const MIN_TIMESTAMP_SECONDS: i64 = -62_135_596_800;
const MAX_TIMESTAMP_SECONDS: i64 = 253_402_300_799;
pub(crate) const MAX_DURATION_SECONDS: u64 = 315_576_000_000;

pub fn now_milliseconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}

pub(crate) fn timestamp(milliseconds: i64) -> prost_types::Timestamp {
    prost_types::Timestamp {
        seconds: milliseconds.div_euclid(1000),
        nanos: (milliseconds.rem_euclid(1000) * 1_000_000) as i32,
    }
}

pub(crate) fn timestamp_milliseconds(
    value: prost_types::Timestamp,
) -> Result<i64, ValidationError> {
    if !(MIN_TIMESTAMP_SECONDS..=MAX_TIMESTAMP_SECONDS).contains(&value.seconds)
        || !(0..1_000_000_000).contains(&value.nanos)
        || value.nanos % 1_000_000 != 0
    {
        return Err(ValidationError::Invalid("timestamp in milliseconds"));
    }
    Ok(value.seconds * 1000 + i64::from(value.nanos / 1_000_000))
}

pub(crate) fn nonnegative_duration(value: &prost_types::Duration) -> Option<Duration> {
    let seconds = u64::try_from(value.seconds).ok()?;
    if seconds > MAX_DURATION_SECONDS || !(0..1_000_000_000).contains(&value.nanos) {
        return None;
    }
    Some(Duration::new(seconds, value.nanos as u32))
}

pub(crate) fn validate_timestamp(milliseconds: i64) -> Result<(), ValidationError> {
    timestamp_milliseconds(timestamp(milliseconds)).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn well_known_times_preserve_epoch_boundaries_and_reject_lossy_values() {
        for millis in [
            MIN_TIMESTAMP_SECONDS * 1000,
            -1001,
            -1,
            0,
            1,
            MAX_TIMESTAMP_SECONDS * 1000 + 999,
        ] {
            assert_eq!(timestamp_milliseconds(timestamp(millis)).unwrap(), millis);
        }
        assert_eq!(
            timestamp(-1),
            prost_types::Timestamp {
                seconds: -1,
                nanos: 999_000_000
            }
        );
        for value in [
            prost_types::Timestamp {
                seconds: 0,
                nanos: -1,
            },
            prost_types::Timestamp {
                seconds: 0,
                nanos: 1,
            },
            prost_types::Timestamp {
                seconds: 0,
                nanos: 1_000_000_000,
            },
            prost_types::Timestamp {
                seconds: MAX_TIMESTAMP_SECONDS + 1,
                nanos: 0,
            },
        ] {
            assert!(timestamp_milliseconds(value).is_err());
        }
        assert!(validate_timestamp(i64::MAX).is_err());
    }
}
