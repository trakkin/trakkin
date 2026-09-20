use super::{Failure, now_milliseconds};

crate::codec::model! {
    crate::wire::trakkin::common::v1::Context;

    #[derive(Default)]
    pub struct Context {
        pub request_id: String => same,
        pub deadline_milliseconds: i64 => timestamp as deadline,
    }
}

impl Context {
    pub fn with_timeout(
        request_id: impl Into<String>,
        timeout: std::time::Duration,
    ) -> Result<Self, Failure> {
        if timeout.is_zero() || !timeout.subsec_nanos().is_multiple_of(1_000_000) {
            return Err(Failure::invalid(
                "timeout must be a positive whole number of milliseconds",
            ));
        }
        let milliseconds = i64::try_from(timeout.as_millis())
            .map_err(|_| Failure::invalid("timeout is out of range"))?;
        let deadline_milliseconds = now_milliseconds()
            .checked_add(milliseconds)
            .ok_or_else(|| Failure::invalid("deadline is out of range"))?;
        let context = Self {
            request_id: request_id.into(),
            deadline_milliseconds,
        };
        context.validate()?;
        Ok(context)
    }

    pub fn validate(&self) -> Result<(), Failure> {
        self.remaining().map(|_| ())
    }

    pub fn remaining(&self) -> Result<std::time::Duration, Failure> {
        super::time::validate_timestamp(self.deadline_milliseconds)?;
        let milliseconds = self
            .deadline_milliseconds
            .saturating_sub(now_milliseconds());
        if self.request_id.is_empty() || self.request_id.len() > 128 || milliseconds <= 0 {
            return Err(Failure::invalid(
                "missing request identity or expired deadline",
            ));
        }
        Ok(std::time::Duration::from_millis(milliseconds as u64))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn timeout_contexts_validate_units_limits_and_expiry() {
        let timeout = Duration::from_secs(60);
        let context = Context::with_timeout("request", timeout).unwrap();
        let remaining = context.remaining().unwrap();
        assert!(remaining > Duration::ZERO && remaining <= timeout);
        for timeout in [
            Duration::ZERO,
            Duration::from_nanos(1),
            Duration::from_nanos(1_000_001),
            Duration::MAX,
        ] {
            assert!(Context::with_timeout("request", timeout).is_err());
        }
        for id in [String::new(), "é".repeat(65)] {
            assert!(Context::with_timeout(id, Duration::from_secs(60)).is_err());
        }
        let expired = Context {
            request_id: "request".into(),
            deadline_milliseconds: 0,
        };
        assert!(expired.remaining().is_err());
        let out_of_range = Context {
            deadline_milliseconds: i64::MAX,
            ..context
        };
        assert!(out_of_range.remaining().is_err());
    }
}
