pub use crate::models::catalog::SourceTarget;

use std::collections::BTreeMap;

use trakkin_provider_sdk::library as wire;

use super::AdapterProcess;
use crate::{
    adapters::sessions::{ConnectionRead, ProcessSessionRegistry, SessionAdmissionError},
    models::catalog::{ItemValue as Value, *},
};

pub struct ItemPage {
    pub items: Vec<Item>,
    pub cursor: Option<String>,
}

pub struct Lookup {
    pub reference: String,
    pub outcome: Result<Vec<Item>, wire::Failure>,
}

pub struct Write {
    pub item: String,
    pub fields: Vec<FieldValue>,
    pub expected_revision: Option<String>,
}

pub enum WriteOutcome {
    Applied(Box<Item>),
    Unchanged(Box<Item>),
    Conflicted(Box<Item>),
    Rejected(String),
    Uncertain(String),
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("provider call failed: {0}")]
    Call(#[from] wire::ClientError),
    #[error("provider session unavailable: {0}")]
    Admission(String),
    #[error("invalid library response: {0}")]
    Invalid(&'static str),
}

#[tonic::async_trait]
pub trait Gateway: Send + Sync {
    async fn list_items(
        &self,
        target: &SourceTarget,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<ItemPage, Error>;
    async fn lookup(
        &self,
        target: &SourceTarget,
        references: Vec<String>,
    ) -> Result<Vec<Lookup>, Error>;
    async fn write_batch(
        &self,
        target: &SourceTarget,
        writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error>;
}

pub struct ProcessGateway(ProcessSessionRegistry<AdapterProcess>);

impl From<SessionAdmissionError> for Error {
    fn from(error: SessionAdmissionError) -> Self {
        Self::Admission(error.to_string())
    }
}

impl ProcessGateway {
    pub fn new(sessions: ProcessSessionRegistry<AdapterProcess>) -> Self {
        Self(sessions)
    }

    async fn admit(
        &self,
        target: &SourceTarget,
    ) -> Result<
        (
            ConnectionRead<'_, AdapterProcess>,
            super::ProviderLibraryClient,
        ),
        Error,
    > {
        let access = self.0.read(target.connection).await?;
        let (client, _) = access
            .ready_library(target, AdapterProcess::library_client)
            .await?;
        Ok((access, client))
    }
}

#[tonic::async_trait]
impl Gateway for ProcessGateway {
    async fn list_items(
        &self,
        target: &SourceTarget,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<ItemPage, Error> {
        let (_access, mut client) = self.admit(target).await?;
        let page = client.list_items(key(target), cursor, limit).await?;
        Ok(ItemPage {
            items: page.items.into_iter().map(item).collect::<Result<_, _>>()?,
            cursor: page.cursor,
        })
    }

    async fn lookup(
        &self,
        target: &SourceTarget,
        references: Vec<String>,
    ) -> Result<Vec<Lookup>, Error> {
        let (_access, mut client) = self.admit(target).await?;
        let matches = client.lookup(key(target), references).await?;
        matches
            .matches
            .into_iter()
            .map(|result| {
                Ok(Lookup {
                    reference: result.reference,
                    outcome: match result.failure {
                        Some(error) => Err(wire::Failure::try_from(error)
                            .map_err(|_| Error::Invalid("invalid lookup failure"))?),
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

    async fn write_batch(
        &self,
        target: &SourceTarget,
        writes: Vec<Write>,
    ) -> Result<BTreeMap<String, WriteOutcome>, Error> {
        let writes = writes
            .into_iter()
            .map(|write| wire::Write {
                item: write.item,
                fields: write.fields.into_iter().map(encode_field_value).collect(),
                expected_revision: write.expected_revision,
            })
            .collect();
        let (_access, mut client) = self.admit(target).await?;
        let batch = client.write(key(target), writes).await?;
        batch
            .results
            .into_iter()
            .map(|result| {
                use wire::write_result::Outcome;
                let outcome = match result.outcome {
                    Some(Outcome::Applied(value)) if value.key == result.item => {
                        WriteOutcome::Applied(Box::new(item(value)?))
                    }
                    Some(Outcome::Unchanged(value)) if value.key == result.item => {
                        WriteOutcome::Unchanged(Box::new(item(value)?))
                    }
                    Some(Outcome::Conflicted(value)) if value.key == result.item => {
                        WriteOutcome::Conflicted(Box::new(item(value)?))
                    }
                    Some(Outcome::Rejected(error)) => WriteOutcome::Rejected(error.message),
                    Some(Outcome::Uncertain(error)) => WriteOutcome::Uncertain(error.message),
                    _ => return Err(Error::Invalid("invalid write result")),
                };
                Ok((result.item, outcome))
            })
            .collect()
    }
}

fn key(target: &SourceTarget) -> wire::Key {
    wire::Key::new(&target.namespace, &target.key)
}

fn item(value: wire::Item) -> Result<Item, Error> {
    Ok(Item {
        key: value.key,
        parent: value.parent,
        title: value.title,
        order: value.order,
        addresses: addresses(value.addresses)?,
        extents: value
            .extents
            .into_iter()
            .map(|extent| Extent {
                axis: extent.axis,
                count: extent.count,
            })
            .collect(),
        state: value.state.map(state).transpose()?,
    })
}

fn addresses(values: Vec<wire::ContentAddress>) -> Result<Vec<ContentAddress>, Error> {
    use wire::content_address::Location;
    values
        .into_iter()
        .map(|address| {
            Ok(
                match address
                    .location
                    .ok_or(Error::Invalid("missing content address"))?
                {
                    Location::Reference(reference) => ContentAddress::Reference { reference },
                    Location::Selection(selection) => ContentAddress::Selection { selection },
                    Location::Counter(counter) => ContentAddress::Counter(ProgressCounter {
                        reference: counter.reference,
                        axis: counter.axis,
                    }),
                },
            )
        })
        .collect()
}

fn state(state: wire::State) -> Result<State, Error> {
    Ok(State {
        revision: state.revision,
        fields: state
            .fields
            .into_iter()
            .map(|value| {
                Ok(FieldValue {
                    field: field(value.field)?,
                    value: decode_value(value.value)?,
                })
            })
            .collect::<Result<_, Error>>()?,
    })
}

fn field(field: Option<wire::Field>) -> Result<Field, Error> {
    use wire::field::Kind;
    match field.and_then(|field| field.kind) {
        Some(Kind::Completed(())) => Ok(Field::Completed),
        Some(Kind::Progress(axis)) => Ok(Field::Progress { axis }),
        None => Err(Error::Invalid("missing field")),
    }
}

fn decode_value(value: Option<wire::Value>) -> Result<Value, Error> {
    use wire::value::Kind;
    match value.and_then(|value| value.kind) {
        Some(Kind::Flag(value)) => Ok(Value::Flag(value)),
        Some(Kind::Count(value)) => Ok(Value::Count(value)),
        None => Err(Error::Invalid("missing value")),
    }
}

fn encode_field_value(value: FieldValue) -> wire::FieldValue {
    use wire::field::Kind;
    let field = match value.field {
        Field::Completed => Kind::Completed(()),
        Field::Progress { axis } => Kind::Progress(axis),
    };
    wire::FieldValue {
        field: Some(wire::Field { kind: Some(field) }),
        value: Some(wire::Value {
            kind: Some(encode_value(value.value)),
        }),
    }
}

fn encode_value(value: Value) -> wire::value::Kind {
    use wire::value::Kind;
    match value {
        Value::Flag(value) => Kind::Flag(value),
        Value::Count(value) => Kind::Count(value),
    }
}
