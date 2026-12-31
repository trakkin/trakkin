use croner::parser::{CronParser, Seconds, Year};
use time::{OffsetDateTime, UtcOffset};

#[derive(Debug, thiserror::Error)]
pub enum CronError {
    #[error("The cron expression must contain five valid fields: minute hour day month weekday.")]
    Expression,
    #[error("The next time is outside the supported calendar.")]
    Calendar,
}

/// The next time in UTC after `now` that matches a cron expression with five fields.
pub fn next(expression: &str, now: OffsetDateTime) -> Result<OffsetDateTime, CronError> {
    if expression.len() > 256 || expression.split_whitespace().count() != 5 {
        return Err(CronError::Expression);
    }
    let cron = CronParser::builder()
        .seconds(Seconds::Disallowed)
        .year(Year::Disallowed)
        .dom_and_dow(false)
        .build()
        .parse(expression)
        .map_err(|_| CronError::Expression)?;
    let timestamp = chrono::DateTime::from_timestamp(now.unix_timestamp(), now.nanosecond())
        .ok_or(CronError::Calendar)?;
    let next = cron
        .find_next_occurrence(&timestamp, false)
        .map_err(|_| CronError::Calendar)?;
    OffsetDateTime::from_unix_timestamp(next.timestamp()).map_err(|_| CronError::Calendar)
}

/// Once a day at the time of `now`, so that installations don't all scan at the same moment.
pub fn daily(now: OffsetDateTime) -> String {
    let now = now.to_offset(UtcOffset::UTC);
    format!("{} {} * * *", now.minute(), now.hour())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(value: &str) -> OffsetDateTime {
        OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339).unwrap()
    }

    #[test]
    fn matches_the_expectations_shared_with_the_frontend() {
        let vectors: Vec<(String, String, Option<String>)> =
            serde_json::from_str(include_str!("../../tests/fixtures/cron.json")).unwrap();
        for (expression, start, expected) in vectors {
            let next = next(&expression, date(&start));
            match expected {
                Some(end) => assert_eq!(next.unwrap(), date(&end), "{expression}"),
                None => assert!(next.is_err(), "{expression}"),
            }
        }
    }

    #[test]
    fn finds_weekdays_and_skips_missed_slots() {
        let friday = date("2026-11-06T03:00:00Z");
        for (expression, now, expected) in [
            ("0 3 * * 1-5", friday, date("2026-11-09T03:00:00Z")),
            (
                "0 3 * * 1-5",
                date("2026-11-06T02:59:59.999999999Z"),
                friday,
            ),
            ("0 0 29 2 *", friday, date("2028-02-29T00:00:00Z")),
            (
                "20 7 * * 0,3,5",
                date("2026-11-06T07:20:00Z"),
                date("2026-11-08T07:20:00Z"),
            ),
        ] {
            assert_eq!(next(expression, now).unwrap(), expected, "{expression}");
        }
    }

    #[test]
    fn a_day_of_month_and_a_weekday_match_either() {
        for (now, expected) in [
            ("2026-11-08T04:00:00Z", "2026-11-09T03:00:00Z"),
            ("2026-11-14T04:00:00Z", "2026-11-15T03:00:00Z"),
        ] {
            assert_eq!(next("0 3 15 * 1", date(now)).unwrap(), date(expected));
        }
    }

    #[test]
    fn rejects_invalid_fields_and_impossible_dates() {
        let now = date("2026-11-05T00:00:00Z");
        for expression in [
            "",
            "@daily",
            "0 0 3 * * *",
            "0 3 * * * 2027",
            "60 * * * *",
            "0 25 * * *",
            "0 0 30 2 *",
        ] {
            assert!(next(expression, now).is_err(), "accepted {expression}");
        }
    }

    #[test]
    fn a_daily_timer_starts_a_day_later() {
        let now = date("2026-11-06T08:29:59+05:30");
        assert_eq!(daily(now), "59 2 * * *");
        assert_eq!(
            next(&daily(now), now).unwrap(),
            date("2026-11-07T02:59:00Z")
        );
    }

    #[test]
    fn times_are_always_utc() {
        let before = date("2026-11-06T08:29:59+05:30");
        assert_eq!(
            next("0 3 * * 1-5", before).unwrap(),
            date("2026-11-06T03:00:00Z")
        );
    }
}
