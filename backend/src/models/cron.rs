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
    fn times_match_the_examples_shared_with_the_frontend() {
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
    fn a_daily_timer_starts_a_day_later() {
        let now = date("2026-11-06T08:29:59+05:30");
        assert_eq!(daily(now), "59 2 * * *");
        assert_eq!(
            next(&daily(now), now).unwrap(),
            date("2026-11-07T02:59:00Z")
        );
    }
}
