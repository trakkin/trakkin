use super::*;

impl ProbedProviderRegistry {
    pub fn new(registry: PostgresProviderRegistry) -> Self {
        Self {
            launcher: AdapterProcessLauncher::new(registry.clone()),
            registry,
        }
    }

    pub(super) async fn install(
        &self,
        command: InstallProvider,
    ) -> Result<ProviderSnapshot, ApplicationError> {
        let version = parse_provider_version(&command.version)?;
        validate_index_digest(&command.index_digest)?;
        ensure_supported_platform(&self.registry.platform)?;
        let _lifecycle_lock = self
            .registry
            .acquire_lifecycle_lock()
            .await
            .map_err(internal_error)?;
        let source = self.registry.source(command.source_id).await?;
        let prepared = self
            .registry
            .prepare_artifact(
                &source,
                &command.provider_id,
                &version,
                &command.index_digest,
                command.artifact_id,
            )
            .await?;
        self.validate_candidate(&prepared, command.source_id)
            .await?;
        self.registry.commit_install(command, prepared).await
    }

    pub(super) async fn inspect(
        &self,
        command: InspectProviderRelease,
    ) -> Result<ProviderReleaseInspectionSnapshot, ApplicationError> {
        let version = parse_provider_version(&command.version)?;
        ensure_supported_platform(&self.registry.platform)?;
        let source = self
            .registry
            .listed_source(command.source_id)
            .await?
            .snapshot();
        let inspection = self
            .registry
            .artifact_source
            .inspect(
                &source,
                &command.provider_id,
                &version,
                &self.registry.platform,
            )
            .await?;
        let mut snapshot = inspection_snapshot(inspection, self.registry.platform.clone())?;
        snapshot.provider_id = command.provider_id;
        Ok(snapshot)
    }

    async fn validate_candidate(
        &self,
        prepared: &PreparedArtifact,
        source_id: Uuid,
    ) -> Result<(), ApplicationError> {
        let result = async {
            self.verify_staged(prepared).await?;
            self.registry.source(source_id).await?;
            self.probe(prepared).await?;
            self.verify_staged(prepared).await?;
            self.registry.source(source_id).await.map(|_| ())
        }
        .await;
        if result.is_err() {
            self.registry.discard_candidate(prepared.artifact_id).await;
        }
        result
    }

    async fn verify_staged(&self, prepared: &PreparedArtifact) -> Result<(), ApplicationError> {
        if artifact_matches(
            &self.registry.artifact_directory(prepared.artifact_id),
            &prepared.artifact.binary_digest,
        )
        .await
        .map_err(internal_error)?
        {
            Ok(())
        } else {
            Err(ApplicationError::new(
                ApplicationErrorCode::InvalidProviderData,
                "staged provider bytes no longer match the approved digest",
            ))
        }
    }

    async fn probe(&self, prepared: &PreparedArtifact) -> Result<(), ApplicationError> {
        let working_directory = self.registry.artifact_directory(prepared.artifact_id);
        self.launcher
            .probe_target(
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
                    format!("provider probe failed: {error}"),
                )
            })
    }
}
