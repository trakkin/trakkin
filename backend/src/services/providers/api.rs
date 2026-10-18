use super::*;

impl ProviderLaunchResolver for PostgresProviderRegistry {
    fn resolve_provider(&self, provider_id: &str) -> ProviderFuture<'_, ProviderLaunchTarget> {
        let provider_id = provider_id.to_owned();
        Box::pin(async move { self.resolve(&provider_id).await })
    }
}

impl ProviderRegistryApi for ProbedProviderRegistry {
    fn provider_history(
        &self,
        provider_id: String,
    ) -> ProviderApiFuture<'_, ProviderHistorySnapshot> {
        Box::pin(async move { self.history(&provider_id).await })
    }

    fn rollback_provider(
        &self,
        command: RollbackProvider,
    ) -> ProviderApiFuture<'_, ProviderSnapshot> {
        Box::pin(self.rollback(command))
    }

    fn ensure_provider_installed(&self, provider_id: &str) -> ProviderApiFuture<'_, ()> {
        let provider_id = provider_id.to_owned();
        Box::pin(async move {
            self.registry
                .resolve(&provider_id)
                .await
                .map(|_| ())
                .map_err(provider_launch_application_error)
        })
    }

    fn list_provider_sources(&self) -> ProviderApiFuture<'_, Vec<ProviderSourceSnapshot>> {
        Box::pin(self.registry.sources())
    }

    fn trust_provider_source(
        &self,
        command: TrustProviderSource,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        Box::pin(async move {
            let source_id = command.source_id;
            let result = self.registry.trust_source(command).await;
            match &result {
                Ok(source) => tracing::info!(
                    provider.source.id = %source_id,
                    available_provider_count = source.available_providers.len(),
                    execution_trusted = source.revoked_at.is_none(),
                    publisher_configured = source.publisher.is_some(),
                    "provider source added"
                ),
                Err(error) => tracing::warn!(
                    provider.source.id = %source_id,
                    error.code = error.code.as_str(),
                    "provider source trust failed"
                ),
            }
            result
        })
    }

    fn change_provider_source_trust(
        &self,
        command: ChangeProviderSourceTrust,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        Box::pin(self.registry.change_source_trust(command))
    }

    fn change_provider_source_checks(
        &self,
        command: ChangeProviderSourceChecks,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        Box::pin(self.registry.change_source_checks(command))
    }

    fn refresh_provider_source(
        &self,
        command: RefreshProviderSource,
    ) -> ProviderApiFuture<'_, ProviderSourceSnapshot> {
        Box::pin(async move {
            let source_id = command.source_id;
            let result = self.refresh(command, true).await;
            match &result {
                Ok(source) => tracing::info!(
                    provider.source.id = %source_id,
                    available_provider_count = source.available_providers.len(),
                    "provider source refreshed"
                ),
                Err(error) => tracing::warn!(
                    provider.source.id = %source_id,
                    error.code = error.code.as_str(),
                    "provider source refresh failed"
                ),
            }
            result
        })
    }

    fn remove_provider_source(&self, command: RemoveProviderSource) -> ProviderApiFuture<'_, ()> {
        Box::pin(async move {
            let source_id = command.source_id;
            let result = self.registry.remove_source(command).await;
            match &result {
                Ok(()) => tracing::info!(
                    provider.source.id = %source_id,
                    "provider source removed"
                ),
                Err(error) => tracing::warn!(
                    provider.source.id = %source_id,
                    error.code = error.code.as_str(),
                    "provider source removal failed"
                ),
            }
            result
        })
    }

    fn inspect_provider_release(
        &self,
        command: InspectProviderRelease,
    ) -> ProviderApiFuture<'_, ProviderReleaseInspectionSnapshot> {
        Box::pin(self.inspect(command))
    }

    fn list_providers(&self) -> ProviderApiFuture<'_, Vec<ProviderSnapshot>> {
        Box::pin(self.registry.providers())
    }

    fn install_provider(
        &self,
        command: InstallProvider,
    ) -> ProviderApiFuture<'_, ProviderSnapshot> {
        Box::pin(async move {
            let source_id = command.source_id;
            let artifact_id = command.artifact_id;
            let provider_id = command.provider_id.clone();
            let result = self.install(command).await;
            match &result {
                Ok(provider) => tracing::info!(
                    provider.id = %provider.provider_id,
                    provider.version = %provider.version,
                    provider.source.id = %source_id,
                    provider.artifact.id = %artifact_id,
                    "provider installed"
                ),
                Err(error) => tracing::warn!(
                    provider.id = %provider_id,
                    provider.source.id = %source_id,
                    provider.artifact.id = %artifact_id,
                    error.code = error.code.as_str(),
                    "provider installation failed"
                ),
            }
            result
        })
    }

    fn update_provider(&self, command: UpdateProvider) -> ProviderApiFuture<'_, ProviderSnapshot> {
        Box::pin(async move {
            let provider_id = command.provider_id.clone();
            let artifact_id = command.artifact_id;
            let result = self.update(command).await;
            match &result {
                Ok(provider) => tracing::info!(
                    provider.id = %provider.provider_id,
                    provider.version = %provider.version,
                    provider.artifact.id = %artifact_id,
                    "provider updated"
                ),
                Err(error) => tracing::warn!(
                    provider.id = %provider_id,
                    provider.artifact.id = %artifact_id,
                    error.code = error.code.as_str(),
                    "provider update failed"
                ),
            }
            result
        })
    }

    fn change_provider_update_policy(
        &self,
        command: ChangeProviderUpdatePolicy,
    ) -> ProviderApiFuture<'_, ProviderSnapshot> {
        Box::pin(async move {
            let provider_id = command.provider_id.clone();
            let update_policy = command.update_policy;
            let result = self.change_policy(command).await;
            match &result {
                Ok(provider) => tracing::info!(
                    provider.id = %provider.provider_id,
                    ?update_policy,
                    "provider update policy changed"
                ),
                Err(error) => tracing::warn!(
                    provider.id = %provider_id,
                    ?update_policy,
                    error.code = error.code.as_str(),
                    "provider update policy change failed"
                ),
            }
            result
        })
    }

    fn remove_provider(&self, command: RemoveProvider) -> ProviderApiFuture<'_, ()> {
        Box::pin(async move {
            let provider_id = command.provider_id.clone();
            let result = self.registry.remove_provider(command).await;
            match &result {
                Ok(()) => tracing::info!(provider.id = %provider_id, "provider removed"),
                Err(error) => tracing::warn!(
                    provider.id = %provider_id,
                    error.code = error.code.as_str(),
                    "provider removal failed"
                ),
            }
            result
        })
    }
}
