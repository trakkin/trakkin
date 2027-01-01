use std::num::NonZeroU32;

use trakkin_fixtures::{Change, ChangeKind, Entry, Service};
use trakkin_provider_sdk::{
    Timestamp,
    common::ScalarValue,
    library::{
        Artwork, CapabilityProfile, ContentAddress, Event, EventKind, EventPage, Extent, Failure,
        Field, FieldProfile, Item, ListProfile, MetadataField, Moment, MutationContract,
        Observation, Operation, Profile, RatingScale, Result, State, Status, Write, field, moment,
        value,
    },
};

pub fn profile(service: Service) -> Profile {
    let writable = service != Service::MediaServer;
    let kinds = if writable {
        vec![
            field::Kind::Progress(service.axis().into()),
            field::Kind::Rating(()),
            field::Kind::Status(()),
            field::Kind::Completions(()),
            field::Kind::Note(()),
        ]
    } else {
        vec![field::Kind::Completed(())]
    };
    let mut fields = kinds
        .into_iter()
        .map(|kind| {
            let rating = matches!(kind, field::Kind::Rating(()));
            let clearable = rating || matches!(kind, field::Kind::Note(()));
            FieldProfile {
                field: Some(Field::new(kind)),
                writable,
                clearable,
                list: None,
                note_limit: None,
                scale: rating.then(|| RatingScale {
                    minimum: "0".into(),
                    minimum_exclusive: false,
                    maximum: service.rating_max().to_string(),
                    step: "1".into(),
                }),
            }
        })
        .collect::<Vec<_>>();
    let (key, label) = list(service);
    fields.push(FieldProfile::membership(
        key,
        ListProfile {
            label: label.into(),
            semantic: match service {
                Service::TvTracker | Service::BookTracker | Service::GameTracker => {
                    Some("planned".into())
                }
                _ => None,
            },
            removable: writable,
            auto_consumed: false,
        },
        writable,
    ));
    Profile {
        identity_namespaces: service.namespaces().iter().map(|s| (*s).into()).collect(),
        lookup_namespaces: service.namespaces().iter().map(|s| (*s).into()).collect(),
        capability_profiles: vec![CapabilityProfile {
            id: "main".into(),
            fields,
            creatable: writable,
            append_history: false,
            removable: writable,
        }],
        maximum_writes: if writable { 32 } else { 0 },
        mutation: writable.then_some(MutationContract {
            checks_revision: true,
            atomic: true,
            deduplicates_operations: false,
        }),
        list_events: true,
        follow: (service == Service::MediaServer).then(|| {
            format!(
                "checks for changes every {} seconds",
                super::FOLLOW_INTERVAL.as_secs()
            )
        }),
        callbacks: true,
        ..Default::default()
    }
}

pub fn item(service: Service, entry: Entry) -> Item {
    let id = entry.id;
    let reference = entry.reference;
    let mut fields = vec![Observation::membership(
        list(service).0,
        entry.tracked && entry.listed,
    )];
    let mut addresses = vec![ContentAddress::reference(&reference)];
    let mut alternates = Vec::new();
    let mut extents = Vec::new();
    let episode = entry
        .details
        .as_ref()
        .is_some_and(|details| details.kind == "episode");
    if episode {
        addresses.push(ContentAddress::selection(format!(
            "{} :: episode(season=1, episode={})",
            service.native_reference(1),
            id - 1
        )));
    }
    if service == Service::MediaServer {
        if id != 1 {
            fields.push(Observation::new(
                field::Kind::Completed(()),
                value::Kind::Flag(entry.progress == entry.total),
            ));
        }
    } else {
        let axis = service.axis();
        addresses.push(ContentAddress::scaled_counter(
            &reference,
            axis,
            axis,
            NonZeroU32::new(entry.scale).expect("positive scale"),
        ));
        if service == Service::TvTracker {
            alternates.push(ContentAddress::reference(
                Service::AnimeTracker.native_reference(id),
            ));
        }
        extents.push(Extent {
            axis: axis.into(),
            count: entry.total,
            complete: true,
        });
        if entry.tracked {
            let status = match entry.status.as_str() {
                "repeating" => Status::Repeating,
                "completed" => Status::Completed,
                "paused" => Status::Paused,
                "dropped" => Status::Dropped,
                "planning" => Status::Planning,
                _ => Status::Active,
            };
            fields.extend([
                Observation::new(
                    field::Kind::Progress(axis.into()),
                    value::Kind::Count(entry.progress),
                ),
                Observation::new(field::Kind::Status(()), value::Kind::Status(status.into())),
                Observation::new(
                    field::Kind::Completions(()),
                    value::Kind::Count(entry.passes),
                ),
                if entry.note.is_empty() {
                    Observation::empty(field::Kind::Note(()))
                } else {
                    Observation::new(field::Kind::Note(()), value::Kind::Text(entry.note))
                },
                entry.rating.map_or_else(
                    || Observation::empty(field::Kind::Rating(())),
                    |value| {
                        Observation::new(
                            field::Kind::Rating(()),
                            value::Kind::Rating(value.to_string()),
                        )
                    },
                ),
            ]);
        }
    }
    let mut item = Item {
        key: id.to_string(),
        parent: episode.then(|| "1".into()),
        capability_profile: "main".into(),
        title: entry.title,
        order: vec![i64::from(id)],
        addresses,
        alternates,
        extents,
        state: Some(State {
            tracked: entry.tracked,
            fields,
            revision: Some(entry.revision.to_string()),
        }),
        artwork: Some(if episode {
            Artwork {
                landscape: Some(format!("still/{id}")),
                ..Default::default()
            }
        } else {
            Artwork {
                portrait: Some(if entry.details.is_some() {
                    format!("poster/{id}")
                } else {
                    format!("portrait/{}", entry.color)
                }),
                ..Default::default()
            }
        }),
        ..Default::default()
    };
    let mut add = |name: &str, label: &str, value: ScalarValue| {
        item.metadata.insert(
            name.into(),
            MetadataField {
                label: label.into(),
                values: vec![value.into()],
            },
        );
    };
    add("year", "Year", ScalarValue::Integer(entry.year.into()));
    if let Some(details) = entry.details {
        add("type", "Type", ScalarValue::Text(details.kind));
        if let Some(title) = details.native {
            add("native_title", "Original title", ScalarValue::Text(title));
        }
        if let Some(minutes) = details.minutes {
            add(
                "runtime",
                "Runtime (minutes)",
                ScalarValue::Integer(minutes.into()),
            );
        }
        if let Some(volumes) = details.volumes {
            add("volumes", "Volumes", ScalarValue::Integer(volumes.into()));
        }
    } else {
        add("type", "Type", ScalarValue::Text(service.kind().into()));
    }
    item
}

pub fn history(
    service: Service,
    cursor: Option<&str>,
    limit: u32,
    since: Option<Timestamp>,
) -> Result<EventPage> {
    let first = cursor
        .unwrap_or("1")
        .parse::<u32>()
        .ok()
        .filter(|id| (1..=6).contains(id) && limit > 0)
        .ok_or_else(|| Failure::invalid("The history page is invalid."))?;
    let since = since.map(|time| time.seconds + i64::from(time.nanos > 0));
    let (events, next) = trakkin_fixtures::history(first, limit as usize, since);
    Ok(EventPage {
        events: events
            .into_iter()
            .map(|(id, seconds)| Event {
                id: Some(format!("history-{id}")),
                item: Some(id.to_string()),
                references: if service == Service::AnimeTracker && id == 5 {
                    Vec::new()
                } else {
                    vec![service.native_reference(id)]
                },
                kind: EventKind::Completed.into(),
                time: Some(Moment {
                    kind: Some(moment::Kind::Instant(Timestamp { seconds, nanos: 0 })),
                }),
                progress: None,
            })
            .collect(),
        cursor: next.map(|id| id.to_string()),
        ..Default::default()
    })
}

pub fn change(service: Service, write: &Write) -> Result<Change> {
    if service == Service::MediaServer || write.event.is_some() {
        return Err(Failure::unsupported());
    }
    let invalid = || Failure::invalid("The demo change is invalid.");
    let mut change = Change {
        id: write.item.parse().map_err(|_| invalid())?,
        expected: write
            .expected_revision
            .as_ref()
            .and_then(|s| s.parse().ok())
            .ok_or_else(invalid)?,
        kind: match write.operation() {
            Operation::Update => ChangeKind::Update,
            Operation::Create => ChangeKind::Create,
            Operation::Remove if write.fields.is_empty() => ChangeKind::Remove,
            Operation::Remove => return Err(invalid()),
            Operation::AppendEvent | Operation::Unspecified => return Err(Failure::unsupported()),
        },
        ..Default::default()
    };
    for field in &write.fields {
        let kind = field.field.as_ref().and_then(|v| v.kind.as_ref());
        let value = field.value.as_ref().and_then(|v| v.kind.as_ref());
        match (kind, value) {
            (Some(field::Kind::Progress(axis)), Some(value::Kind::Count(n)))
                if axis == service.axis() =>
            {
                change.progress = Some(*n)
            }
            (Some(field::Kind::Completions(_)), Some(value::Kind::Count(n))) => {
                change.passes = Some(*n)
            }
            (Some(field::Kind::Status(_)), Some(value::Kind::Status(n))) => {
                change.status = Some(
                    Status::try_from(*n)
                        .map_err(|_| invalid())?
                        .as_str_name()
                        .trim_start_matches("STATUS_")
                        .to_ascii_lowercase(),
                )
            }
            (Some(field::Kind::Rating(_)), Some(value::Kind::Rating(n))) => {
                change.rating = Some(n.parse().map_err(|_| invalid())?)
            }
            (Some(field::Kind::Rating(_)), None) => change.clear_rating = true,
            (Some(field::Kind::Membership(key)), Some(value::Kind::Flag(member)))
                if key == list(service).0 =>
            {
                change.listed = Some(*member)
            }
            (Some(field::Kind::Note(())), Some(value::Kind::Text(text))) => {
                change.note = Some(text.clone())
            }
            (Some(field::Kind::Note(())), None) => change.note = Some(String::new()),
            _ => return Err(invalid()),
        }
    }
    Ok(change)
}

fn list(service: Service) -> (&'static str, &'static str) {
    match service {
        Service::TvTracker => ("watchlist", "Watchlist"),
        Service::AnimeTracker => ("weekend", "Weekend"),
        Service::BookTracker => ("reading", "Reading list"),
        Service::GameTracker => ("backlog", "Backlog"),
        Service::MediaServer => ("library", "Library"),
    }
}
