-- Durable operator-configured external filter/shadow sidecars and explicit
-- workspace opt-in consent bindings (preserving niu-imj consent + SHA-256
-- configuration_fingerprint requirements). Never stores raw credentials.

CREATE TABLE external_filters (
    id text PRIMARY KEY CHECK (id ~ '^[a-z0-9][a-z0-9_-]{0,63}$'),
    display_name text NOT NULL CHECK (length(btrim(display_name)) BETWEEN 1 AND 120),
    provider_kind text NOT NULL CHECK (provider_kind IN ('openguardrails', 'http_evaluate')),
    endpoint text NOT NULL CHECK (length(btrim(endpoint)) BETWEEN 1 AND 512),
    api_key_env text CHECK (api_key_env IS NULL OR (length(btrim(api_key_env)) BETWEEN 1 AND 128)),
    default_mode text NOT NULL DEFAULT 'shadow' CHECK (default_mode IN ('shadow', 'filter')),
    failure_mode text NOT NULL DEFAULT 'fail_open' CHECK (failure_mode IN ('fail_open', 'fail_closed')),
    enabled boolean NOT NULL DEFAULT false,
    timeout_ms integer NOT NULL DEFAULT 250 CHECK (timeout_ms BETWEEN 10 AND 30000),
    max_concurrency integer NOT NULL DEFAULT 16 CHECK (max_concurrency BETWEEN 1 AND 128),
    max_request_bytes integer NOT NULL DEFAULT 262144 CHECK (max_request_bytes BETWEEN 1024 AND 4194304),
    max_response_bytes integer NOT NULL DEFAULT 262144 CHECK (max_response_bytes BETWEEN 1024 AND 4194304),
    configuration_fingerprint text NOT NULL CHECK (configuration_fingerprint ~ '^[0-9a-f]{64}$'),
    created_at timestamptz NOT NULL DEFAULT now(),
    updated_at timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE workspace_external_filter_bindings (
    organization_id uuid NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    project_id uuid NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    filter_id text NOT NULL REFERENCES external_filters(id) ON DELETE CASCADE,
    mode text NOT NULL DEFAULT 'shadow' CHECK (mode IN ('shadow', 'filter')),
    configuration_fingerprint text NOT NULL CHECK (configuration_fingerprint ~ '^[0-9a-f]{64}$'),
    consent_to_external_processing boolean NOT NULL DEFAULT false,
    consented_by text NOT NULL CHECK (length(btrim(consented_by)) BETWEEN 1 AND 200),
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (project_id, filter_id)
);

CREATE INDEX idx_workspace_external_filter_bindings_filter
    ON workspace_external_filter_bindings (filter_id);

CREATE TABLE workspace_basic_guardrail_modes (
    project_id uuid PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    organization_id uuid NOT NULL REFERENCES organizations(id) ON DELETE CASCADE,
    mode text NOT NULL DEFAULT 'observe' CHECK (mode IN ('observe', 'redact', 'redact_restore', 'block')),
    updated_at timestamptz NOT NULL DEFAULT now()
);
