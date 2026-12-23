use super::*;

#[derive(FromRow)]
struct CandidateAdmission {
    restore_quarantined: bool,
    revoked_at: Option<OffsetDateTime>,
    artifact_id: Option<Uuid>,
}

fn no_publisher() -> ApplicationError {
    ApplicationError::new(
        ApplicationErrorCode::ProviderConflict,
        "Automatic updates require a configured source publisher and a verified release.",
    )
}

impl ProbedProviderRegistry {
    pub async fn history(
        &self,
        provider_id: &str,
    ) -> Result<Vec<ProviderInstallationSnapshot>, ApplicationError> {
        let installations = sqlx::query_as(
            "SELECT version, index_digest, publisher, automatic, installed_at
FROM provider_installations
WHERE provider_id = $1
ORDER BY installed_at DESC, artifact_id
LIMIT 100
",
        )
        .bind(provider_id)
        .fetch_all(&self.registry.pool)
        .await
        .map_err(internal_error)?;
        if installations.is_empty() {
            return Err(provider_not_found());
        }
        Ok(installations)
    }

    pub fn new(registry: PostgresProviderRegistry) -> Self {
        Self {
            launcher: AdapterProcessLauncher::new(registry.clone()),
            registry,
            connections: None,
        }
    }

    pub fn with_connections(
        mut self,
        connections: crate::storage::connections::PostgresConnectionRepository,
    ) -> Self {
        self.connections = Some(connections);
        self
    }

    pub(crate) async fn refresh_due_source(
        &self,
        checked_at: OffsetDateTime,
    ) -> Result<bool, ApplicationError> {
        let Some(source_id) = self.registry.claim_due_source(checked_at).await? else {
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
                %source_id,
                error.code = error.code.as_str(),
                "provider source refresh failed"
            );
        }
        Ok(true)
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
        self.registry.commit_install(command, prepared).await
    }

    pub(super) async fn change_release(
        &self,
        command: ChangeProviderRelease,
        automatic: bool,
    ) -> Result<ProviderSnapshot, ApplicationError> {
        let version = parse_provider_version(&command.version)?;
        validate_index_digest(&command.index_digest)?;
        ensure_supported_platform(&self.registry.platform)?;
        let _lifecycle_lock = self
            .registry
            .acquire_lifecycle_lock()
            .await
            .map_err(internal_error)?;
        let current = self
            .registry
            .installed_release(&command.provider_id)
            .await?;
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
            .registry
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
        self.registry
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
    ) -> Result<ProviderSnapshot, ApplicationError> {
        let provider = {
            let _lifecycle = self
                .registry
                .acquire_lifecycle_lock()
                .await
                .map_err(internal_error)?;
            if command.update_policy == ProviderUpdatePolicy::Automatic {
                let current = self
                    .registry
                    .installed_release(&command.provider_id)
                    .await?;
                let verified = current.verified_publisher.is_some();
                if current.source.trusted_snapshot()?.publisher.is_none() || !verified {
                    return Err(no_publisher());
                }
            }
            self.registry.change_policy(&command).await?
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
        self.registry.provider(&provider.provider_id).await
    }

    pub(super) async fn refresh(
        &self,
        command: RefreshProviderSource,
        recover_restore: bool,
    ) -> Result<ProviderSourceSnapshot, ApplicationError> {
        let (source, updates) = self
            .registry
            .discover_updates(&command, recover_restore)
            .await?;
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
        source: &ProviderSourceSnapshot,
        checked_at: OffsetDateTime,
    ) -> Result<(), ApplicationError> {
        let provider_ids: Vec<String> = sqlx::query_scalar(
            "SELECT provider_id FROM providers WHERE source_id = $1 ORDER BY provider_id",
        )
        .bind(source.id)
        .fetch_all(&self.registry.pool)
        .await
        .map_err(internal_error)?;
        for provider_id in provider_ids {
            if let Err(error) = self.repair_release(source, &provider_id).await {
                self.registry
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
        source: &ProviderSourceSnapshot,
        provider_id: &str,
    ) -> Result<(), ApplicationError> {
        let _lifecycle_lock = self
            .registry
            .acquire_lifecycle_lock()
            .await
            .map_err(internal_error)?;
        let current = self.registry.installed_release(provider_id).await?;
        if self
            .registry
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
            .registry
            .pull_artifact(source, provider_id, &version, &current.index_digest)
            .await?;
        self.registry.remove_artifact(current.artifact_id).await;
        self.registry
            .stage_artifact(current.artifact_id, &artifact.binary)
            .await?;
        sqlx::query(
            "WITH repaired AS (
    UPDATE provider_installations
    SET platform = $2, binary_digest = $3, metadata = $4
    WHERE artifact_id = $1
    RETURNING provider_id
)

UPDATE providers SET last_update_error = NULL
WHERE provider_id IN (SELECT provider_id FROM repaired)
",
        )
        .bind(current.artifact_id)
        .bind(&self.registry.platform)
        .bind(&artifact.binary_digest)
        .bind(&artifact.metadata_value)
        .execute(&self.registry.pool)
        .await
        .map_err(internal_error)?;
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
            sqlx::query(
                "UPDATE providers SET last_update_error = $3
WHERE
    provider_id = $1 AND available_index_digest = $2
    AND update_policy = 'automatic'",
            )
            .bind(&command.provider_id)
            .bind(&command.index_digest)
            .bind(provider_update_error_message(&error))
            .execute(&self.registry.pool)
            .await
            .map_err(internal_error)?;
        }
        Ok(())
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
        match self
            .registry
            .verify_publisher(&source, &snapshot.provider_id, &snapshot.index_digest)
            .await
        {
            Ok(publisher) => snapshot.publisher = publisher,
            Err(error) => snapshot.verification_error = Some(error.message),
        }
        Ok(snapshot)
    }

    async fn authorize_candidate(
        &self,
        provider_id: &str,
        expected: Option<Uuid>,
    ) -> Result<(), ApplicationError> {
        let identity = ProviderIdentity::parse(provider_id).map_err(internal_error)?;
        let row: Option<CandidateAdmission> = sqlx::query_as(
            r#"
SELECT s.restore_quarantined, s.revoked_at, p.artifact_id
FROM provider_sources s
LEFT JOIN providers p ON p.provider_id = $2 AND p.source_id = s.id
WHERE s.id = $1
"#,
        )
        .bind(identity.source_id)
        .bind(provider_id)
        .fetch_optional(&self.registry.pool)
        .await
        .map_err(internal_error)?;
        let admission = row.ok_or_else(provider_source_not_found)?;
        if admission.revoked_at.is_some() {
            return Err(provider_source_revoked());
        }
        if admission.restore_quarantined {
            return Err(provider_source_restore_required());
        }
        if admission.artifact_id != expected {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "provider changed while its release was being prepared",
            ));
        }
        Ok(())
    }

    async fn prepare_release(
        &self,
        source: &ProviderSourceSnapshot,
        provider_id: &str,
        version: &Version,
        index_digest: &str,
        artifact_id: Uuid,
        automatic: bool,
    ) -> Result<PreparedArtifact, ApplicationError> {
        let publisher = self
            .registry
            .verify_publisher(source, provider_id, index_digest)
            .await?;
        if automatic && publisher.is_none() {
            return Err(no_publisher());
        }
        let artifact = self
            .registry
            .pull_artifact(source, provider_id, version, index_digest)
            .await?;
        self.registry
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
            self.authorize_candidate(provider_id, expected).await?;
            self.probe(prepared).await?;
            self.verify_staged(prepared).await?;
            self.authorize_candidate(provider_id, expected).await?;
            if let Some(active) = expected {
                self.preflight_connections(prepared, provider_id, active)
                    .await
            } else {
                Ok(Vec::new())
            }
        }
        .await;
        if result.is_err() {
            self.registry.remove_artifact(prepared.artifact_id).await;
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

    async fn preflight_connections(
        &self,
        prepared: &PreparedArtifact,
        provider_id: &str,
        active: Uuid,
    ) -> Result<Vec<(Uuid, i64)>, ApplicationError> {
        let selected = sqlx::query_as::<_, (Uuid, i64)>(
            "SELECT connection.id, connection.execution_revision
FROM connections connection
WHERE
    connection.provider_id = $1
    AND connection.status = 'ready'
ORDER BY connection.id
",
        )
        .bind(provider_id)
        .fetch_all(&self.registry.pool)
        .await
        .map_err(internal_error)?;
        if selected.is_empty() {
            return Ok(selected);
        }
        for (connection_id, revision) in &selected {
            let repository = self.connections.as_ref().ok_or_else(|| {
                ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "provider release change requires connection-aware candidate validation",
                )
            })?;
            let stored = repository
                .load_connection(*connection_id)
                .await
                .map_err(internal_error)?
                .ok_or_else(|| {
                    ApplicationError::new(
                        ApplicationErrorCode::ProviderConflict,
                        "connection changed during provider preparation",
                    )
                })?;
            if stored.provider_id != provider_id {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::ProviderConflict,
                    "connection provider changed during preparation",
                ));
            }
            let accounts = sqlx::query_as::<_, (String, String)>(
                "SELECT provider_key_namespace, provider_key_value
FROM accounts
WHERE connection_id = $1
",
            )
            .bind(connection_id)
            .fetch_all(&self.registry.pool)
            .await
            .map_err(internal_error)?
            .into_iter()
            .collect();
            let working_directory = self.registry.artifact_directory(prepared.artifact_id);
            self.verify_staged(prepared).await?;
            self.authorize_candidate(provider_id, Some(active)).await?;
            self.launcher
                .probe_connection_target(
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
                    |session| {
                        repository.bind_credentials(session, &stored, active, Some(*revision))
                    },
                    || async {
                        self.authorize_candidate(provider_id, Some(active))
                            .await
                            .is_ok()
                            && sqlx::query_scalar::<_, bool>(
                                r#"
SELECT EXISTS(
    SELECT 1 FROM connections
    WHERE
        id = $1 AND provider_id = $2 AND execution_revision = $3
        AND status = 'ready'
)
"#,
                            )
                            .bind(connection_id)
                            .bind(provider_id)
                            .bind(revision)
                            .fetch_one(&self.registry.pool)
                            .await
                            .unwrap_or(false)
                    },
                )
                .await
                .map_err(|_| {
                    ApplicationError::new(
                        ApplicationErrorCode::ProviderConflict,
                        "candidate provider is not compatible with an existing connection",
                    )
                })?;
        }
        self.verify_staged(prepared).await?;
        Ok(selected)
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
