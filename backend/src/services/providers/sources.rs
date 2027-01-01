use semver::Version;

use super::{
    ProviderService,
    support::{latest_release, provider_update_error_message, validate_source},
};
use crate::{
    error::ApplicationError,
    models::providers::{
        ChangeProviderRelease, ProviderSource, RefreshProviderSource, TrustProviderSource,
    },
    storage::providers::{UpdateCandidate, internal_error, provider_source_restore_required},
};

impl ProviderService {
    pub(super) async fn trust_source(
        &self,
        command: TrustProviderSource,
    ) -> Result<ProviderSource, ApplicationError> {
        validate_source(&command)?;
        let mut source = self.store.create_source(command).await?;
        match self.store.artifact_source.list_releases(&source).await {
            Ok(available) => source.available_providers = available,
            Err(error) => source.last_error = Some(error.message),
        }
        self.store.save_listing(&source).await?;
        Ok(source)
    }

    pub(super) async fn discover_updates(
        &self,
        command: &RefreshProviderSource,
        recover_restore: bool,
    ) -> Result<(ProviderSource, Vec<ChangeProviderRelease>), ApplicationError> {
        let source = self.store.listed_source(command.source_id).await?;
        if source.restore_quarantined && (!recover_restore || source.revoked_at.is_some()) {
            return Err(provider_source_restore_required());
        }
        if !recover_restore && source.next_check_at.is_none() {
            return Ok((source.snapshot(), Vec::new()));
        }
        let source = source.snapshot();
        let discovery = self.store.artifact_source.list_releases(&source).await;
        let available_providers = match discovery {
            Ok(available_providers) => available_providers,
            Err(error) => {
                self.store
                    .record_source_error(command, &error.message)
                    .await?;
                return Err(error);
            }
        };
        if source.revoked_at.is_some() {
            let source = self
                .store
                .refresh_revoked(command, &available_providers)
                .await?;
            return Ok((source, Vec::new()));
        }
        let providers = self.store.discovery_candidates(command.source_id).await?;
        let mut candidates = Vec::new();
        for provider in providers {
            let installed = Version::parse(&provider.version).map_err(internal_error)?;
            let selected = latest_release(&available_providers, &provider.provider_id, &installed);
            let release = if let Some(version) = selected {
                match self
                    .store
                    .artifact_source
                    .inspect(
                        &source,
                        &provider.provider_id,
                        &version,
                        &self.store.platform,
                    )
                    .await
                {
                    Ok(release) if release.index_digest != provider.index_digest => {
                        Some((version.to_string(), release.index_digest))
                    }
                    Ok(_) => None,
                    Err(error) => {
                        self.store
                            .record_update_error(
                                &provider.provider_id,
                                &provider_update_error_message(&error),
                                command.checked_at,
                            )
                            .await?;
                        continue;
                    }
                }
            } else {
                None
            };
            candidates.push(UpdateCandidate { provider, release });
        }
        self.store
            .save_discovery(command, recover_restore, &available_providers, candidates)
            .await
    }
}
