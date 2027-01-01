pub use crate::wire::trakkin::common::v1::CalendarDate;

use super::ValidationError;

impl CalendarDate {
    pub fn new(year: i32, month: i32, day: i32) -> Result<Self, ValidationError> {
        let date = Self { year, month, day };
        date.validate()?;
        Ok(date)
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        self.calendar().map(|_| ())
    }

    fn calendar(&self) -> Result<time::Date, ValidationError> {
        let invalid = || ValidationError::Invalid("calendar date");
        if !(1..=9999).contains(&self.year) {
            return Err(invalid());
        }
        let month = u8::try_from(self.month)
            .ok()
            .and_then(|month| time::Month::try_from(month).ok())
            .ok_or_else(invalid)?;
        let day = u8::try_from(self.day).map_err(|_| invalid())?;
        time::Date::from_calendar_date(self.year, month, day).map_err(|_| invalid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_require_complete_gregorian_values() {
        for (year, month, day) in [(2000, 2, 29), (2024, 2, 29), (1, 1, 1), (9999, 12, 31)] {
            assert!(CalendarDate::new(year, month, day).is_ok());
        }
        for (year, month, day) in [
            (0, 0, 0),
            (0, 1, 1),
            (2026, 0, 0),
            (2026, 11, 0),
            (1900, 2, 29),
            (2025, 2, 29),
            (2026, 4, 31),
            (-1, 1, 1),
            (10_000, 1, 1),
            (2026, -1, 1),
            (2026, 1, -1),
            (2026, 13, 1),
            (2026, 1, 32),
        ] {
            assert!(
                CalendarDate::new(year, month, day).is_err(),
                "{year}-{month}-{day}"
            );
        }
    }
}
