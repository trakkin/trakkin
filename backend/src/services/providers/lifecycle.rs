use super::*;

#[derive(FromRow)]
struct CandidateAdmission {
    restore_quarantined: bool,
    revoked_at: Option<OffsetDateTime>,
    artifact_id: Option<Uuid>,
    generation: Option<i64>,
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
    ) -> Result<ProviderHistorySnapshot, ApplicationError> {
        let mut transaction = self
            .registry
            .pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .await
            .map_err(internal_error)?;
        let (artifact_id, generation): (Uuid, i64) = sqlx::query_as(
            "SELECT artifact_id, generation FROM provider_deployments WHERE provider_id = $1
",
        )
        .bind(provider_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(internal_error)?
        .ok_or_else(provider_not_found)?;
        let rows = sqlx::query_as::<_, RetainedProviderHistoryRow>(
            "SELECT
    installation.artifact_id,
    installation.version,
    installation.index_digest,
    installation.binary_digest,
    verified.platform,
    verified.metadata,
    installation.artifact_id = $2 AS active
FROM provider_installations installation
LEFT JOIN provider_installation_authorizations verified
    ON
        verified.artifact_id = installation.artifact_id
        AND verified.provider_id = installation.provider_id
        AND verified.index_digest = installation.index_digest
        AND verified.binary_digest = installation.binary_digest
        AND verified.metadata = installation.metadata
WHERE installation.provider_id = $1
ORDER BY installation.installed_at DESC, installation.artifact_id
LIMIT 1000
",
        )
        .bind(provider_id)
        .bind(artifact_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(internal_error)?;
        let installations = rows
            .into_iter()
            .map(|row| {
                let compatible = row.metadata.as_ref().is_some_and(|metadata| {
                    self.registry
                        .validate_artifact_metadata(
                            provider_id,
                            &row.version,
                            row.platform.as_deref().unwrap_or_default(),
                            metadata.clone(),
                        )
                        .is_ok()
                });
                Ok(RetainedProviderInstallationSnapshot {
                    artifact_id: row.artifact_id,
                    version: row.version,
                    index_digest: row.index_digest,
                    binary_digest: row.binary_digest,
                    platform: row.platform,
                    active: row.active,
                    verified: row.metadata.is_some(),
                    compatible,
                })
            })
            .collect::<Result<Vec<_>, ApplicationError>>()?;
        let activations = sqlx::query_as(
            "SELECT generation, previous_artifact_id, artifact_id, selection_kind, reason
FROM provider_activation_history
WHERE provider_id = $1
ORDER BY generation DESC
LIMIT 1000
",
        )
        .bind(provider_id)
        .fetch_all(&mut *transaction)
        .await
        .map_err(internal_error)?;
        transaction.commit().await.map_err(internal_error)?;
        Ok(ProviderHistorySnapshot {
            provider_id: provider_id.into(),
            artifact_id,
            generation,
            installations,
            activations,
        })
    }

    pub async fn rollback(
        &self,
        command: RollbackProvider,
    ) -> Result<ProviderSnapshot, ApplicationError> {
        let selection = if let Some(reason) = command.recovery_reason.as_deref() {
            let reason = reason.trim();
            if !(8..=1024).contains(&reason.len()) || reason.chars().any(char::is_control) {
                return Err(ApplicationError::new(
                    ApplicationErrorCode::InvalidRequest,
                    "provider recovery requires a bounded audit reason",
                ));
            }
            ProviderSelection::OperatorRecovery(reason.into())
        } else {
            ProviderSelection::Rollback
        };
        let _lifecycle = self
            .registry
            .acquire_lifecycle_lock()
            .await
            .map_err(internal_error)?;
        let current = self.registry.update_target(&command.provider_id).await?;
        if current.update_policy == ProviderUpdatePolicy::Pinned {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "Unpin the installed release before replacing it.",
            ));
        }
        if current.generation != command.expected_generation {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "provider deployment changed before rollback",
            ));
        }
        let prepared = self
            .registry
            .prepare_retained(
                &command.provider_id,
                current.artifact_id,
                command.retained_artifact_id,
                command.new_artifact_id,
            )
            .await?;
        let evidence = self
            .registry
            .retained_evidence(command.retained_artifact_id)
            .await?;
        let connections = self
            .validate_candidate(
                &prepared,
                &command.provider_id,
                Some(current.deployment()),
                "retained",
                evidence.as_ref(),
            )
            .await?;
        let update = UpdateProvider {
            provider_id: command.provider_id,
            artifact_id: prepared.artifact_id,
            version: prepared.artifact.metadata.version.to_string(),
            index_digest: prepared.artifact.index_digest.clone(),
            updated_at: command.selected_at,
        };
        self.registry
            .commit_update(update, current, prepared, connections, selection)
            .await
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
        let evidence = self
            .registry
            .verify_publisher(&source, &command.provider_id, &command.index_digest)
            .await?;
        if command.update_policy == ProviderUpdatePolicy::Automatic && evidence.is_none() {
            return Err(no_publisher());
        }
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
        self.validate_candidate(
            &prepared,
            &command.provider_id,
            None,
            "manual",
            evidence.as_ref(),
        )
        .await?;
        self.registry.commit_install(command, prepared).await
    }

    pub(super) async fn update(
        &self,
        command: UpdateProvider,
    ) -> Result<ProviderSnapshot, ApplicationError> {
        self.apply_update(command, false).await
    }

    async fn apply_update(
        &self,
        command: UpdateProvider,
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
        let current = self.registry.update_target(&command.provider_id).await?;
        if current.update_policy == ProviderUpdatePolicy::Pinned {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "Unpin the installed release before replacing it.",
            ));
        }
        let current_version = Version::parse(&current.version).map_err(internal_error)?;
        validate_update_selection(
            &current_version,
            &current.index_digest,
            &version,
            &command.index_digest,
        )?;
        if automatic
            && (current.update_policy != ProviderUpdatePolicy::Automatic
                || current.available_index_digest.as_deref() != Some(command.index_digest.as_str())
                || current.available_version.as_deref() != Some(command.version.as_str())
                || version <= current_version
                || (current_version.pre.is_empty() && !version.pre.is_empty())
                || !version.build.is_empty())
        {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "Only a newer compatible release on the selected channel can update automatically. Review changed digests manually.",
            ));
        }
        let source = current.source_snapshot()?;
        let evidence = self
            .registry
            .verify_publisher(&source, &command.provider_id, &command.index_digest)
            .await?;
        if automatic && evidence.is_none() {
            return Err(no_publisher());
        }
        let prepared = match self
            .registry
            .prepare_artifact(
                &source,
                &command.provider_id,
                &version,
                &command.index_digest,
                command.artifact_id,
            )
            .await
        {
            Ok(prepared) => prepared,
            Err(error) => {
                self.registry
                    .record_update_error(
                        &command.provider_id,
                        &provider_update_error_message(&error),
                        command.updated_at,
                    )
                    .await?;
                return Err(error);
            }
        };
        let connections = match self
            .validate_candidate(
                &prepared,
                &command.provider_id,
                Some(current.deployment()),
                if automatic { "automatic" } else { "manual" },
                evidence.as_ref(),
            )
            .await
        {
            Ok(connections) => connections,
            Err(error) => {
                self.registry
                    .record_update_error(
                        &command.provider_id,
                        &provider_update_error_message(&error),
                        command.updated_at,
                    )
                    .await?;
                return Err(error);
            }
        };
        self.registry
            .commit_update(
                command,
                current,
                prepared,
                connections,
                ProviderSelection::Forward,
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
                let current = self.registry.update_target(&command.provider_id).await?;
                let source = current.source_snapshot()?;
                if source.publisher.is_none()
                    || self
                        .registry
                        .retained_evidence(current.artifact_id)
                        .await?
                        .is_none()
                {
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
        self.automatic_update(UpdateProvider {
            provider_id: command.provider_id,
            artifact_id: crate::random_uuid()?,
            version: update.version,
            index_digest: update.index_digest,
            updated_at: command.updated_at,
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
        for update in updates {
            self.automatic_update(update).await?;
        }
        Ok(source)
    }

    async fn automatic_update(&self, command: UpdateProvider) -> Result<(), ApplicationError> {
        if let Err(error) = self.apply_update(command.clone(), true).await {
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
            Ok(evidence) => snapshot.publisher = evidence.map(|e| e.publisher),
            Err(error) => snapshot.verification_error = Some(error.message),
        }
        Ok(snapshot)
    }

    async fn authorize_candidate(
        &self,
        provider_id: &str,
        expected: Option<ProviderDeployment>,
    ) -> Result<(), ApplicationError> {
        let identity = ProviderIdentity::parse(provider_id).map_err(internal_error)?;
        let row: Option<CandidateAdmission> = sqlx::query_as(
            r#"
SELECT s.restore_quarantined, s.revoked_at, p.artifact_id, d.generation
FROM provider_sources s
LEFT JOIN providers p ON p.provider_id = $2 AND p.source_id = s.id
LEFT JOIN
    provider_deployments d
    ON d.provider_id = p.provider_id AND d.artifact_id = p.artifact_id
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
        if admission.artifact_id != expected.map(|v| v.artifact_id)
            || admission.generation != expected.map(|v| v.generation)
        {
            return Err(ApplicationError::new(
                ApplicationErrorCode::ProviderConflict,
                "provider deployment changed before preflight",
            ));
        }
        Ok(())
    }

    async fn validate_candidate(
        &self,
        prepared: &PreparedArtifact,
        provider_id: &str,
        expected: Option<ProviderDeployment>,
        authority: &str,
        evidence: Option<&publisher::Evidence>,
    ) -> Result<Vec<(Uuid, i64)>, ApplicationError> {
        let result = async {
            self.registry
                .record_decision(prepared, provider_id, authority, evidence)
                .await?;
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

    async fn preflight_connections(
        &self,
        prepared: &PreparedArtifact,
        provider_id: &str,
        active: ProviderDeployment,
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
                    "provider update requires connection-aware candidate validation",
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
