use time::OffsetDateTime;

#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Schedule {
    #[default]
    Manual,
    Cron {
        expression: String,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum ScheduleError {
    #[error("run cron expression must contain five valid fields: minute hour day month weekday")]
    Cron,
    #[error("next run time is outside the supported calendar")]
    Calendar,
}

impl Schedule {
    pub fn next(&self, now: OffsetDateTime) -> Result<Option<OffsetDateTime>, ScheduleError> {
        use croner::parser::{CronParser, Seconds, Year};

        match self {
            Self::Manual => Ok(None),
            Self::Cron { expression } => {
                if expression.len() > 256 || expression.split_whitespace().count() != 5 {
                    return Err(ScheduleError::Cron);
                }
                let cron = CronParser::builder()
                    .seconds(Seconds::Disallowed)
                    .year(Year::Disallowed)
                    .dom_and_dow(false)
                    .build()
                    .parse(expression)
                    .map_err(|_| ScheduleError::Cron)?;
                let timestamp =
                    chrono::DateTime::from_timestamp(now.unix_timestamp(), now.nanosecond())
                        .ok_or(ScheduleError::Calendar)?;
                let next = cron
                    .find_next_occurrence(&timestamp, false)
                    .map_err(|_| ScheduleError::Calendar)?;
                OffsetDateTime::from_unix_timestamp(next.timestamp())
                    .map(Some)
                    .map_err(|_| ScheduleError::Calendar)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(value: &str) -> OffsetDateTime {
        OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339).unwrap()
    }

    #[test]
    fn shared_schedule_expectations() {
        let vectors: Vec<(String, String, Option<String>)> =
            serde_json::from_str(include_str!("../../tests/fixtures/schedule.json")).unwrap();
        for (expression, start, expected) in vectors {
            let schedule = Schedule::Cron { expression };
            let next = schedule.next(date(&start));
            match expected {
                Some(end) => assert_eq!(next.unwrap(), Some(date(&end)), "{schedule:?}"),
                None => assert!(next.is_err(), "{schedule:?}"),
            }
        }
    }

    #[test]
    fn a_policy_with_no_timer_has_no_due_date() {
        let now = date("2026-11-05T13:04:05Z");
        assert_eq!(Schedule::Manual.next(now).unwrap(), None);
        assert!(serde_json::from_str::<Schedule>(r#"{"kind":"interval","seconds":3600}"#).is_err());
    }

    #[test]
    fn cron_schedules_use_weekdays_and_skip_missed_slots() {
        let schedule = Schedule::Cron {
            expression: "0 3 * * 1-5".into(),
        };
        let friday = date("2026-11-06T03:00:00Z");
        assert_eq!(
            schedule.next(friday).unwrap(),
            Some(date("2026-11-09T03:00:00Z"))
        );
        let before = date("2026-11-06T02:59:59.999999999Z");
        assert_eq!(schedule.next(before).unwrap(), Some(friday));
        let sparse = Schedule::Cron {
            expression: "0 0 29 2 *".into(),
        };
        assert_eq!(
            sparse.next(friday).unwrap(),
            Some(date("2028-02-29T00:00:00Z"))
        );
    }

    #[test]
    fn cron_schedules_accept_multiple_weekdays_including_sunday() {
        let schedule = Schedule::Cron {
            expression: "20 7 * * 0,3,5".into(),
        };
        let friday = date("2026-11-06T07:20:00Z");
        assert_eq!(
            schedule.next(friday).unwrap(),
            Some(date("2026-11-08T07:20:00Z"))
        );
    }

    #[test]
    fn cron_schedules_use_standard_day_of_month_or_weekday_matching() {
        let schedule = Schedule::Cron {
            expression: "0 3 15 * 1".into(),
        };
        let now = date("2026-11-08T04:00:00Z");
        assert_eq!(
            schedule.next(now).unwrap(),
            Some(date("2026-11-09T03:00:00Z"))
        );
        let now = date("2026-11-14T04:00:00Z");
        assert_eq!(
            schedule.next(now).unwrap(),
            Some(date("2026-11-15T03:00:00Z"))
        );
    }

    #[test]
    fn cron_schedules_reject_invalid_fields_and_impossible_dates() {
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
            let schedule = Schedule::Cron {
                expression: expression.into(),
            };
            assert!(schedule.next(now).is_err(), "accepted {expression}");
        }
    }

    #[test]
    fn cron_schedules_use_the_utc_without_a_per_schedule_setting() {
        let schedule = Schedule::Cron {
            expression: "0 3 * * 1-5".into(),
        };
        let before = date("2026-11-06T08:29:59+05:30");
        assert_eq!(
            schedule.next(before).unwrap(),
            Some(date("2026-11-06T03:00:00Z"))
        );
    }
}
