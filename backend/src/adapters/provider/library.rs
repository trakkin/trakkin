pub use crate::models::catalog::SourceTarget;

use trakkin_provider_sdk::{
    common::Failure,
    library::{self as wire, content_address::Location, field, value, write_result::Outcome},
};

use super::AdapterProcess;
use crate::{
    adapters::sessions::{ConnectionRead, ProcessSessionRegistry, SessionAdmissionError},
    models::{
        catalog::{
            ContentAddress, Extent, Field, FieldValue, Item, ItemValue, ProgressCounter, State,
        },
        sync::{Change, WriteOutcome},
    },
};

pub struct ItemPage {
    pub items: Vec<Item>,
    pub cursor: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("provider call failed: {0}")]
    Call(#[from] wire::ClientError),
    #[error("provider session unavailable: {0}")]
    Admission(String),
    #[error("nothing confirms the write: {0}")]
    Uncertain(Failure),
    #[error("invalid library response: {0}")]
    Invalid(&'static str),
}

#[tonic::async_trait]
pub trait Gateway: Send + Sync {
    async fn list_items(
        &self,
        target: &SourceTarget,
        cursor: Option<String>,
    ) -> Result<ItemPage, Error>;
    async fn lookup(
        &self,
        target: &SourceTarget,
        references: Vec<String>,
    ) -> Result<Vec<Item>, Error>;
    async fn write(&self, target: &SourceTarget, change: &Change) -> Result<WriteOutcome, Error>;
}

pub struct ProcessGateway(ProcessSessionRegistry<AdapterProcess>);

impl From<SessionAdmissionError> for Error {
    fn from(error: SessionAdmissionError) -> Self {
        Self::Admission(error.to_string())
    }
}

impl From<Location> for ContentAddress {
    fn from(location: Location) -> Self {
        match location {
            Location::Reference(reference) => Self::Reference { reference },
            Location::Selection(selection) => Self::Selection { selection },
            Location::Counter(counter) => Self::Counter(ProgressCounter {
                reference: counter.reference,
                axis: counter.axis,
            }),
        }
    }
}

impl From<wire::Item> for Item {
    fn from(item: wire::Item) -> Self {
        Self {
            key: item.key,
            parent: item.parent,
            title: item.title,
            order: item.order,
            addresses: item
                .addresses
                .into_iter()
                .filter_map(|address| address.location)
                .map(ContentAddress::from)
                .collect(),
            extents: item
                .extents
                .into_iter()
                .map(|extent| Extent {
                    axis: extent.axis,
                    count: extent.count,
                })
                .collect(),
            state: item.state.map(|state| State {
                fields: state.fields.into_iter().filter_map(field_value).collect(),
                revision: state.revision,
            }),
        }
    }
}

impl From<FieldValue> for wire::FieldValue {
    fn from(value: FieldValue) -> Self {
        let field = match value.field {
            Field::Completed => field::Kind::Completed(()),
            Field::Progress { axis } => field::Kind::Progress(axis),
        };
        let value = match value.value {
            ItemValue::Flag(flag) => value::Kind::Flag(flag),
            ItemValue::Count(count) => value::Kind::Count(count),
        };
        Self {
            field: Some(wire::Field { kind: Some(field) }),
            value: Some(wire::Value { kind: Some(value) }),
        }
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
    ) -> Result<ItemPage, Error> {
        let (_access, mut client) = self.admit(target).await?;
        let page = client.list_items(key(target), cursor).await?;
        Ok(ItemPage {
            items: page.items.into_iter().map(Item::from).collect(),
            cursor: page.cursor,
        })
    }

    async fn lookup(
        &self,
        target: &SourceTarget,
        references: Vec<String>,
    ) -> Result<Vec<Item>, Error> {
        let (_access, mut client) = self.admit(target).await?;
        let items = client.lookup(key(target), references).await?;
        Ok(items.into_iter().map(Item::from).collect())
    }

    async fn write(&self, target: &SourceTarget, change: &Change) -> Result<WriteOutcome, Error> {
        let write = wire::Write {
            item: change.destination.key.clone(),
            fields: change.fields.iter().cloned().map(Into::into).collect(),
            expected_revision: change.destination.revision().map(str::to_owned),
        };
        let (_access, mut client) = self.admit(target).await?;
        let result = client.write(key(target), write).await?;
        match result.outcome {
            Some(Outcome::Applied(item)) => Ok(WriteOutcome::Applied(item.into())),
            Some(Outcome::Unchanged(item)) => Ok(WriteOutcome::Unchanged(item.into())),
            Some(Outcome::Conflicted(item)) => Ok(WriteOutcome::Conflicted(item.into())),
            Some(Outcome::Rejected(failure)) => Err(wire::ClientError::Provider(
                Failure::try_from(failure).map_err(invalid)?,
            )
            .into()),
            Some(Outcome::Uncertain(failure)) => Err(Error::Uncertain(
                Failure::try_from(failure).map_err(invalid)?,
            )),
            None => Err(Error::Invalid("the write has no result")),
        }
    }
}

fn key(target: &SourceTarget) -> wire::Key {
    wire::Key::new(&target.namespace, &target.key)
}

fn invalid(_: Failure) -> Error {
    Error::Invalid("the write failure is invalid")
}

// Fields that this version doesn't know are left out.
fn field_value(value: wire::FieldValue) -> Option<FieldValue> {
    let field = match value.field?.kind? {
        field::Kind::Completed(()) => Field::Completed,
        field::Kind::Progress(axis) => Field::Progress { axis },
    };
    let value = match value.value?.kind? {
        value::Kind::Flag(flag) => ItemValue::Flag(flag),
        value::Kind::Count(count) => ItemValue::Count(count),
    };
    Some(FieldValue { field, value })
}
