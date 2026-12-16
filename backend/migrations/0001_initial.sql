CREATE EXTENSION IF NOT EXISTS pg_trgm;

CREATE TABLE instance_settings (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    public_url TEXT,
    bind_address TEXT,
    options JSONB NOT NULL DEFAULT '{}',
    release_version TEXT,
    release_checked_at TIMESTAMPTZ,
    release_check_failed BOOLEAN NOT NULL DEFAULT FALSE
);

INSERT INTO instance_settings (singleton) VALUES (TRUE);

CREATE TABLE administration_events (
    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT,
    resource TEXT NOT NULL,
    request_id UUID,
    status INTEGER NOT NULL,
    previous_value TEXT,
    new_value TEXT
);

CREATE TABLE instance_backups (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    started_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    finished_at TIMESTAMPTZ,
    actor TEXT NOT NULL,
    destination TEXT NOT NULL,
    recipient TEXT NOT NULL,
    size_bytes BIGINT,
    error TEXT,
    removed_at TIMESTAMPTZ
);

CREATE UNIQUE INDEX instance_backup_active ON instance_backups (
    (finished_at IS NULL)
) WHERE finished_at IS NULL;

CREATE TABLE app_users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL CHECK (length(trim(name)) BETWEEN 1 AND 120),
    admin BOOLEAN NOT NULL DEFAULT FALSE,
    disabled BOOLEAN NOT NULL DEFAULT FALSE CHECK (NOT (admin AND disabled)),
    last_sign_in_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp
);

CREATE UNIQUE INDEX app_owner ON app_users (admin) WHERE admin;

INSERT INTO app_users (id, name, admin)
VALUES ('00000000-0000-0000-0000-000000000001', 'Administrator', TRUE);

CREATE TABLE login_setup (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    authentication_enabled BOOLEAN NOT NULL
);

CREATE TABLE login_identities (
    provider TEXT NOT NULL,
    subject TEXT NOT NULL,
    user_id UUID NOT NULL REFERENCES app_users (id) ON DELETE CASCADE,
    password_hash TEXT,
    PRIMARY KEY (provider, subject),
    UNIQUE (user_id, provider),
    CHECK ((provider = 'password') = (password_hash IS NOT NULL))
);

CREATE TABLE login_oidc (
    id UUID PRIMARY KEY,
    singleton BOOLEAN NOT NULL UNIQUE DEFAULT TRUE CHECK (singleton),
    nonce BYTEA NOT NULL,
    ciphertext BYTEA NOT NULL
);

CREATE TABLE login_sessions (
    token_hash BYTEA PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES app_users (id) ON DELETE CASCADE,
    oidc_id UUID REFERENCES login_oidc (id) ON DELETE CASCADE,
    issued_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    expires_at TIMESTAMPTZ,
    idle_seconds BIGINT,
    last_active_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp
);

CREATE INDEX login_sessions_expiry ON login_sessions (expires_at);

CREATE TABLE credential_key_state (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    fingerprint BYTEA NOT NULL CHECK (octet_length(fingerprint) = 32)
);

CREATE TABLE provider_sources (
    id UUID PRIMARY KEY,
    repository_url TEXT NOT NULL UNIQUE,
    publisher JSONB CHECK (jsonb_typeof(publisher) = 'object'),
    available_providers JSONB NOT NULL DEFAULT '[]'::JSONB CHECK (
        jsonb_typeof(available_providers) = 'array'
    ),
    trusted_at TIMESTAMPTZ NOT NULL,
    revoked_at TIMESTAMPTZ,
    restore_quarantined BOOLEAN NOT NULL DEFAULT FALSE,
    automatic_checks BOOLEAN NOT NULL DEFAULT TRUE,
    check_interval_minutes INTEGER NOT NULL DEFAULT 360 CHECK (
        check_interval_minutes >= 1
    ),
    last_checked_at TIMESTAMPTZ,
    last_error TEXT
);

INSERT INTO provider_sources (id, repository_url, trusted_at)
VALUES (
    '714f3570-8870-4c39-a621-27fb1307b610',
    'https://ghcr.io/trakkin/trakkin-providers',
    current_timestamp
);

CREATE TABLE providers (
    provider_id TEXT PRIMARY KEY CHECK (
        provider_id = source_id::TEXT || '/' || split_part(provider_id, '/', 2)
        AND split_part(provider_id, '/', 2) ~ '^[a-z0-9]+([.-][a-z0-9]+)*$'
        AND length(split_part(provider_id, '/', 2)) <= 256
    ),
    artifact_id UUID NOT NULL UNIQUE,
    source_id UUID NOT NULL REFERENCES provider_sources (id) ON DELETE RESTRICT,
    version TEXT NOT NULL CHECK (version <> ''),
    platform TEXT NOT NULL CHECK (
        platform IN ('linux/amd64', 'linux/arm64')
    ),
    index_digest TEXT NOT NULL CHECK (
        index_digest ~ '^sha256:[0-9a-f]{64}$'
    ),
    manifest_digest TEXT NOT NULL CHECK (
        manifest_digest ~ '^sha256:[0-9a-f]{64}$'
    ),
    metadata_digest TEXT NOT NULL CHECK (
        metadata_digest ~ '^sha256:[0-9a-f]{64}$'
    ),
    binary_digest TEXT NOT NULL CHECK (
        binary_digest ~ '^sha256:[0-9a-f]{64}$'
    ),
    metadata JSONB NOT NULL,
    update_policy TEXT NOT NULL CHECK (
        update_policy IN ('manual', 'automatic', 'pinned')
    ),
    available_version TEXT,
    available_index_digest TEXT CHECK (
        available_index_digest ~ '^sha256:[0-9a-f]{64}$'
    ),
    available_discovered_at TIMESTAMPTZ,
    last_update_error TEXT,
    installed_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    selection_kind TEXT NOT NULL DEFAULT 'activate' CHECK (
        selection_kind IN ('activate', 'rollback', 'operator_recovery')
    ),
    selection_reason TEXT,
    CHECK (
        (available_version IS NULL) = (available_discovered_at IS NULL)
    ),
    CHECK ((available_version IS NULL) = (available_index_digest IS NULL)),
    CHECK (
        available_version IS NULL OR available_index_digest <> index_digest
    )
);

CREATE TABLE provider_installations (
    artifact_id UUID PRIMARY KEY,
    provider_id TEXT NOT NULL,
    source_id UUID NOT NULL,
    version TEXT NOT NULL,
    index_digest TEXT NOT NULL,
    binary_digest TEXT NOT NULL,
    metadata JSONB NOT NULL,
    installed_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp
);

CREATE TABLE provider_installation_authorizations (
    artifact_id UUID PRIMARY KEY REFERENCES provider_installations (
        artifact_id
    ) DEFERRABLE INITIALLY DEFERRED,
    provider_id TEXT NOT NULL,
    platform TEXT NOT NULL CHECK (platform IN ('linux/amd64', 'linux/arm64')),
    index_digest TEXT NOT NULL CHECK (index_digest ~ '^sha256:[0-9a-f]{64}$'),
    manifest_digest TEXT NOT NULL CHECK (
        manifest_digest ~ '^sha256:[0-9a-f]{64}$'
    ),
    metadata_digest TEXT NOT NULL CHECK (
        metadata_digest ~ '^sha256:[0-9a-f]{64}$'
    ),
    binary_digest TEXT NOT NULL CHECK (binary_digest ~ '^sha256:[0-9a-f]{64}$'),
    metadata JSONB NOT NULL,
    verified_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp
);

CREATE FUNCTION retain_provider_installation_authorization() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='DELETE' OR NEW IS DISTINCT FROM OLD THEN
        RAISE EXCEPTION 'provider installation authorization is immutable' USING ERRCODE='55000';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER provider_installation_authorization_immutable
BEFORE UPDATE OR DELETE ON provider_installation_authorizations
FOR EACH ROW EXECUTE FUNCTION retain_provider_installation_authorization();

CREATE TABLE provider_release_decisions (
    artifact_id UUID PRIMARY KEY,
    provider_id TEXT NOT NULL,
    repository_url TEXT NOT NULL,
    version TEXT NOT NULL,
    platform TEXT NOT NULL,
    index_digest TEXT NOT NULL,
    manifest_digest TEXT NOT NULL,
    metadata_digest TEXT NOT NULL,
    binary_digest TEXT NOT NULL,
    authority TEXT NOT NULL CHECK (
        authority IN ('manual', 'automatic', 'retained')
    ),
    publisher TEXT,
    bundle_digest TEXT,
    decided_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    CHECK (authority <> 'automatic' OR publisher IS NOT NULL),
    CHECK ((publisher IS NULL) = (bundle_digest IS NULL))
);

CREATE TRIGGER provider_release_decision_immutable
BEFORE UPDATE OR DELETE ON provider_release_decisions
FOR EACH ROW EXECUTE FUNCTION retain_provider_installation_authorization();

CREATE TABLE provider_activation_history (
    provider_id TEXT NOT NULL,
    generation BIGINT NOT NULL,
    previous_artifact_id UUID REFERENCES provider_installations (artifact_id),
    artifact_id UUID NOT NULL REFERENCES provider_installations (artifact_id),
    selection_kind TEXT NOT NULL CHECK (
        selection_kind IN ('activate', 'rollback', 'operator_recovery')
    ),
    reason TEXT,
    activated_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    PRIMARY KEY (provider_id, generation),
    CHECK (
        selection_kind <> 'operator_recovery'
        OR length(reason) BETWEEN 8 AND 1024
    )
);

CREATE TABLE provider_deployments (
    provider_id TEXT PRIMARY KEY,
    artifact_id UUID NOT NULL REFERENCES provider_installations (artifact_id),
    generation BIGINT NOT NULL DEFAULT 1 CHECK (generation > 0),
    activated_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp
);

CREATE FUNCTION activate_provider_deployment() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
DECLARE
    next_generation BIGINT;
    previous_artifact UUID;
BEGIN
    IF TG_OP = 'UPDATE' AND NEW.artifact_id = OLD.artifact_id THEN
        RETURN NEW;
    END IF;
    SELECT artifact_id INTO previous_artifact FROM provider_deployments
    WHERE provider_id = NEW.provider_id FOR UPDATE;
    IF EXISTS (
        SELECT 1 FROM connection_discoveries discovery
        JOIN connections connection ON connection.id=discovery.connection_id
        WHERE connection.provider_id=NEW.provider_id AND discovery.status IN ('running','cancelling')
    ) THEN RAISE EXCEPTION 'provider source discovery is active' USING ERRCODE='55000'; END IF;
    INSERT INTO provider_installations (
        artifact_id, provider_id, source_id, version, index_digest, binary_digest, metadata
    ) VALUES (
        NEW.artifact_id, NEW.provider_id, NEW.source_id, NEW.version,
        NEW.index_digest, NEW.binary_digest, NEW.metadata
    ) ON CONFLICT (artifact_id) DO NOTHING;
    INSERT INTO provider_deployments (provider_id, artifact_id)
    VALUES (NEW.provider_id, NEW.artifact_id)
    ON CONFLICT (provider_id) DO UPDATE SET
        artifact_id = excluded.artifact_id,
        generation = provider_deployments.generation + 1,
        activated_at = CURRENT_TIMESTAMP
    RETURNING generation INTO next_generation;
    INSERT INTO provider_activation_history(provider_id,generation,previous_artifact_id,artifact_id,selection_kind,reason)
    VALUES(NEW.provider_id,next_generation,previous_artifact,NEW.artifact_id,NEW.selection_kind,NEW.selection_reason);
    INSERT INTO connection_discoveries (connection_id,id,status)
    SELECT connection.id,gen_random_uuid(),'queued'
    FROM connections connection
    WHERE connection.provider_id=NEW.provider_id AND connection.status='ready'
    ON CONFLICT (connection_id) DO UPDATE SET
        id=EXCLUDED.id,status='queued',cancel_requested=FALSE,error=NULL,
        created_at=EXCLUDED.created_at,started_at=NULL,finished_at=NULL,request_id=NULL
    WHERE connection_discoveries.terminal;
    RETURN NEW;
END
$$;

CREATE TRIGGER provider_deployment_activation
BEFORE INSERT OR UPDATE OF artifact_id ON providers
FOR EACH ROW EXECUTE FUNCTION activate_provider_deployment();

CREATE TABLE connections (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES app_users (id) ON DELETE CASCADE,
    provider_id TEXT NOT NULL CHECK (provider_id <> ''),
    display_name TEXT NOT NULL CHECK (display_name <> ''),
    artwork JSONB NOT NULL DEFAULT '[]'::JSONB,
    status TEXT NOT NULL CHECK (
        status IN ('pending', 'ready', 'unavailable', 'disabled')
    ),
    execution_revision BIGINT NOT NULL DEFAULT 1 CHECK (execution_revision > 0),
    secret_revision BIGINT NOT NULL DEFAULT 0 CHECK (secret_revision >= 0),
    callback_key UUID NOT NULL DEFAULT gen_random_uuid() UNIQUE,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX connections_user ON connections (user_id);

CREATE FUNCTION rotate_callback_key() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.execution_revision IS DISTINCT FROM OLD.execution_revision THEN
        NEW.callback_key := gen_random_uuid();
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER connections_rotate_callback_key
BEFORE UPDATE OF execution_revision ON connections
FOR EACH ROW EXECUTE FUNCTION rotate_callback_key();

CREATE FUNCTION guard_connection_owner()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.user_id IS DISTINCT FROM OLD.user_id THEN
        RAISE EXCEPTION 'Connections cannot be moved between users' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER connection_owner_immutable
BEFORE UPDATE OF user_id ON connections
FOR EACH ROW EXECUTE FUNCTION guard_connection_owner();

CREATE TABLE connection_settings (
    connection_id UUID NOT NULL REFERENCES connections (id) ON DELETE CASCADE,
    setting_key TEXT NOT NULL CHECK (setting_key <> ''),
    value JSONB NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (connection_id, setting_key)
);

CREATE TABLE encrypted_secrets (
    id UUID PRIMARY KEY,
    nonce BYTEA NOT NULL CHECK (octet_length(nonce) = 24),
    ciphertext BYTEA NOT NULL CHECK (octet_length(ciphertext) > 0),
    encryption_version INTEGER NOT NULL DEFAULT 1 CHECK (
        encryption_version > 0
    ),
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL
);

CREATE TABLE connection_secret_bindings (
    connection_id UUID NOT NULL REFERENCES connections (id) ON DELETE CASCADE,
    setting_key TEXT NOT NULL CHECK (setting_key <> ''),
    secret_id UUID NOT NULL
    REFERENCES encrypted_secrets (id) ON DELETE RESTRICT,
    updated_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (connection_id, setting_key)
);

CREATE INDEX connection_secret_bindings_secret_idx
ON connection_secret_bindings (secret_id);

CREATE TABLE authentication_sessions (
    id UUID PRIMARY KEY,
    connection_id UUID NOT NULL REFERENCES connections (id) ON DELETE CASCADE,
    provider_authentication_id TEXT NOT NULL CHECK (
        provider_authentication_id <> ''
    ),
    method TEXT NOT NULL CHECK (method <> ''),
    status TEXT NOT NULL CHECK (
        status IN (
            'waiting',
            'input_required',
            'completed',
            'cancelled',
            'expired',
            'unsupported'
        )
    ),
    expires_at TIMESTAMPTZ NOT NULL,
    created_at TIMESTAMPTZ NOT NULL,
    updated_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX authentication_sessions_active_idx
ON authentication_sessions (connection_id, status, updated_at DESC)
WHERE status IN ('waiting', 'input_required');

CREATE TABLE accounts (
    id UUID PRIMARY KEY,
    connection_id UUID NOT NULL REFERENCES connections (id) ON DELETE CASCADE,
    provider_key_namespace TEXT NOT NULL CHECK (provider_key_namespace <> ''),
    provider_key_value TEXT NOT NULL CHECK (
        provider_key_value <> ''
    ),
    display_name TEXT NOT NULL CHECK (display_name <> ''),
    first_seen_at TIMESTAMPTZ NOT NULL,
    last_seen_at TIMESTAMPTZ NOT NULL,
    removed_at TIMESTAMPTZ,
    UNIQUE (connection_id, provider_key_namespace, provider_key_value),
    UNIQUE (id, connection_id)
);

CREATE FUNCTION guard_account_owner()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE
    owner_id UUID;
    provider_identity TEXT;
BEGIN
    SELECT user_id, provider_id INTO owner_id, provider_identity
    FROM connections WHERE id = NEW.connection_id;
    PERFORM pg_advisory_xact_lock(hashtextextended(
        jsonb_build_array(provider_identity, NEW.provider_key_namespace, NEW.provider_key_value)::text, 194
    ));
    IF EXISTS (
        SELECT 1 FROM accounts a JOIN connections c ON c.id = a.connection_id
        WHERE a.provider_key_namespace = NEW.provider_key_namespace
            AND a.provider_key_value = NEW.provider_key_value
            AND c.provider_id = provider_identity AND c.user_id <> owner_id
    ) THEN
        RAISE EXCEPTION 'This account is already connected by another user'
            USING ERRCODE='23505', CONSTRAINT='account_owner';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER account_owner BEFORE INSERT OR UPDATE OF connection_id,
provider_key_namespace,
provider_key_value ON accounts
FOR EACH ROW EXECUTE FUNCTION guard_account_owner();

CREATE TABLE sources (
    id UUID PRIMARY KEY,
    connection_id UUID NOT NULL REFERENCES connections (id) ON DELETE CASCADE,
    account_id UUID NOT NULL,
    provider_key_namespace TEXT NOT NULL CHECK (provider_key_namespace <> ''),
    provider_key_value TEXT NOT NULL CHECK (
        provider_key_value <> ''
    ),
    display_name TEXT NOT NULL CHECK (display_name <> ''),
    artwork JSONB NOT NULL DEFAULT '[]'::JSONB,
    kind_namespace TEXT NOT NULL CHECK (kind_namespace <> ''),
    kind_name TEXT NOT NULL CHECK (kind_name <> ''),
    availability TEXT NOT NULL CHECK (
        availability IN ('available', 'unavailable', 'removed')
    ),
    included BOOLEAN NOT NULL DEFAULT FALSE,
    preferred_identifiers TEXT [] NOT NULL DEFAULT '{}',
    ignored_identifiers TEXT [] NOT NULL DEFAULT '{}',
    capabilities JSONB NOT NULL,
    capability_revision BIGINT NOT NULL DEFAULT 1 CHECK (
        capability_revision > 0
    ),
    first_seen_at TIMESTAMPTZ NOT NULL,
    last_seen_at TIMESTAMPTZ NOT NULL,
    removed_at TIMESTAMPTZ,
    FOREIGN KEY (account_id, connection_id)
    REFERENCES accounts (id, connection_id) ON DELETE CASCADE,
    UNIQUE (
        connection_id, account_id, provider_key_namespace, provider_key_value
    ),
    UNIQUE (id, connection_id)
);

CREATE INDEX sources_account_idx ON sources (account_id, availability);

CREATE FUNCTION guard_source_connection()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.connection_id IS DISTINCT FROM OLD.connection_id THEN
        RAISE EXCEPTION 'Sources cannot be moved between connections' USING ERRCODE='23514';
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER source_connection_immutable
BEFORE UPDATE OF connection_id ON sources
FOR EACH ROW EXECUTE FUNCTION guard_source_connection();

CREATE TABLE connection_discoveries (
    connection_id UUID PRIMARY KEY REFERENCES connections (
        id
    ) ON DELETE CASCADE,
    id UUID NOT NULL UNIQUE,
    status TEXT NOT NULL CHECK (
        status IN (
            'queued',
            'running',
            'cancelling',
            'succeeded',
            'failed',
            'cancelled'
        )
    ),
    terminal BOOLEAN GENERATED ALWAYS AS (
        status IN ('succeeded', 'failed', 'cancelled')
    ) STORED,
    cancel_requested BOOLEAN NOT NULL DEFAULT FALSE,
    error TEXT,
    request_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    started_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ,
    CHECK (
        (status IN ('succeeded', 'failed', 'cancelled'))
        = (finished_at IS NOT NULL)
    ),
    CHECK (status <> 'failed' OR error IS NOT NULL)
);

CREATE INDEX connection_discoveries_queued ON connection_discoveries (
    created_at, id
) WHERE status
= 'queued';

CREATE TABLE mapping_sources (
    id TEXT PRIMARY KEY CHECK (id <> ''),
    kind TEXT NOT NULL CHECK (kind IN ('local', 'git')),
    priority BIGINT NOT NULL DEFAULT 0 UNIQUE DEFERRABLE CHECK (priority >= 0),
    display_name TEXT NOT NULL CHECK (display_name <> ''),
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    url TEXT CHECK (url <> ''),
    branch TEXT CHECK (branch <> ''),
    check_interval_minutes INTEGER CHECK (
        check_interval_minutes BETWEEN 1 AND 10080
    ),
    instance TEXT,
    revision TEXT,
    cached_records BIGINT NOT NULL DEFAULT 0 CHECK (cached_records >= 0),
    generation BIGINT NOT NULL DEFAULT 0 CHECK (generation >= 0),
    last_checked_at TIMESTAMPTZ,
    check_started_at TIMESTAMPTZ,
    last_successful_check_at TIMESTAMPTZ,
    last_updated_at TIMESTAMPTZ,
    next_check_at TIMESTAMPTZ,
    consecutive_failures INTEGER NOT NULL DEFAULT 0 CHECK (
        consecutive_failures >= 0
    ),
    last_error TEXT,
    CHECK ((id = 'local') = (kind = 'local')),
    CHECK (
        (kind = 'local') = (url IS NULL)
        AND (kind = 'local') = (branch IS NULL)
        AND (kind = 'local') = (check_interval_minutes IS NULL)
        AND (kind = 'git' OR instance IS NULL)
    )
);

INSERT INTO mapping_sources (id, display_name, kind)
VALUES ('local', 'Local', 'local');

INSERT INTO mapping_sources (
    id, display_name, kind, priority, url, branch, check_interval_minutes,
    next_check_at
)
VALUES
(
    gen_random_uuid()::TEXT, 'Trakkin video mappings', 'git', 1,
    'https://github.com/trakkin/trakkin-mappings-video.git',
    'v1', 360, current_timestamp
),
(
    gen_random_uuid()::TEXT, 'Trakkin print mappings', 'git', 2,
    'https://github.com/trakkin/trakkin-mappings-print.git',
    'v1', 360, current_timestamp
);

CREATE INDEX mapping_sources_due_idx
ON mapping_sources (next_check_at) WHERE enabled AND kind = 'git';

CREATE FUNCTION mapping_partition(parent TEXT, source TEXT) RETURNS TEXT
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
SELECT parent || '_' || md5(source)
$$;

CREATE TABLE mapping_origins (
    source_id TEXT NOT NULL REFERENCES mapping_sources (id) ON DELETE CASCADE,
    claim_id TEXT NOT NULL,
    record_revision TEXT NOT NULL,
    canonical_statement TEXT NOT NULL,
    canonical_record TEXT NOT NULL,
    operator TEXT NOT NULL,
    metadata TEXT [] NOT NULL,
    semantic_revision TEXT NOT NULL,
    rejected BOOLEAN NOT NULL,
    blocked BOOLEAN NOT NULL,
    displaced_record TEXT,
    PRIMARY KEY (source_id, claim_id),
    CHECK (NOT blocked OR (rejected AND source_id = 'local')),
    CHECK (blocked OR displaced_record IS NULL)
) PARTITION BY LIST (source_id);

CREATE INDEX mapping_origins_claim_idx ON mapping_origins (claim_id, source_id);

CREATE INDEX mapping_origins_search_idx ON mapping_origins
USING gin (canonical_record gin_trgm_ops);

CREATE TABLE mapping_invalidations (
    claim_id TEXT PRIMARY KEY
);

CREATE FUNCTION invalidate_mapping_source() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO mapping_invalidations (claim_id)
    SELECT claim_id FROM mapping_origins WHERE source_id = NEW.id
    ON CONFLICT DO NOTHING;
    RETURN NEW;
END
$$;

CREATE TRIGGER mapping_source_policy_changed
AFTER UPDATE OF priority, enabled ON mapping_sources
FOR EACH ROW WHEN (
    old.priority <> new.priority OR old.enabled <> new.enabled
)
EXECUTE FUNCTION invalidate_mapping_source();

CREATE TABLE mapping_evaluation (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    revision TEXT NOT NULL CHECK (revision ~ '^[0-9a-f]{64}$'),
    evaluator INTEGER NOT NULL
);

CREATE FUNCTION mapping_reference_hash(reference TEXT) RETURNS BYTEA
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
SELECT sha256(convert_to(reference, 'UTF8'))
$$;

CREATE TABLE mapping_endpoints (
    source_id TEXT NOT NULL,
    claim_id TEXT NOT NULL,
    reference TEXT NOT NULL,
    reference_hash BYTEA GENERATED ALWAYS AS (
        mapping_reference_hash(reference)
    ) STORED,
    PRIMARY KEY (reference_hash, source_id, claim_id),
    FOREIGN KEY (source_id, claim_id) REFERENCES mapping_origins (
        source_id, claim_id
    ) ON DELETE CASCADE
) PARTITION BY LIST (source_id);

DO $$
DECLARE
    parent TEXT;
BEGIN
    FOREACH parent IN ARRAY ARRAY['mapping_origins', 'mapping_endpoints'] LOOP
        EXECUTE format(
            'CREATE TABLE %I PARTITION OF %I FOR VALUES IN (%L)',
            mapping_partition(parent, 'local'), parent, 'local'
        );
    END LOOP;
END
$$;

CREATE FUNCTION stage_mapping_partitions(source TEXT) RETURNS TEXT []
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE
    parent TEXT;
    staged TEXT [] := '{}';
BEGIN
    FOREACH parent IN ARRAY ARRAY['mapping_origins', 'mapping_endpoints'] LOOP
        EXECUTE format(
            'CREATE TABLE %I (LIKE %I INCLUDING DEFAULTS INCLUDING CONSTRAINTS
             INCLUDING GENERATED, CHECK (source_id = %L))',
            mapping_partition(parent, source), parent, source
        );
        EXECUTE format(
            'GRANT SELECT, INSERT ON %I TO %I',
            mapping_partition(parent, source), session_user
        );
        staged := staged || mapping_partition(parent, source);
    END LOOP;
    RETURN staged;
END
$$;

CREATE FUNCTION attach_mapping_partitions(source TEXT) RETURNS VOID
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE
    parent TEXT;
    staged TEXT;
    definition TEXT;
    loaded BIGINT;
BEGIN
    PERFORM set_config('maintenance_work_mem', '256MB', true);
    FOREACH parent IN ARRAY ARRAY['mapping_origins', 'mapping_endpoints'] LOOP
        staged := mapping_partition(parent, source);
        FOR definition IN
            SELECT pg_get_constraintdef(oid) FROM pg_constraint
            WHERE conrelid = parent::REGCLASS AND contype IN ('p', 'u')
        LOOP
            EXECUTE format('ALTER TABLE %I ADD %s', staged, definition);
        END LOOP;
        FOR definition IN
            SELECT regexp_replace(
                pg_get_indexdef(entry.indexrelid),
                '^CREATE (UNIQUE )?INDEX \S+ ON ONLY \S+',
                'CREATE \1INDEX ON ' || quote_ident(staged)
            )
            FROM pg_index AS entry
            WHERE entry.indrelid = parent::REGCLASS AND NOT EXISTS (
                SELECT 1 FROM pg_constraint
                WHERE pg_constraint.conindid = entry.indexrelid
            )
        LOOP
            EXECUTE definition;
        END LOOP;
        EXECUTE format('ANALYZE %I', staged);
    END LOOP;
    EXECUTE format(
        'SELECT count(*) FROM %I', mapping_partition('mapping_origins', source)
    ) INTO loaded;
    UPDATE mapping_sources SET cached_records = cached_records + loaded
    WHERE id = source;
    EXECUTE format(
        'INSERT INTO mapping_semantic_dirty (prefix)
         SELECT DISTINCT substring(claim_id FROM 4 FOR 3) FROM %I
         ON CONFLICT DO NOTHING',
        mapping_partition('mapping_origins', source)
    );
    FOREACH parent IN ARRAY ARRAY['mapping_origins', 'mapping_endpoints'] LOOP
        EXECUTE format(
            'ALTER TABLE %I ATTACH PARTITION %I FOR VALUES IN (%L)',
            parent, mapping_partition(parent, source), source
        );
    END LOOP;
END
$$;

CREATE FUNCTION drop_mapping_partitions(source TEXT) RETURNS VOID
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE
    parent TEXT;
BEGIN
    IF to_regclass(mapping_partition('mapping_origins', source)) IS NOT NULL THEN
        INSERT INTO mapping_invalidations (claim_id)
        SELECT claim_id FROM mapping_origins WHERE source_id = source
        ON CONFLICT DO NOTHING;
        UPDATE mapping_sources SET cached_records = 0 WHERE id = source;
        EXECUTE format(
            'INSERT INTO mapping_semantic_dirty (prefix)
             SELECT DISTINCT substring(claim_id FROM 4 FOR 3) FROM %I
             ON CONFLICT DO NOTHING',
            mapping_partition('mapping_origins', source)
        );
    END IF;
    FOREACH parent IN ARRAY ARRAY['mapping_endpoints', 'mapping_origins'] LOOP
        IF to_regclass(mapping_partition(parent, source)) IS NOT NULL THEN
            EXECUTE format(
                'ALTER TABLE %I DETACH PARTITION %I',
                parent, mapping_partition(parent, source)
            );
            EXECUTE format('DROP TABLE %I', mapping_partition(parent, source));
        END IF;
    END LOOP;
END
$$;

CREATE TABLE mapping_claims (
    claim_id TEXT PRIMARY KEY,
    source_id TEXT NOT NULL,
    rejected BOOLEAN NOT NULL
);
CREATE INDEX mapping_claims_source_idx ON mapping_claims (source_id, claim_id);
CREATE TABLE mapping_statistics (
    singleton BOOLEAN PRIMARY KEY DEFAULT TRUE CHECK (singleton),
    records BIGINT NOT NULL DEFAULT 0 CHECK (records >= 0),
    rejected BIGINT NOT NULL DEFAULT 0 CHECK (
        rejected >= 0 AND rejected <= records
    )
);
INSERT INTO mapping_statistics (singleton) VALUES (TRUE);

CREATE FUNCTION count_mapping_claims()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE added BIGINT := 0; excluded_added BIGINT := 0;
BEGIN
    IF TG_OP IN ('INSERT', 'UPDATE') THEN
        SELECT count(*), count(*) FILTER (WHERE rejected) INTO added, excluded_added FROM incoming;
    END IF;
    IF TG_OP IN ('DELETE', 'UPDATE') THEN
        SELECT added - count(*), excluded_added - count(*) FILTER (WHERE rejected)
        INTO added, excluded_added FROM outgoing;
    END IF;
    IF added <> 0 OR excluded_added <> 0 THEN
        UPDATE mapping_statistics SET records = records + added, rejected = rejected + excluded_added WHERE singleton;
    END IF;
    RETURN NULL;
END
$$;
CREATE TRIGGER mapping_claims_insert_count AFTER INSERT ON mapping_claims
REFERENCING NEW TABLE AS incoming
FOR EACH STATEMENT EXECUTE FUNCTION count_mapping_claims();
CREATE TRIGGER mapping_claims_update_count AFTER UPDATE ON mapping_claims
REFERENCING NEW TABLE AS incoming OLD TABLE AS outgoing
FOR EACH STATEMENT EXECUTE FUNCTION count_mapping_claims();
CREATE TRIGGER mapping_claims_delete_count AFTER DELETE ON mapping_claims
REFERENCING OLD TABLE AS outgoing
FOR EACH STATEMENT EXECUTE FUNCTION count_mapping_claims();

CREATE FUNCTION count_mapping_origins()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'INSERT' THEN
        UPDATE mapping_sources source SET cached_records = source.cached_records + changed.amount
        FROM (SELECT source_id, count(*) AS amount FROM incoming GROUP BY source_id) changed
        WHERE source.id = changed.source_id;
    ELSE
        UPDATE mapping_sources source SET cached_records = source.cached_records - changed.amount
        FROM (SELECT source_id, count(*) AS amount FROM outgoing GROUP BY source_id) changed
        WHERE source.id = changed.source_id;
    END IF;
    RETURN NULL;
END
$$;
CREATE TRIGGER mapping_origins_insert_count AFTER INSERT ON mapping_origins
REFERENCING NEW TABLE AS incoming
FOR EACH STATEMENT EXECUTE FUNCTION count_mapping_origins();
CREATE TRIGGER mapping_origins_delete_count AFTER DELETE ON mapping_origins
REFERENCING OLD TABLE AS outgoing
FOR EACH STATEMENT EXECUTE FUNCTION count_mapping_origins();
CREATE INDEX mapping_endpoints_claim_idx ON mapping_endpoints (
    claim_id, source_id, reference_hash
);
CREATE INDEX mapping_origins_statement_idx ON mapping_origins (
    mapping_reference_hash(canonical_statement)
);
CREATE INDEX mapping_origins_operator_idx ON mapping_origins (
    operator, claim_id, source_id
);

CREATE TABLE mapping_semantic_buckets (
    prefix TEXT PRIMARY KEY, revision TEXT NOT NULL
);
CREATE TABLE mapping_semantic_dirty (prefix TEXT PRIMARY KEY);
CREATE FUNCTION mark_mapping_semantics()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'UPDATE' THEN
        INSERT INTO mapping_semantic_dirty(prefix)
        SELECT DISTINCT substring(COALESCE(current.claim_id,previous.claim_id) from 4 for 3)
        FROM incoming current FULL JOIN outgoing previous USING(source_id,claim_id)
        WHERE (current.semantic_revision,current.rejected)
            IS DISTINCT FROM (previous.semantic_revision,previous.rejected)
        ON CONFLICT DO NOTHING;
    ELSIF TG_OP = 'INSERT' THEN
        INSERT INTO mapping_semantic_dirty(prefix)
        SELECT DISTINCT substring(claim_id from 4 for 3) FROM incoming
        ON CONFLICT DO NOTHING;
    ELSE
        INSERT INTO mapping_semantic_dirty(prefix)
        SELECT DISTINCT substring(claim_id from 4 for 3) FROM outgoing
        ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END
$$;
CREATE TRIGGER mapping_origin_meaning_insert AFTER INSERT ON mapping_origins
REFERENCING NEW TABLE AS incoming
FOR EACH STATEMENT EXECUTE FUNCTION mark_mapping_semantics();
CREATE TRIGGER mapping_origin_meaning_update AFTER UPDATE ON mapping_origins
REFERENCING NEW TABLE AS incoming OLD TABLE AS outgoing
FOR EACH STATEMENT EXECUTE FUNCTION mark_mapping_semantics();
CREATE TRIGGER mapping_origin_meaning_delete AFTER DELETE ON mapping_origins
REFERENCING OLD TABLE AS outgoing
FOR EACH STATEMENT EXECUTE FUNCTION mark_mapping_semantics();

CREATE TABLE notifications (
    id TEXT PRIMARY KEY,
    user_id UUID REFERENCES app_users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    severity TEXT NOT NULL CHECK (severity IN ('info', 'warning', 'error')),
    title TEXT NOT NULL,
    message TEXT NOT NULL,
    href TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    read_at TIMESTAMPTZ,
    dismissed_at TIMESTAMPTZ,
    resolved_at TIMESTAMPTZ
);
CREATE INDEX notifications_user ON notifications (
    user_id, updated_at DESC
);

CREATE TABLE catalog_scans (
    id UUID PRIMARY KEY,
    source_id UUID NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    revision BIGINT GENERATED ALWAYS AS IDENTITY,
    status TEXT NOT NULL CHECK (
        status IN ('queued', 'running', 'complete', 'partial', 'failed')
    ),
    item_count INTEGER NOT NULL DEFAULT 0,
    confirmations_pending BOOLEAN NOT NULL DEFAULT FALSE,
    history_error TEXT,
    requested_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    started_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ,
    error TEXT
);
CREATE UNIQUE INDEX catalog_one_active_scan ON catalog_scans (source_id)
WHERE status IN ('queued', 'running');
CREATE INDEX catalog_scan_history ON catalog_scans (source_id, revision DESC);

CREATE TYPE catalog_attribute AS (
    selector TEXT,
    label TEXT,
    content TEXT,
    amount NUMERIC
);

CREATE TYPE catalog_artwork AS (
    namespace TEXT,
    key TEXT,
    kind TEXT
);

CREATE TABLE catalog_items (
    source_id UUID NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    item_key TEXT NOT NULL,
    parent_key TEXT,
    sort_order BIGINT [] NOT NULL,
    title TEXT NOT NULL,
    item_references TEXT [] NOT NULL,
    address_roots TEXT [] NOT NULL,
    valid_from BIGINT NOT NULL DEFAULT 0,
    version_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    version_artifact UUID,
    version_write UUID,
    version_scan UUID,
    changed_revision BIGINT NOT NULL CHECK (changed_revision >= 0),
    document JSONB NOT NULL,
    attributes CATALOG_ATTRIBUTE [] NOT NULL,
    artwork CATALOG_ARTWORK [] NOT NULL,
    status TEXT,
    completed BOOLEAN,
    completions BIGINT,
    rating NUMERIC,
    started TEXT,
    finished TEXT,
    tracked BOOLEAN NOT NULL,
    removed_at TIMESTAMPTZ,
    PRIMARY KEY (source_id, item_key),
    CHECK (parent_key IS DISTINCT FROM item_key)
);
CREATE INDEX catalog_items_browse ON catalog_items (
    source_id, parent_key, sort_order, item_key
) WHERE tracked AND removed_at IS NULL;
CREATE INDEX catalog_items_reference ON catalog_items USING gin (
    item_references
);
CREATE INDEX catalog_items_changes ON catalog_items (
    source_id, changed_revision
) WHERE removed_at IS NULL;
CREATE INDEX catalog_items_roots ON catalog_items USING gin (
    address_roots
) WHERE removed_at IS NULL;
CREATE INDEX catalog_items_title ON catalog_items USING gin (
    title gin_trgm_ops
);

CREATE TABLE catalog_sightings (
    source_id UUID NOT NULL,
    item_key TEXT NOT NULL,
    scan_id UUID REFERENCES catalog_scans (id) ON DELETE SET NULL,
    observed_at TIMESTAMPTZ NOT NULL,
    PRIMARY KEY (source_id, item_key),
    FOREIGN KEY (source_id, item_key)
    REFERENCES catalog_items (source_id, item_key) ON DELETE CASCADE
) WITH (fillfactor = 80);

CREATE TABLE catalog_source_updates (
    source_id UUID PRIMARY KEY REFERENCES sources (id) ON DELETE CASCADE,
    revision BIGINT NOT NULL DEFAULT 0,
    addresses BIGINT NOT NULL DEFAULT 0,
    restore_pending BOOLEAN NOT NULL DEFAULT FALSE,
    profile JSONB,
    profile_fingerprint TEXT
);

CREATE FUNCTION initialize_catalog_revision() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO catalog_source_updates (source_id) VALUES (NEW.id);
    RETURN NEW;
END;
$$;

CREATE TRIGGER catalog_revision_created AFTER INSERT ON sources
FOR EACH ROW EXECUTE FUNCTION initialize_catalog_revision();

CREATE TABLE sync_policies (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES app_users (id) ON DELETE CASCADE,
    revision BIGINT NOT NULL DEFAULT 1 CHECK (revision > 0),
    name TEXT NOT NULL,
    enabled BOOLEAN NOT NULL,
    review BOOLEAN NOT NULL,
    schedule JSONB NOT NULL,
    request JSONB NOT NULL,
    next_run_at TIMESTAMPTZ,
    pending_at TIMESTAMPTZ,
    pending_review BOOLEAN NOT NULL DEFAULT FALSE,
    pending_trigger TEXT CHECK (
        pending_trigger IN ('source_change', 'mapping_update', 'policy_save')
    ),
    mapping_revision TEXT
);
CREATE INDEX sync_policy_schedule ON sync_policies (next_run_at) WHERE enabled;

CREATE TABLE sync_policy_sources (
    policy_id UUID NOT NULL REFERENCES sync_policies (id) ON DELETE CASCADE,
    source_id UUID NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('source', 'destination')),
    position INTEGER NOT NULL,
    approved_profile TEXT,
    removal_baseline BIGINT NOT NULL DEFAULT 0,
    input_revision BIGINT NOT NULL DEFAULT 0 CHECK (input_revision >= 0),
    requested BIGINT NOT NULL DEFAULT 0,
    verified BIGINT NOT NULL DEFAULT 0 CHECK (verified >= 0),
    retry_at TIMESTAMPTZ,
    CHECK (verified <= requested),
    PRIMARY KEY (policy_id, source_id),
    UNIQUE (policy_id, role, position)
);
CREATE INDEX sync_policies_by_source ON sync_policy_sources (source_id, role);

CREATE TABLE sync_runs (
    id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES app_users (id) ON DELETE CASCADE,
    policy_id UUID REFERENCES sync_policies (id) ON DELETE SET NULL,
    policy_revision BIGINT,
    name TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN (
        'queued', 'planning', 'previewed', 'awaiting_review', 'applying',
        'completed', 'failed', 'cancelled'
    )),
    trigger TEXT NOT NULL DEFAULT 'manual' CHECK (trigger IN (
        'manual',
        'schedule',
        'source_change',
        'mapping_update',
        'policy_save',
        'edit', 'recovery'
    )),
    plan_mode TEXT CHECK (plan_mode IN ('preview', 'review', 'apply')),
    planning_lease UUID,
    planning_until TIMESTAMPTZ,
    content_evidence JSONB,
    review_token UUID NOT NULL DEFAULT gen_random_uuid(),
    recovery JSONB,
    CHECK ((trigger = 'recovery') = (recovery IS NOT NULL)),
    rules JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    CHECK (
        (status NOT IN ('queued', 'planning') OR plan_mode IS NOT NULL)
        AND ((planning_lease IS NULL) = (planning_until IS NULL))
        AND ((status = 'planning') = (planning_lease IS NOT NULL))
    )
);
CREATE INDEX sync_run_history ON sync_runs (
    user_id, created_at DESC, id DESC
);
CREATE INDEX sync_runs_by_policy ON sync_runs (
    user_id, policy_id, created_at DESC, id DESC
);
CREATE UNIQUE INDEX sync_one_active_run ON sync_runs (policy_id)
WHERE status IN ('queued', 'planning', 'applying', 'awaiting_review');
CREATE INDEX sync_planning_queue ON sync_runs (created_at, id)
WHERE status IN ('queued', 'planning');

CREATE TABLE sync_run_destinations (
    run_id UUID NOT NULL REFERENCES sync_runs (id) ON DELETE CASCADE,
    source_id UUID NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    generation BIGINT NOT NULL CHECK (generation > 0),
    PRIMARY KEY (run_id, source_id)
);

CREATE FUNCTION request_sync_work() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    UPDATE sync_policy_sources SET requested = requested + 1, retry_at = NEW.pending_at
    WHERE policy_id = NEW.id AND role = 'destination';
    RETURN NEW;
END;
$$;

CREATE TRIGGER request_sync_work AFTER UPDATE OF pending_at ON sync_policies
FOR EACH ROW WHEN (
    new.pending_at IS NOT NULL
    AND old.pending_at IS DISTINCT FROM new.pending_at
)
EXECUTE FUNCTION request_sync_work();

CREATE TABLE sync_finding_groups (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    run_id UUID NOT NULL REFERENCES sync_runs (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    source_id UUID,
    count BIGINT NOT NULL CHECK (count > 0)
);
CREATE INDEX sync_finding_groups_by_run ON sync_finding_groups (run_id, id);

CREATE TABLE sync_finding_items (
    group_id UUID NOT NULL REFERENCES sync_finding_groups (
        id
    ) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    title TEXT,
    item_key TEXT,
    reference TEXT,
    detail TEXT,
    PRIMARY KEY (group_id, position)
);

CREATE VIEW sync_catalogs AS
SELECT
    s.id, s.connection_id, s.removed_at,
    encode(sha256(convert_to(jsonb_build_array(
        a.provider_key_namespace, a.provider_key_value,
        s.provider_key_namespace, s.provider_key_value
    )::TEXT, 'UTF8')), 'hex') AS catalog
FROM sources AS s
INNER JOIN accounts AS a ON s.account_id = a.id;

CREATE TABLE sync_writes (
    id UUID PRIMARY KEY,
    run_id UUID NOT NULL REFERENCES sync_runs (id) ON DELETE CASCADE,
    source_id UUID NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    item_key TEXT NOT NULL,
    title TEXT NOT NULL,
    impact TEXT [] NOT NULL,
    document JSONB NOT NULL,
    candidate_digest BYTEA CHECK (octet_length(candidate_digest) = 32),
    attempts INTEGER NOT NULL DEFAULT 0 CHECK (attempts >= 0),
    preflight_failures INTEGER NOT NULL DEFAULT 0 CHECK (
        preflight_failures >= 0
    ),
    rate_limited BOOLEAN NOT NULL DEFAULT FALSE,
    resolution TEXT,
    acknowledged_at TIMESTAMPTZ,
    next_attempt_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp,
    delivery_lease UUID,
    dispatch_catalog TEXT,
    before_revision BIGINT,
    after_revision BIGINT,
    outcome TEXT CHECK (
        outcome IN ('changed', 'unchanged', 'observed', 'unknown', 'rejected')
    ),
    effect_receipts JSONB NOT NULL,
    status TEXT NOT NULL CHECK (status IN (
        'review',
        'queued',
        'dispatching',
        'reading_back',
        'applied',
        'failed',
        'uncertain',
        'skipped',
        'blocked',
        'cancelled'
    )),
    error TEXT,
    UNIQUE (run_id, source_id, id)
);
CREATE INDEX sync_writes_queue ON sync_writes (status, run_id, id);
CREATE INDEX sync_writes_by_run ON sync_writes (run_id, id);
CREATE INDEX sync_source_write_queue ON sync_writes (source_id, run_id, id)
WHERE status IN ('queued', 'dispatching', 'reading_back');
CREATE INDEX sync_unconfirmed_item ON sync_writes (
    dispatch_catalog, item_key
)
WHERE status IN ('uncertain', 'dispatching', 'reading_back') AND attempts > 0;

CREATE VIEW recovery_catalogs AS
SELECT DISTINCT w.run_id, s.catalog
FROM sync_runs r JOIN sync_writes w ON w.run_id = r.id
JOIN sync_catalogs s ON s.id = w.source_id
WHERE r.trigger = 'recovery' AND (
    (r.status = 'applying' AND w.status = 'queued')
    OR w.status IN ('dispatching', 'reading_back')
    OR (w.status = 'uncertain' AND w.acknowledged_at IS NULL)
);

CREATE TABLE sync_deliveries (
    source_id UUID PRIMARY KEY REFERENCES sources (id) ON DELETE CASCADE,
    catalog TEXT NOT NULL UNIQUE,
    lease UUID NOT NULL UNIQUE,
    expires_at TIMESTAMPTZ NOT NULL
);

CREATE INDEX sync_writes_recovery ON sync_writes (
    source_id, item_key, before_revision
)
WHERE before_revision IS NOT NULL;

CREATE TABLE catalog_field_origins (
    source_id UUID NOT NULL,
    item_key TEXT NOT NULL,
    field_key JSONB NOT NULL,
    write_id UUID NOT NULL REFERENCES sync_writes (id) ON DELETE CASCADE,
    PRIMARY KEY (source_id, item_key, field_key),
    FOREIGN KEY (source_id, item_key)
    REFERENCES catalog_items (source_id, item_key) ON DELETE CASCADE
);

CREATE TABLE catalog_item_versions (
    source_id UUID NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    item_key TEXT NOT NULL,
    valid_from BIGINT NOT NULL,
    valid_until BIGINT NOT NULL CHECK (valid_until > valid_from),
    version_at TIMESTAMPTZ NOT NULL,
    superseded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    version_artifact UUID,
    version_write UUID,
    version_scan UUID,
    removed_at TIMESTAMPTZ,
    document JSONB NOT NULL,
    PRIMARY KEY (source_id, item_key, valid_from)
);
CREATE INDEX catalog_versions_expiry ON catalog_item_versions (superseded_at);
CREATE INDEX catalog_versions_revision ON catalog_item_versions (
    source_id, valid_until
);

CREATE VIEW catalog_versions AS
SELECT
    c.user_id, v.source_id, v.item_key, v.valid_from, v.valid_until,
    (extract(EPOCH FROM v.version_at) * 1000)::BIGINT AS observed_at,
    p.version AS provider_version,
    v.version_write AS write_id,
    v.version_scan AS scan_id,
    v.removed_at IS NOT NULL AS retired,
    s.included
    AND s.availability = 'available'
    AND c.status = 'ready' AS available,
    v.document
FROM (
    SELECT
        source_id,
        item_key,
        valid_from,
        valid_until,
        version_at,
        version_artifact,
        version_write, version_scan, removed_at, document
    FROM catalog_item_versions
    UNION ALL
    SELECT
        source_id,
        item_key,
        valid_from,
        NULL AS valid_until,
        version_at,
        version_artifact,
        version_write, version_scan, removed_at, document
    FROM catalog_items
) v
JOIN sources s ON s.id = v.source_id
JOIN connections c ON c.id = s.connection_id
LEFT JOIN provider_installations p ON p.artifact_id = v.version_artifact;

CREATE FUNCTION archive_item_version() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO catalog_item_versions (
        source_id, item_key, valid_from, valid_until, version_at,
        version_artifact, version_write, version_scan, removed_at, document
    ) VALUES (
        OLD.source_id, OLD.item_key, OLD.valid_from, NEW.valid_from, OLD.version_at,
        OLD.version_artifact, OLD.version_write, OLD.version_scan, OLD.removed_at,
        jsonb_set(jsonb_set(OLD.document, '{artwork}', '[]'), '{metadata}', '{}')
    );
    IF NEW.removed_at IS NOT NULL THEN
        NEW.document := jsonb_set(NEW.document, '{state}', 'null');
        DELETE FROM catalog_field_origins
        WHERE source_id = NEW.source_id AND item_key = NEW.item_key;
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER archive_item BEFORE UPDATE OF valid_from ON catalog_items
FOR EACH ROW WHEN (old.valid_from <> new.valid_from)
EXECUTE FUNCTION archive_item_version();

CREATE TABLE catalog_checkpoints (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id UUID NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    revision BIGINT NOT NULL,
    captured_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    artifact_id UUID NOT NULL,
    complete BOOLEAN NOT NULL,
    scan_id UUID UNIQUE,
    run_id UUID,
    UNIQUE (source_id, run_id)
);
CREATE INDEX catalog_checkpoint_history ON catalog_checkpoints (
    source_id, captured_at DESC, id DESC
);
CREATE INDEX catalog_checkpoint_expiry ON catalog_checkpoints (captured_at);

CREATE FUNCTION checkpoint_catalog(
    library UUID, artifact UUID, scan UUID, run UUID
)
RETURNS VOID LANGUAGE sql AS $$
    INSERT INTO catalog_checkpoints (source_id, revision, artifact_id, complete, scan_id, run_id)
    SELECT u.source_id, u.revision, artifact,
        COALESCE((
            SELECT s.status = 'complete' AND (coalesce(s.id = scan, false) OR EXISTS (
                SELECT 1 FROM catalog_checkpoints c WHERE c.scan_id = s.id AND c.artifact_id = artifact
            )) FROM catalog_scans s
            WHERE s.source_id = library AND s.status <> 'queued'
            ORDER BY s.revision DESC LIMIT 1
        ), FALSE) AND NOT u.restore_pending, scan, run
    FROM catalog_source_updates u WHERE u.source_id = library
    ON CONFLICT DO NOTHING
$$;

CREATE FUNCTION checkpoint_provider() RETURNS TRIGGER
LANGUAGE plpgsql AS $$
BEGIN
    PERFORM checkpoint_catalog(s.id, OLD.artifact_id, NULL, NULL)
    FROM sources s JOIN connections c ON c.id = s.connection_id
    WHERE c.provider_id = OLD.provider_id AND s.removed_at IS NULL AND s.included;
    RETURN NEW;
END
$$;

CREATE TRIGGER checkpoint_before_activation
BEFORE UPDATE OF artifact_id ON provider_deployments
FOR EACH ROW WHEN (old.artifact_id <> new.artifact_id)
EXECUTE FUNCTION checkpoint_provider();

CREATE TABLE catalog_locks (
    catalog TEXT NOT NULL,
    item_key TEXT NOT NULL,
    field_key TEXT NOT NULL,
    document JSONB NOT NULL,
    PRIMARY KEY (catalog, item_key, field_key)
);

CREATE TABLE activity (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES app_users (id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    source_id UUID,
    item_key TEXT,
    run_id UUID,
    write_id UUID,
    title TEXT NOT NULL,
    summary TEXT,
    scan_id UUID,
    scan_item_count INTEGER,
    attempt INTEGER,
    details JSONB,
    occurred_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp
);
CREATE INDEX activity_timeline ON activity (user_id, occurred_at DESC, id);

CREATE TABLE catalog_event_cursors (
    source_id UUID PRIMARY KEY REFERENCES sources (id) ON DELETE CASCADE,
    connection_revision BIGINT NOT NULL,
    deployment_generation BIGINT NOT NULL,
    replay_cursor TEXT,
    revision BIGINT NOT NULL,
    completed_through TIMESTAMPTZ,
    cursor TEXT
);

CREATE TABLE catalog_events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    source_id UUID NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    event_key TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('started', 'progressed', 'completed')),
    item_key TEXT,
    occurred_at TIMESTAMPTZ NOT NULL,
    document JSONB NOT NULL,
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    UNIQUE (source_id, event_key)
);
CREATE INDEX catalog_event_history ON catalog_events (
    source_id, item_key, occurred_at DESC, id
);

CREATE TABLE sync_event_dispatches (
    catalog TEXT NOT NULL,
    source_id UUID NOT NULL REFERENCES sources (id) ON DELETE CASCADE,
    item_key TEXT NOT NULL,
    event_key TEXT NOT NULL,
    occurred_at TIMESTAMPTZ NOT NULL,
    native_event_id TEXT,
    write_id UUID NOT NULL,
    PRIMARY KEY (catalog, item_key, event_key)
);
CREATE INDEX sync_event_dispatch_times
ON sync_event_dispatches (source_id, item_key, occurred_at);

CREATE VIEW unattributed_events AS
SELECT e.* FROM catalog_events e
WHERE NOT e.deleted AND NOT EXISTS (
    SELECT 1 FROM sync_event_dispatches d
    WHERE
        d.source_id = e.source_id AND d.item_key = e.item_key
        AND d.native_event_id = e.event_key
);
