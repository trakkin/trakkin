mod planner;

pub use planner::{Change, Plan, Unmatched};

use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{Application, error::Error, mappings::Mappings, models::catalog::Source};
use planner::Watched;

#[derive(Clone, Copy, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub source: Uuid,
    pub destination: Uuid,
}

pub struct Run {
    pub writes: Vec<Write>,
    pub unmatched: Vec<Unmatched>,
}

pub struct Write {
    pub change: Change,
    pub error: Option<Error>,
}

pub async fn preview(application: &Application, route: Route) -> Result<Plan, Error> {
    let mappings = Mappings::load(&application.data_directory)?;
    let store = &application.catalog.store;
    let source = store.source(route.source).await?;
    let destination = store.source(route.destination).await?;
    let items = store.items(&source).await?;
    let mut destinations = store.items(&destination).await?;

    let watched = Watched::new(&items, &mappings);
    let references = watched.missing_references(&destinations);
    if !references.is_empty() {
        let found = application
            .connections
            .lookup(destination.connection_id, destination.key, references)
            .await?;
        destinations.extend(found);
    }
    Ok(watched.plan(&destinations))
}

pub async fn run(application: &Application, route: Route) -> Result<Run, Error> {
    let destination = application.catalog.store.source(route.destination).await?;
    let plan = preview(application, route).await?;
    let mut writes = Vec::new();
    for change in plan.changes {
        let error = write(application, &destination, &change).await.err();
        writes.push(Write { change, error });
    }
    Ok(Run {
        writes,
        unmatched: plan.unmatched,
    })
}

async fn write(
    application: &Application,
    destination: &Source,
    change: &Change,
) -> Result<(), Error> {
    let item = application
        .connections
        .write(
            destination.connection_id,
            destination.key.clone(),
            change.destination.key.clone(),
            change.fields.clone(),
        )
        .await?;
    Ok(application
        .catalog
        .store
        .record(destination.id, &item)
        .await?)
}
