use std::sync::Arc;

use time::OffsetDateTime;
use trakkin::{
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        ChangeProviderRelease, ChangeProviderUpdatePolicy, InspectProviderRelease, InstallProvider,
        ProviderApiFuture, ProviderInstallationSnapshot, ProviderRegistryApi,
        ProviderReleaseInspectionSnapshot, ProviderSnapshot, ProviderSourceSnapshot,
        RefreshProviderSource, RemoveProvider, RemoveProviderSource, SharedProviderRegistry,
        TrustProviderSource,
    },
};
use uuid::Uuid;

pub const CONNECTION_ID: Uuid = Uuid::from_u128(1);

struct StaticProviderRegistry;

pub fn static_provider_registry() -> SharedProviderRegistry {
    Arc::new(StaticProviderRegistry)
}

impl ProviderRegistryApi for StaticProviderRegistry {
    fn provider_history(
        &self,
        _provider_id: String,
    ) -> ProviderApiFuture<'_, Vec<ProviderInstallationSnapshot>> {
        unsupported_provider_operation()
    }

    fn ensure_provider_installed(&self, _provider_id: &str) -> ProviderApiFuture<'_, ()> {
        Box::pin(async { Ok(()) })
    }

    fn list_provider_sources(&self) -> ProviderApiFuture<'_, Vec<ProviderSourceSnapshot>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn trust_provider_source(
        &self,
        _command: TrustProviderSource,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        unsupported_provider_operation()
    }

    fn change_provider_source_trust(
        &self,
        _command: trakkin::models::providers::ChangeProviderSourceTrust,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        unsupported_provider_operation()
    }

    fn change_provider_source_checks(
        &self,
        _command: trakkin::models::providers::ChangeProviderSourceChecks,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        unsupported_provider_operation()
    }

    fn refresh_provider_source(
        &self,
        _command: RefreshProviderSource,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        unsupported_provider_operation()
    }

    fn remove_provider_source(&self, _command: RemoveProviderSource) -> ProviderApiFuture<'_, ()> {
        unsupported_provider_operation()
    }

    fn inspect_provider_release(
        &self,
        _command: InspectProviderRelease,
    ) -> ProviderApiFuture<'_, ProviderReleaseInspectionSnapshot> {
        unsupported_provider_operation()
    }

    fn list_providers(&self) -> ProviderApiFuture<'_, Vec<ProviderSnapshot>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn install_provider(
        &self,
        _command: InstallProvider,
    ) -> ProviderApiFuture<'_, ProviderSnapshot> {
        unsupported_provider_operation()
    }

    fn change_provider_release(
        &self,
        _command: ChangeProviderRelease,
    ) -> ProviderApiFuture<'_, ProviderSnapshot> {
        unsupported_provider_operation()
    }

    fn change_provider_update_policy(
        &self,
        _command: ChangeProviderUpdatePolicy,
    ) -> ProviderApiFuture<'_, ProviderSnapshot> {
        unsupported_provider_operation()
    }

    fn remove_provider(&self, _command: RemoveProvider) -> ProviderApiFuture<'_, ()> {
        unsupported_provider_operation()
    }
}

fn unsupported_provider_operation<T>() -> ProviderApiFuture<'static, T> {
    Box::pin(async {
        Err(ApplicationError::new(
            ApplicationErrorCode::InvalidRequest,
            "provider operation is unavailable in this test",
        ))
    })
}

pub fn timestamp(second: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_900_000_000 + second).expect("test timestamp is valid")
}
