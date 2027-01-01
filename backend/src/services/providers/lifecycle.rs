use semver::Version;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    ProviderService,
    support::{
        ensure_supported_platform, inspection_snapshot, parse_provider_version,
        provider_update_error_message, validate_index_digest,
    },
};
use crate::{
    error::{ApplicationError, ApplicationErrorCode},
    models::providers::{
        ChangeProviderRelease, ChangeProviderUpdatePolicy, InspectProviderRelease, InstallProvider,
        Provider, ProviderLaunchTarget, ProviderReleaseInspection, ProviderSource,
        ProviderUpdatePolicy, RefreshProviderSource,
    },
    storage::providers::{PROVIDER_EXECUTABLE, PreparedArtifact, artifact_matches, internal_error},
};

impl ProviderService {
    pub(crate) async fn refresh_due_source(
        &self,
        checked_at: OffsetDateTime,
    ) -> Result<bool, ApplicationError> {
        let Some(source_id) = self.store.claim_due_source(checked_at).await? else {
            return Ok(false);
        };
        if let Err(error) = self
            .refresh(
                RefreshProviderSource {
                    source_id,
                    checked_at,
                },
                false,
            )
            .await
        {
            tracing::warn!(
                provider.source.id = %source_id,
                error.code = error.code.as_str(),
                "provider source refresh failed"
            );
        }
        Ok(true)
    }

    pub(super) async fn install(
        &self,
        command: InstallProvider,
    ) -> Result<Provider, ApplicationError> {
        let version = parse_provider_version(&command.version)?;
        validate_index_digest(&command.index_digest)?;
        ensure_supported_platform(&self.store.platform)?;
        let _lifecycle_lock = self
            .store
            .acquire_lifecycle_lock()
            .await
            .map_err(internal_error)?;
        let source = self.store.source(command.source_id).await?;
        let prepared = self
            .prepare_release(
                &source,
                &command.provider_id,
                &version,
                &command.index_digest,
                command.artifact_id,
                command.update_policy == ProviderUpdatePolicy::Automatic,
            )
            .await?;
        self.validate_candidate(&prepared, &command.provider_id, None)
            .await?;
        self.store.commit_install(command, prepared).await
    }

    pub(super) async fn change_release(
        &self,
        command: ChangeProviderRelease,
        automatic: bool,
    ) -> Result<Provider, ApplicationError> {
        let version = parse_provider_version(&command.version)?;
        validate_index_digest(&command.index_digest)?;
        ensure_supported_platform(&self.store.platform)?;
        let _lifecycle_lock = self
            .store
            .acquire_lifecycle_lock()
            .await
            .map_err(internal_error)?;
        let current = self.store.installed_release(&command.provider_id).await?;
        if current.update_policy == ProviderUpdatePolicy::Pinned {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "Unpin this release before changing its version.",
            ));
        }
        if current.index_digest == command.index_digest {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "This release is already installed.",
            ));
        }
        let offered = current.available_version.as_deref() == Some(command.version.as_str())
            && current.available_index_digest.as_deref() == Some(command.index_digest.as_str());
        if automatic && !(offered && current.update_policy == ProviderUpdatePolicy::Automatic) {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "The source no longer offers this update.",
            ));
        }
        let current_version = Version::parse(&current.version).map_err(internal_error)?;
        let update_policy = if offered || version > current_version {
            current.update_policy
        } else {
            ProviderUpdatePolicy::Manual
        };
        let source = current.source.clone().trusted_snapshot()?;
        let prepared = match self
            .store
            .prepare_previous(&command, current.previous_artifact_id)
            .await?
        {
            Some(prepared) => prepared,
            None => {
                self.prepare_release(
                    &source,
                    &command.provider_id,
                    &version,
                    &command.index_digest,
                    command.artifact_id,
                    automatic,
                )
                .await?
            }
        };
        let connections = self
            .validate_candidate(&prepared, &command.provider_id, Some(current.artifact_id))
            .await?;
        self.store
            .commit_release(
                command,
                current,
                prepared,
                connections,
                automatic,
                update_policy,
            )
            .await
    }

    pub(super) async fn change_policy(
        &self,
        command: ChangeProviderUpdatePolicy,
    ) -> Result<Provider, ApplicationError> {
        let provider = {
            let _lifecycle = self
                .store
                .acquire_lifecycle_lock()
                .await
                .map_err(internal_error)?;
            if command.update_policy == ProviderUpdatePolicy::Automatic {
                let current = self.store.installed_release(&command.provider_id).await?;
                let verified = current.verified_publisher.is_some();
                if current.source.trusted_snapshot()?.publisher.is_none() || !verified {
                    return Err(no_publisher());
                }
            }
            self.store.change_policy(&command).await?
        };
        let Some(update) = provider.available_update.clone() else {
            return Ok(provider);
        };
        if command.update_policy != ProviderUpdatePolicy::Automatic {
            return Ok(provider);
        }
        self.automatic_update(ChangeProviderRelease {
            provider_id: command.provider_id,
            artifact_id: crate::random_uuid()?,
            version: update.version,
            index_digest: update.index_digest,
            changed_at: command.updated_at,
        })
        .await?;
        self.store.provider(&provider.provider_id).await
    }

    pub(super) async fn refresh(
        &self,
        command: RefreshProviderSource,
        recover_restore: bool,
    ) -> Result<ProviderSource, ApplicationError> {
        let (source, updates) = self.discover_updates(&command, recover_restore).await?;
        if source.revoked_at.is_none() {
            self.repair_releases(&source, command.checked_at).await?;
        }
        for update in updates {
            self.automatic_update(update).await?;
        }
        Ok(source)
    }

    async fn repair_releases(
        &self,
        source: &ProviderSource,
        checked_at: OffsetDateTime,
    ) -> Result<(), ApplicationError> {
        let provider_ids = self.store.provider_ids(source.id).await?;
        for provider_id in provider_ids {
            if let Err(error) = self.repair_release(source, &provider_id).await {
                self.store
                    .record_update_error(
                        &provider_id,
                        &provider_update_error_message(&error),
                        checked_at,
                    )
                    .await?;
            }
        }
        Ok(())
    }

    /// Downloads the installed release again if its files are missing, damaged or built for another
    /// platform. Its index digest was approved when it was installed and covers every platform.
    async fn repair_release(
        &self,
        source: &ProviderSource,
        provider_id: &str,
    ) -> Result<(), ApplicationError> {
        let _lifecycle_lock = self
            .store
            .acquire_lifecycle_lock()
            .await
            .map_err(internal_error)?;
        let current = self.store.installed_release(provider_id).await?;
        if self
            .store
            .artifact_usable(
                current.artifact_id,
                &current.platform,
                &current.binary_digest,
            )
            .await
            .map_err(internal_error)?
        {
            return Ok(());
        }
        let version = Version::parse(&current.version).map_err(internal_error)?;
        let artifact = self
            .store
            .pull_artifact(source, provider_id, &version, &current.index_digest)
            .await?;
        self.store.remove_artifact(current.artifact_id).await;
        self.store
            .stage_artifact(current.artifact_id, &artifact.binary)
            .await?;
        self.store
            .record_repair(current.artifact_id, &artifact)
            .await?;
        tracing::info!(
            provider.id = %provider_id,
            provider.version = %current.version,
            provider.artifact.id = %current.artifact_id,
            "provider release downloaded again"
        );
        Ok(())
    }

    async fn automatic_update(
        &self,
        command: ChangeProviderRelease,
    ) -> Result<(), ApplicationError> {
        if let Err(error) = self.change_release(command.clone(), true).await {
            self.store
                .record_automatic_update_error(&command, &provider_update_error_message(&error))
                .await?;
        }
        Ok(())
    }

    pub(super) async fn inspect(
        &self,
        command: InspectProviderRelease,
    ) -> Result<ProviderReleaseInspection, ApplicationError> {
        let version = parse_provider_version(&command.version)?;
        ensure_supported_platform(&self.store.platform)?;
        let source = self
            .store
            .listed_source(command.source_id)
            .await?
            .snapshot();
        let inspection = self
            .store
            .artifact_source
            .inspect(
                &source,
                &command.provider_id,
                &version,
                &self.store.platform,
            )
            .await?;
        let mut snapshot = inspection_snapshot(inspection, self.store.platform.clone())?;
        snapshot.provider_id = command.provider_id;
        match self
            .verify_publisher(&source, &snapshot.provider_id, &snapshot.index_digest)
            .await
        {
            Ok(publisher) => snapshot.publisher = publisher,
            Err(error) => snapshot.verification_error = Some(error.message),
        }
        Ok(snapshot)
    }

    async fn prepare_release(
        &self,
        source: &ProviderSource,
        provider_id: &str,
        version: &Version,
        index_digest: &str,
        artifact_id: Uuid,
        automatic: bool,
    ) -> Result<PreparedArtifact, ApplicationError> {
        let publisher = self
            .verify_publisher(source, provider_id, index_digest)
            .await?;
        if automatic && publisher.is_none() {
            return Err(no_publisher());
        }
        let artifact = self
            .store
            .pull_artifact(source, provider_id, version, index_digest)
            .await?;
        self.store
            .stage_artifact(artifact_id, &artifact.binary)
            .await?;
        Ok(PreparedArtifact {
            artifact_id,
            artifact,
            publisher,
        })
    }

    async fn validate_candidate(
        &self,
        prepared: &PreparedArtifact,
        provider_id: &str,
        expected: Option<Uuid>,
    ) -> Result<Vec<(Uuid, i64)>, ApplicationError> {
        let result = async {
            self.verify_staged(prepared).await?;
            self.store
                .authorize_candidate(provider_id, expected)
                .await?;
            self.probe(prepared).await?;
            // A probe runs third-party code. Recheck the file and source trust before
            // exposing any saved credentials to the candidate.
            self.verify_staged(prepared).await?;
            self.store
                .authorize_candidate(provider_id, expected)
                .await?;
            if let Some(active) = expected {
                self.preflight_connections(prepared, provider_id, active)
                    .await
            } else {
                Ok(Vec::new())
            }
        }
        .await;
        if result.is_err() {
            self.store.remove_artifact(prepared.artifact_id).await;
        }
        result
    }

    async fn verify_staged(&self, prepared: &PreparedArtifact) -> Result<(), ApplicationError> {
        if artifact_matches(
            &self.store.artifact_directory(prepared.artifact_id),
            &prepared.artifact.binary_digest,
        )
        .await
        .map_err(internal_error)?
        {
            Ok(())
        } else {
            Err(ApplicationError::new(
                ApplicationErrorCode::InvalidProviderData,
                "The staged provider no longer matches the approved digest.",
            ))
        }
    }

    async fn preflight_connections(
        &self,
        prepared: &PreparedArtifact,
        provider_id: &str,
        active: Uuid,
    ) -> Result<Vec<(Uuid, i64)>, ApplicationError> {
        let selected = self.store.ready_connections(provider_id).await?;
        if selected.is_empty() {
            return Ok(selected);
        }
        for (connection_id, revision) in &selected {
            let connections = self.connections.as_ref().ok_or_else(|| {
                ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "Trakkin couldn't check the new release against existing connections.",
                )
            })?;
            let stored = connections
                .stored(*connection_id)
                .await
                .map_err(internal_error)?
                .ok_or_else(|| {
                    ApplicationError::new(
                        ApplicationErrorCode::ProviderConflict,
                        "A connection changed during provider preparation.",
                    )
                })?;
            if stored.provider_id != provider_id {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "A connection's provider changed during preparation.",
                ));
            }
            let accounts = self.store.accounts(*connection_id).await?;
            let working_directory = self.store.artifact_directory(prepared.artifact_id);
            self.verify_staged(prepared).await?;
            self.store
                .authorize_candidate(provider_id, Some(active))
                .await?;
            crate::adapters::provider::probe_connection(
                ProviderLaunchTarget {
                    provider_id: provider_id.into(),
                    published_id: prepared.artifact.metadata.id.clone(),
                    version: prepared.artifact.metadata.version.to_string(),
                    artifact_id: prepared.artifact_id,
                    executable: working_directory.join(PROVIDER_EXECUTABLE),
                    working_directory,
                },
                format!(
                    "provider-candidate-{}-{connection_id}",
                    prepared.artifact_id
                ),
                stored.configuration(),
                accounts,
                |session| connections.bind_credentials(session, &stored, active, Some(*revision)),
                || async {
                    self.store
                        .authorize_candidate(provider_id, Some(active))
                        .await
                        .is_ok()
                        && self
                            .store
                            .connection_is_current(*connection_id, provider_id, *revision)
                            .await
                            .unwrap_or(false)
                },
            )
            .await
            .map_err(|_| {
                ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "This provider release is incompatible with an existing connection.",
                )
            })?;
        }
        self.verify_staged(prepared).await?;
        Ok(selected)
    }

    async fn probe(&self, prepared: &PreparedArtifact) -> Result<(), ApplicationError> {
        let working_directory = self.store.artifact_directory(prepared.artifact_id);
        crate::adapters::provider::probe(
            ProviderLaunchTarget {
                provider_id: prepared.artifact.metadata.id.clone(),
                published_id: prepared.artifact.metadata.id.clone(),
                version: prepared.artifact.metadata.version.to_string(),
                artifact_id: prepared.artifact_id,
                executable: working_directory.join(PROVIDER_EXECUTABLE),
                working_directory,
            },
            format!("provider-artifact-probe-{}", prepared.artifact_id),
        )
        .await
        .map_err(|error| {
            ApplicationError::new(
                ApplicationErrorCode::InvalidProviderData,
                format!("Trakkin could not start the provider. {error}"),
            )
        })
    }
}

fn no_publisher() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderConflict,
        "Automatic updates require a configured source publisher and a verified release.",
    )
}
