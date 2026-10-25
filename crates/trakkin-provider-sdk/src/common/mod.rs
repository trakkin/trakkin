mod context;
mod date;
mod error;
mod identity;
mod scalar;
pub(crate) mod time;

pub use context::Context;
pub use date::CalendarDate;
pub use error::*;
pub use identity::*;
pub use scalar::ScalarValue;
pub(crate) use scalar::hex_bytes;

pub fn now_milliseconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as i64
}
