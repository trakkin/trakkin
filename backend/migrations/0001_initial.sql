CREATE TABLE connections (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    provider_id TEXT NOT NULL CHECK (provider_id <> ''),
    display_name TEXT NOT NULL CHECK (display_name <> ''),
    created_at TIMESTAMPTZ NOT NULL DEFAULT current_timestamp
);

CREATE TABLE connection_settings (
    connection_id UUID NOT NULL REFERENCES connections (id) ON DELETE CASCADE,
    setting_key TEXT NOT NULL CHECK (setting_key <> ''),
    value TEXT NOT NULL,
    PRIMARY KEY (connection_id, setting_key)
);

CREATE TABLE connection_secrets (
    connection_id UUID NOT NULL REFERENCES connections (id) ON DELETE CASCADE,
    setting_key TEXT NOT NULL CHECK (setting_key <> ''),
    nonce BYTEA NOT NULL CHECK (octet_length(nonce) = 24),
    ciphertext BYTEA NOT NULL CHECK (octet_length(ciphertext) > 0),
    PRIMARY KEY (connection_id, setting_key)
);
