pub use crate::models::catalog::LibraryTarget;

use std::collections::BTreeMap;

use trakkin_provider_sdk::{ClientError, library as wire};

use super::ProviderProcess;
use crate::{
    adapters::sessions::{ConnectionRead, ProcessSessionRegistry, SessionAdmissionError},
    models::{
        catalog::{
            Artwork, CapabilityProfile, Channel, ContentAddress, Event, EventKind, Extent, Field,
            FieldProfile, FieldValue, Item, ItemValue as Value, ListProfile, MetadataField, Moment,
            Profile, Progress, ProgressCounter, RatingScale, State, Status, WriteEffect,
        },
        sync::Operation,
    },
};

pub struct ItemPage {
    pub items: Vec<Item>,
    pub cursor: Option<String>,
    pub complete: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ItemResult {
    Found(Box<Item>),
    Absent,
    Unavailable(wire::Failure),
}

pub struct Lookup {
    pub reference: String,
    pub outcome: Result<Vec<Item>, wire::Failure>,
}

pub struct Write {
    pub operation_id: uuid::Uuid,
    pub item: String,
    pub fields: Vec<FieldValue>,
    pub event: Option<Event>,
    pub operation: Operation,
    pub expected_revision: Option<String>,
}

pub enum WriteOutcome {
    History {
        native_id: String,
        result: Result<Box<Item>, String>,
    },
    Applied(Box<Item>),
    Unchanged(Box<Item>),
    Conflicted(Box<Item>),
    Rejected {
        message: String,
        retry_after: Option<std::time::Duration>,
        rate_limited: bool,
    },
    Uncertain(String),
}

pub struct Events {
    pub events: Vec<Event>,
    pub cursor: Option<String>,
    pub replay_cursor: Option<String>,
    pub deleted_ids: Vec<String>,
}

pub struct ChangeSignal {
    pub namespace: String,
    pub key: String,
    pub items: Vec<String>,
    pub events: Vec<Event>,
    pub rescan: bool,
}

pub struct Callback {
    pub media_type: Vec<u8>,
    pub body: Vec<u8>,
}

pub type Signals = futures_util::stream::BoxStream<'static, Result<ChangeSignal, GatewayError>>;

#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    #[error(transparent)]
    Random(#[from] getrandom::Error),
    #[error("provider call failed: {0}")]
    Call(#[from] ClientError),
    #[error("provider session unavailable: {0}")]
    Admission(String),
    #[error("invalid library response: {0}")]
    Invalid(&'static str),
}

#[tonic::async_trait]
pub trait Gateway: Send + Sync {
    async fn list_items(
        &self,
        target: &LibraryTarget,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<ItemPage, GatewayError>;

    async fn get_items(
        &self,
        target: &LibraryTarget,
        keys: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, GatewayError>;

    async fn describe(&self, target: &LibraryTarget) -> Result<Profile, GatewayError>;

    async fn lookup(
        &self,
        target: &LibraryTarget,
        references: Vec<String>,
    ) -> Result<Vec<Lookup>, GatewayError>;

    async fn list_events(
        &self,
        _: &LibraryTarget,
        _: Option<String>,
        _: u32,
        _: Option<i64>,
        _: Option<String>,
    ) -> Result<Events, GatewayError> {
        Err(ClientError::Provider(wire::Failure::unsupported()).into())
    }

    async fn get_event(&self, _: &LibraryTarget, _: &str, _: &str) -> Result<Event, GatewayError> {
        Err(ClientError::Provider(wire::Failure::unsupported()).into())
    }

    async fn follow(&self, _: &LibraryTarget) -> Result<Signals, GatewayError> {
        Err(ClientError::Provider(wire::Failure::unsupported()).into())
    }

    async fn callback(
        &self,
        _: &LibraryTarget,
        _: Callback,
    ) -> Result<(u16, Vec<ChangeSignal>), GatewayError> {
        Err(ClientError::Provider(wire::Failure::unsupported()).into())
    }

    async fn write_batch(
        &self,
        target: &LibraryTarget,
        writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, GatewayError>;
}

pub struct ProcessGateway(ProcessSessionRegistry<ProviderProcess>);

impl From<SessionAdmissionError> for GatewayError {
    fn from(error: SessionAdmissionError) -> Self {
        Self::Admission(error.to_string())
    }
}

impl GatewayError {
    pub fn retry_after(&self) -> Option<std::time::Duration> {
        match self {
            Self::Call(ClientError::Provider(failure)) => failure.retry.delay(),
            _ => None,
        }
    }
}

impl ProcessGateway {
    pub fn new(sessions: ProcessSessionRegistry<ProviderProcess>) -> Self {
        Self(sessions)
    }

    async fn admit(
        &self,
        target: &LibraryTarget,
    ) -> Result<
        (
            ConnectionRead<'_, ProviderProcess>,
            super::ProviderLibraryClient,
        ),
        GatewayError,
    > {
        let access = self.0.read_sync(target.connection).await?;
        let (client, _) = access
            .ready_library(target, ProviderProcess::library_client)
            .await?;
        Ok((access, client))
    }
}

#[tonic::async_trait]
impl Gateway for ProcessGateway {
    async fn list_items(
        &self,
        target: &LibraryTarget,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<ItemPage, GatewayError> {
        let (_access, mut client) = self.admit(target).await?;
        let page = client
            .list_items(key(target), request_id()?, cursor, limit)
            .await?;
        Ok(ItemPage {
            items: page.items.into_iter().map(item).collect::<Result<_, _>>()?,
            cursor: page.cursor,
            complete: page.complete,
        })
    }

    async fn get_items(
        &self,
        target: &LibraryTarget,
        keys: Vec<String>,
    ) -> Result<BTreeMap<String, ItemResult>, GatewayError> {
        let (_access, mut client) = self.admit(target).await?;
        let mut results = Vec::new();
        for batch in keys.chunks(4) {
            results.extend(
                client
                    .get_items(key(target), request_id()?, batch.to_vec())
                    .await?
                    .items,
            );
        }
        results
            .into_iter()
            .map(|result| {
                let value = match result.outcome {
                    Some(wire::item_result::Outcome::Found(value)) if value.key == result.key => {
                        ItemResult::Found(Box::new(item(value)?))
                    }
                    Some(wire::item_result::Outcome::Absent(())) => ItemResult::Absent,
                    Some(wire::item_result::Outcome::Unavailable(error)) => {
                        ItemResult::Unavailable(
                            wire::Failure::try_from(error)
                                .map_err(|_| GatewayError::Invalid("invalid failure"))?,
                        )
                    }
                    _ => return Err(GatewayError::Invalid("invalid item outcome")),
                };
                Ok((result.key, value))
            })
            .collect()
    }

    async fn describe(&self, target: &LibraryTarget) -> Result<Profile, GatewayError> {
        let (_access, mut client) = self.admit(target).await?;
        let profile = client.describe(key(target), request_id()?).await?;
        let mut unsupported = std::collections::BTreeSet::new();
        let mut write_effects = BTreeMap::new();
        for effect in profile.write_effects {
            let Some(write) = channel(effect.write) else {
                continue;
            };
            let Some(affects) = effect
                .affects
                .into_iter()
                .map(channel)
                .collect::<Option<_>>()
            else {
                unsupported.insert(write);
                continue;
            };
            write_effects.insert(
                write,
                WriteEffect {
                    affects,
                    description: effect.description,
                },
            );
        }
        Ok(Profile {
            capability_profiles: profile
                .capability_profiles
                .into_iter()
                .map(|capabilities| {
                    Ok(CapabilityProfile {
                        id: capabilities.id,
                        removable: capabilities.removable,
                        creatable: capabilities.creatable
                            && !unsupported.contains(&Channel::Status),
                        append_history: capabilities.append_history
                            && !unsupported.contains(&Channel::History),
                        fields: capabilities
                            .fields
                            .into_iter()
                            .map(|value| {
                                let field = field(value.field)?;
                                let supported = !crate::models::sync::routes::channel(&field)
                                    .is_some_and(|op| unsupported.contains(&op));
                                Ok(FieldProfile {
                                    field,
                                    writable: supported && value.writable,
                                    clearable: supported && value.clearable,
                                    list: value.list.map(|list| ListProfile {
                                        label: list.label,
                                        semantic: list.semantic,
                                        removable: supported && list.removable,
                                        auto_consumed: list.auto_consumed,
                                    }),
                                    note_limit: value.note_limit,
                                    scale: value.scale.map(|scale| RatingScale {
                                        minimum: scale.minimum,
                                        minimum_exclusive: scale.minimum_exclusive,
                                        maximum: scale.maximum,
                                        step: scale.step,
                                    }),
                                })
                            })
                            .collect::<Result<_, GatewayError>>()?,
                    })
                })
                .collect::<Result<_, GatewayError>>()?,
            lookup_namespaces: profile.lookup_namespaces.into_iter().collect(),
            identity_namespaces: profile.identity_namespaces.into_iter().collect(),
            maximum_writes: profile.maximum_writes,
            mutation: profile
                .mutation
                .map(|contract| crate::models::catalog::MutationContract {
                    checks_revision: contract.checks_revision,
                    atomic: contract.atomic,
                    deduplicates_operations: contract.deduplicates_operations,
                }),
            list_events: profile.list_events,
            write_events: profile.write_events && !unsupported.contains(&Channel::History),
            first_watch_only: profile.first_watch_only,
            follow: profile.follow,
            scan_interval_seconds: (profile.scan_interval_seconds > 0)
                .then_some(profile.scan_interval_seconds),
            callbacks: profile.callbacks,
            write_effects,
        })
    }

    async fn lookup(
        &self,
        target: &LibraryTarget,
        references: Vec<String>,
    ) -> Result<Vec<Lookup>, GatewayError> {
        let (_access, mut client) = self.admit(target).await?;
        let matches = client
            .lookup(key(target), request_id()?, references)
            .await?;
        matches
            .matches
            .into_iter()
            .map(|result| {
                Ok(Lookup {
                    reference: result.reference,
                    outcome: match result.failure {
                        Some(error) => Err(wire::Failure::try_from(error)
                            .map_err(|_| GatewayError::Invalid("invalid lookup failure"))?),
                        None => Ok(result
                            .items
                            .into_iter()
                            .map(item)
                            .collect::<Result<_, _>>()?),
                    },
                })
            })
            .collect()
    }

    async fn list_events(
        &self,
        target: &LibraryTarget,
        cursor: Option<String>,
        limit: u32,
        since: Option<i64>,
        replay_cursor: Option<String>,
    ) -> Result<Events, GatewayError> {
        let (_access, mut client) = self.admit(target).await?;
        let page = client
            .list_events(
                key(target),
                request_id()?,
                cursor,
                limit,
                since.map(timestamp),
                replay_cursor,
            )
            .await?;
        Ok(Events {
            replay_cursor: page.replay_cursor,
            deleted_ids: page.deleted_ids,
            events: page
                .events
                .into_iter()
                .filter(|event| wire::EventKind::try_from(event.kind).is_ok())
                .map(event)
                .collect::<Result<_, _>>()?,
            cursor: page.cursor,
        })
    }

    async fn get_event(
        &self,
        target: &LibraryTarget,
        item: &str,
        native_id: &str,
    ) -> Result<Event, GatewayError> {
        let (_access, mut client) = self.admit(target).await?;
        event(
            client
                .get_event(key(target), request_id()?, item.into(), native_id.into())
                .await?,
        )
    }

    async fn follow(&self, target: &LibraryTarget) -> Result<Signals, GatewayError> {
        use futures_util::StreamExt;
        let access = self.0.read_sync(target.connection).await?;
        let (mut client, retired) = access
            .ready_library(target, ProviderProcess::library_client)
            .await?;
        let stream = client.follow(key(target), request_id()?, None).await?;
        Ok(stream
            .map(|response| {
                let response = response.map_err(ClientError::Transport)?;
                signal(
                    response
                        .signal
                        .ok_or(GatewayError::Invalid("missing change signal"))?,
                )
            })
            .take_until(retired.cancelled_owned())
            .boxed())
    }

    async fn callback(
        &self,
        target: &LibraryTarget,
        callback: Callback,
    ) -> Result<(u16, Vec<ChangeSignal>), GatewayError> {
        let (_access, mut client) = self.admit(target).await?;
        let response = client
            .callback(
                request_id()?,
                wire::CallbackRequest {
                    method: "POST".into(),
                    path: "/callback".into(),
                    headers: vec![wire::CallbackHeader {
                        name: "content-type".into(),
                        value: callback.media_type,
                    }],
                    body: callback.body,
                    ..Default::default()
                },
            )
            .await?;
        let status = u16::try_from(response.status)
            .ok()
            .filter(|status| (200..=599).contains(status))
            .ok_or(GatewayError::Invalid("invalid callback status"))?;
        Ok((
            status,
            response
                .signals
                .into_iter()
                .map(signal)
                .collect::<Result<_, _>>()?,
        ))
    }

    async fn write_batch(
        &self,
        target: &LibraryTarget,
        writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, GatewayError> {
        let writes = writes
            .into_iter()
            .map(|write| {
                Ok(wire::Write {
                    operation_id: write.operation_id.as_bytes().to_vec(),
                    item: write.item,
                    fields: write
                        .fields
                        .into_iter()
                        .map(encode_field_value)
                        .collect::<Result<_, _>>()?,
                    event: write.event.map(encode_event).transpose()?,
                    operation: match write.operation {
                        Operation::Create => wire::Operation::Create,
                        Operation::Update => wire::Operation::Update,
                        Operation::Remove => wire::Operation::Remove,
                        Operation::AppendEvent => wire::Operation::AppendEvent,
                    } as i32,
                    expected_revision: write.expected_revision,
                })
            })
            .collect::<Result<Vec<_>, GatewayError>>()?;
        let (_access, mut client) = self.admit(target).await?;
        let batch = client.write(key(target), request_id()?, writes).await?;
        batch
            .results
            .into_iter()
            .map(|result| {
                use wire::write_result::Outcome;
                let outcome = match result.outcome {
                    Some(Outcome::Applied(value))
                        if value.key == result.item && result.native_event_id.is_some() =>
                    {
                        WriteOutcome::History {
                            native_id: result.native_event_id.unwrap(),
                            result: Ok(Box::new(item(value)?)),
                        }
                    }
                    Some(Outcome::Uncertain(error)) if result.native_event_id.is_some() => {
                        WriteOutcome::History {
                            native_id: result.native_event_id.unwrap(),
                            result: Err(error.message),
                        }
                    }
                    Some(Outcome::Applied(value)) if value.key == result.item => {
                        WriteOutcome::Applied(Box::new(item(value)?))
                    }
                    Some(Outcome::Unchanged(value)) if value.key == result.item => { WriteOutcome::Unchanged(Box::new(item(value)?)) }
                    Some(Outcome::Conflicted(value)) if value.key == result.item => {
                        WriteOutcome::Conflicted(Box::new(item(value)?))
                    }
                    Some(Outcome::Rejected(error)) => {
                        use trakkin_provider_sdk::wire::trakkin::common::v1::failure::Retry;
                        let retry_after = match error.retry {
                            Some(Retry::Retryable(())) => Some(std::time::Duration::ZERO),
                            Some(Retry::RetryAfter(delay)) => {
                                std::time::Duration::try_from(delay).ok()
                            }
                            _ => None,
                        };
                        WriteOutcome::Rejected {
                            rate_limited:error.kind==trakkin_provider_sdk::wire::trakkin::common::v1::FailureKind::RateLimited as i32,
                            message: error.message,
                            retry_after,
                        }
                    }
                    Some(Outcome::Uncertain(error)) => WriteOutcome::Uncertain(error.message),
                    _ => return Err(GatewayError::Invalid("invalid write result")),
                };
                Ok((result.item, outcome))
            })
            .collect()
    }
}

fn channel(channel: i32) -> Option<Channel> {
    Some(match wire::Channel::try_from(channel) {
        Ok(wire::Channel::Progress) => Channel::Progress,
        Ok(wire::Channel::Rating) => Channel::Rating,
        Ok(wire::Channel::Status) => Channel::Status,
        Ok(wire::Channel::Dates) => Channel::Dates,
        Ok(wire::Channel::Completions) => Channel::Completions,
        Ok(wire::Channel::History) => Channel::History,
        Ok(wire::Channel::Membership) => Channel::Membership,
        Ok(wire::Channel::Notes) => Channel::Notes,
        _ => return None,
    })
}

fn key(target: &LibraryTarget) -> wire::Key {
    wire::Key::new(&target.namespace, &target.key)
}

fn request_id() -> Result<String, GatewayError> {
    Ok(crate::random_uuid()?.to_string())
}

fn item(value: wire::Item) -> Result<Item, GatewayError> {
    Ok(Item {
        key: value.key,
        parent: value.parent,
        capability_profile: value.capability_profile,
        title: value.title,
        order: value.order,
        addresses: addresses(value.addresses)?,
        alternates: addresses(value.alternates)?,
        extents: value
            .extents
            .into_iter()
            .map(|extent| Extent {
                axis: extent.axis,
                count: extent.count,
                complete: extent.complete,
            })
            .collect(),
        artwork: value
            .artwork
            .map_or_else(Artwork::default, |artwork| Artwork {
                portrait: artwork.portrait,
                landscape: artwork.landscape,
                square: artwork.square,
            }),
        metadata: value
            .metadata
            .into_iter()
            .map(|(name, field)| {
                (
                    name,
                    MetadataField {
                        label: field.label,
                        values: field
                            .values
                            .into_iter()
                            .filter_map(|scalar| scalar.value)
                            .collect(),
                    },
                )
            })
            .collect(),
        state: value.state.map(state).transpose()?,
        rating_scale: None,
        anchors: Default::default(),
        blocked: Default::default(),
        trusted: Default::default(),
        upstream: Default::default(),
    })
}

fn addresses(values: Vec<wire::ContentAddress>) -> Result<Vec<ContentAddress>, GatewayError> {
    use wire::content_address::Location;
    values
        .into_iter()
        .map(|address| {
            Ok(
                match address
                    .location
                    .ok_or(GatewayError::Invalid("missing content address"))?
                {
                    Location::Reference(reference) => ContentAddress::Reference { reference },
                    Location::Selection(selection) => ContentAddress::Selection { selection },
                    Location::Counter(counter) => ContentAddress::Counter(ProgressCounter {
                        reference: counter.reference,
                        axis: counter.axis,
                        field: counter.field,
                        ticks_per_unit: counter
                            .ticks_per_unit
                            .try_into()
                            .map_err(|_| GatewayError::Invalid("invalid counter scale"))?,
                    }),
                },
            )
        })
        .collect()
}

fn state(state: wire::State) -> Result<State, GatewayError> {
    Ok(State {
        tracked: state.tracked,
        revision: state.revision,
        fields: state
            .fields
            .into_iter()
            .filter(|value| !matches!(value.value.as_ref().and_then(|v| v.kind.as_ref()), Some(wire::value::Kind::Status(status)) if wire::Status::try_from(*status).is_err()))
            .map(|value| {
                if value.confirmed_empty != value.value.is_none() {
                    return Err(GatewayError::Invalid("ambiguous field observation"));
                }
                Ok(FieldValue {
                    field: field(value.field)?,
                    value: value.value.map(decode_value).transpose()?,
                    changed_at: value.changed_at.map(milliseconds).transpose()?,
                })
            })
            .collect::<Result<_, GatewayError>>()?,
    })
}

fn field(field: Option<wire::Field>) -> Result<Field, GatewayError> {
    use wire::field::Kind;
    match field.and_then(|field| field.kind) {
        Some(Kind::Membership(list)) => Ok(Field::Membership { list }),
        Some(Kind::Note(())) => Ok(Field::Note),
        Some(Kind::Completed(())) => Ok(Field::Completed),
        Some(Kind::Completions(())) => Ok(Field::Completions),
        Some(Kind::Progress(axis)) => Ok(Field::Progress { axis }),
        Some(Kind::Status(())) => Ok(Field::Status),
        Some(Kind::Rating(())) => Ok(Field::Rating),
        Some(Kind::Started(())) => Ok(Field::Started),
        Some(Kind::Finished(())) => Ok(Field::Finished),
        Some(Kind::NamedCount(reference)) => Ok(Field::NamedCount { reference }),
        Some(Kind::NamedFlag(reference)) => Ok(Field::NamedFlag { reference }),
        None => Err(GatewayError::Invalid("missing field")),
    }
}

fn decode_value(value: wire::Value) -> Result<Value, GatewayError> {
    use wire::value::Kind;
    match value.kind {
        Some(Kind::Flag(value)) => Ok(Value::Flag(value)),
        Some(Kind::Text(value)) => Ok(Value::Text(value)),
        Some(Kind::Count(value)) => Ok(Value::Count(value)),
        Some(Kind::Rating(value)) => wire::canonical_rating(&value)
            .map(Value::Rating)
            .ok_or(GatewayError::Invalid("invalid rating")),
        Some(Kind::Status(value)) => Ok(Value::Status(match wire::Status::try_from(value) {
            Ok(wire::Status::Planning) => Status::Planning,
            Ok(wire::Status::Active) => Status::Active,
            Ok(wire::Status::Paused) => Status::Paused,
            Ok(wire::Status::Dropped) => Status::Dropped,
            Ok(wire::Status::Completed) => Status::Completed,
            Ok(wire::Status::Repeating) => Status::Repeating,
            _ => return Err(GatewayError::Invalid("unknown status")),
        })),
        Some(Kind::Moment(moment)) => match moment.kind {
            Some(wire::moment::Kind::Instant(instant)) => {
                Ok(Value::Instant(milliseconds(instant)?))
            }
            Some(wire::moment::Kind::Date(date)) => Ok(Value::Date(format!(
                "{:04}-{:02}-{:02}",
                date.year, date.month, date.day
            ))),
            None => Err(GatewayError::Invalid("missing time")),
        },
        None => Err(GatewayError::Invalid("missing value")),
    }
}

fn milliseconds(timestamp: trakkin_provider_sdk::Timestamp) -> Result<i64, GatewayError> {
    if !(0..1_000_000_000).contains(&timestamp.nanos) {
        return Err(GatewayError::Invalid("invalid timestamp"));
    }
    timestamp
        .seconds
        .checked_mul(1000)
        .and_then(|ms| ms.checked_add(i64::from(timestamp.nanos / 1_000_000)))
        .ok_or(GatewayError::Invalid("timestamp out of bounds"))
}

fn encode_field_value(value: FieldValue) -> Result<wire::FieldValue, GatewayError> {
    use wire::field::Kind;
    let field = match value.field {
        Field::Membership { list } => Kind::Membership(list),
        Field::Note => Kind::Note(()),
        Field::Completed => Kind::Completed(()),
        Field::Completions => Kind::Completions(()),
        Field::Progress { axis } => Kind::Progress(axis),
        Field::Status => Kind::Status(()),
        Field::Rating => Kind::Rating(()),
        Field::Started => Kind::Started(()),
        Field::Finished => Kind::Finished(()),
        Field::Tracking | Field::NamedCount { .. } | Field::NamedFlag { .. } => {
            return Err(GatewayError::Invalid("named fields are read-only"));
        }
    };
    Ok(wire::FieldValue {
        clear: value.value.is_none(),
        field: Some(wire::Field::new(field)),
        value: value
            .value
            .map(encode_value)
            .transpose()?
            .map(|kind| wire::Value { kind: Some(kind) }),
    })
}

fn encode_value(value: Value) -> Result<wire::value::Kind, GatewayError> {
    use wire::value::Kind;
    Ok(match value {
        Value::Flag(value) => Kind::Flag(value),
        Value::Text(value) => Kind::Text(value),
        Value::Count(value) => Kind::Count(value),
        Value::Rating(value) => Kind::Rating(value),
        Value::Status(value) => Kind::Status(match value {
            Status::Planning => wire::Status::Planning,
            Status::Active => wire::Status::Active,
            Status::Paused => wire::Status::Paused,
            Status::Dropped => wire::Status::Dropped,
            Status::Completed => wire::Status::Completed,
            Status::Repeating => wire::Status::Repeating,
        } as i32),
        Value::Date(value) => {
            let date = time::Date::parse(
                &value,
                time::macros::format_description!("[year]-[month]-[day]"),
            )
            .map_err(|_| GatewayError::Invalid("invalid date"))?;
            let date = trakkin_provider_sdk::common::CalendarDate {
                year: date.year(),
                month: date.month() as i32,
                day: date.day().into(),
            };
            Kind::Moment(wire::Moment {
                kind: Some(wire::moment::Kind::Date(date)),
            })
        }
        Value::Instant(value) => Kind::Moment(wire::Moment {
            kind: Some(wire::moment::Kind::Instant(
                trakkin_provider_sdk::Timestamp {
                    seconds: value.div_euclid(1000),
                    nanos: value.rem_euclid(1000) as i32 * 1_000_000,
                },
            )),
        }),
    })
}

fn timestamp(value: i64) -> trakkin_provider_sdk::Timestamp {
    trakkin_provider_sdk::Timestamp {
        seconds: value.div_euclid(1000),
        nanos: value.rem_euclid(1000) as i32 * 1_000_000,
    }
}

fn event(event: wire::Event) -> Result<Event, GatewayError> {
    let kind = match wire::EventKind::try_from(event.kind) {
        Ok(wire::EventKind::Started) => EventKind::Started,
        Ok(wire::EventKind::Progressed) => EventKind::Progressed,
        Ok(wire::EventKind::Completed) => EventKind::Completed,
        _ => return Err(ClientError::Provider(wire::Failure::unsupported()).into()),
    };
    let time = match event.time.and_then(|moment| moment.kind) {
        Some(wire::moment::Kind::Instant(time)) => Moment::Instant(milliseconds(time)?),
        Some(wire::moment::Kind::Date(date)) => Moment::Date(format!(
            "{:04}-{:02}-{:02}",
            date.year, date.month, date.day
        )),
        None => return Err(GatewayError::Invalid("missing event time")),
    };
    Ok(Event {
        id: event.id,
        item: event.item,
        references: event.references,
        kind,
        time,
        progress: event.progress.map(|value| Progress {
            axis: value.axis,
            count: value.count,
        }),
    })
}

fn signal(signal: wire::Signal) -> Result<ChangeSignal, GatewayError> {
    signal
        .validate()
        .map_err(|_| GatewayError::Invalid("invalid catalog signal"))?;
    let library = signal
        .library
        .ok_or(GatewayError::Invalid("missing signal library"))?;
    Ok(ChangeSignal {
        namespace: library.namespace,
        key: library.value,
        items: signal.items,
        events: signal
            .events
            .into_iter()
            .filter(|event| wire::EventKind::try_from(event.kind).is_ok())
            .map(event)
            .collect::<Result<_, _>>()?,
        rescan: signal.rescan,
    })
}

fn encode_event(event: Event) -> Result<wire::Event, GatewayError> {
    let kind = match event.kind {
        EventKind::Started => wire::EventKind::Started,
        EventKind::Progressed => wire::EventKind::Progressed,
        EventKind::Completed => wire::EventKind::Completed,
    };
    let time = match event.time {
        Moment::Instant(time) => Value::Instant(time),
        Moment::Date(date) => Value::Date(date),
    };
    let wire::value::Kind::Moment(time) = encode_value(time)? else {
        unreachable!()
    };
    Ok(wire::Event {
        id: event.id,
        item: event.item,
        references: event.references,
        kind: kind as i32,
        time: Some(time),
        progress: event.progress.map(|progress| wire::Progress {
            axis: progress.axis,
            count: progress.count,
        }),
    })
}
