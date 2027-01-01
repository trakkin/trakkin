use std::sync::Arc;

use semver::Version;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{ProviderService, support::latest_release};
use crate::{
    adapters::provider_oci::{
        InspectedProviderArtifact, ProviderArtifactSource, PulledProviderArtifact,
    },
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        AvailableProvider, ChangeProviderRelease, ChangeProviderSourceChecks, InstallProvider,
        PreviousProviderRelease, Provider, ProviderRegistryApi, ProviderReleaseCompatibility,
        ProviderSource, ProviderUpdatePolicy, RefreshProviderSource, RemoveProvider,
        TrustProviderSource,
    },
    storage::providers::{
        PROVIDER_EXECUTABLE, ProviderStore, RESTORE_REFRESH_REQUIRED, artifact_matches,
    },
};

mod artifacts;
pub(super) mod fixtures;
mod history;
mod installation;
mod reconciliation;
mod releases;
mod sources;
