-- Durable per-key model discovery receipts and per-model readiness tracking (J1 / B1 / G1).
-- Strictly separates authenticated empty catalog (`succeeded_empty`, discovered_count = 0)
-- from unqueried, timed out, rate-limited, restricted, unsupported, or incomplete listings
-- (`discovered_count IS NULL`), and never invalidates a verified credential on a listing error.

CREATE TABLE vendor_discovery_receipts (
    vendor_id uuid PRIMARY KEY REFERENCES vendors(id) ON DELETE CASCADE,
    provider_id uuid NOT NULL REFERENCES provider_businesses(id) ON DELETE CASCADE,
    credential_version bigint NOT NULL DEFAULT 1,
    status text NOT NULL DEFAULT 'unknown' CHECK (
        status IN (
            'unknown',
            'running',
            'succeeded_nonempty',
            'succeeded_empty',
            'timeout',
            'rate_limited',
            'region_restricted',
            'credential_rejected',
            'unsupported',
            'incomplete',
            'transient_error'
        )
    ),
    discovered_count integer CHECK (discovered_count IS NULL OR discovered_count >= 0),
    discovered_models jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(discovered_models) = 'array'),
    inventory_scope text CHECK (
        inventory_scope IS NULL OR inventory_scope IN ('credential_filtered', 'instance_reported')
    ),
    error_code text,
    http_status smallint CHECK (http_status IS NULL OR (http_status >= 100 AND http_status <= 599)),
    attempt_count integer NOT NULL DEFAULT 0 CHECK (attempt_count >= 0),
    last_attempt_at timestamptz,
    last_completed_at timestamptz,
    next_check_at timestamptz,
    lease_owner text,
    lease_expires_at timestamptz,
    generation bigint NOT NULL DEFAULT 1,
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    CONSTRAINT vendor_discovery_receipts_count_truth CHECK (
        (status IN ('succeeded_nonempty', 'succeeded_empty') AND discovered_count IS NOT NULL)
        OR (status NOT IN ('succeeded_nonempty', 'succeeded_empty') AND discovered_count IS NULL)
    ),
    CONSTRAINT vendor_discovery_receipts_empty_truth CHECK (
        (status <> 'succeeded_empty' OR discovered_count = 0)
        AND (status <> 'succeeded_nonempty' OR discovered_count > 0)
    )
);

CREATE INDEX idx_vendor_discovery_receipts_provider
    ON vendor_discovery_receipts (provider_id);

CREATE INDEX idx_vendor_discovery_receipts_due
    ON vendor_discovery_receipts (next_check_at)
    WHERE next_check_at IS NOT NULL;

CREATE INDEX idx_vendor_discovery_receipts_lease
    ON vendor_discovery_receipts (lease_expires_at)
    WHERE status = 'running';

CREATE TABLE vendor_model_readiness (
    vendor_id uuid NOT NULL REFERENCES vendors(id) ON DELETE CASCADE,
    provider_id uuid NOT NULL REFERENCES provider_businesses(id) ON DELETE CASCADE,
    upstream_model text NOT NULL CHECK (char_length(upstream_model) BETWEEN 1 AND 200),
    canonical_model_id text NOT NULL CHECK (char_length(canonical_model_id) BETWEEN 1 AND 200),
    route_alias text CHECK (route_alias IS NULL OR char_length(route_alias) BETWEEN 1 AND 200),
    display_name text CHECK (display_name IS NULL OR char_length(display_name) BETWEEN 1 AND 300),
    stage text NOT NULL DEFAULT 'discovered' CHECK (
        stage IN (
            'discovered',
            'checking_pricing',
            'verifying',
            'ready',
            'pricing_required',
            'restricted',
            'mismatch_suspended',
            'verification_failed',
            'paused'
        )
    ),
    credential_version bigint NOT NULL DEFAULT 1,
    observed_model_version text CHECK (observed_model_version IS NULL OR char_length(observed_model_version) BETWEEN 1 AND 200),
    error_code text,
    last_checked_at timestamptz,
    last_verified_at timestamptz,
    next_check_at timestamptz,
    attempt_count integer NOT NULL DEFAULT 0 CHECK (attempt_count >= 0),
    previous_attempts jsonb NOT NULL DEFAULT '[]'::jsonb CHECK (jsonb_typeof(previous_attempts) = 'array'),
    catalog_metadata jsonb NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(catalog_metadata) = 'object'),
    created_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    updated_at timestamptz NOT NULL DEFAULT statement_timestamp(),
    PRIMARY KEY (vendor_id, upstream_model)
);

CREATE INDEX idx_vendor_model_readiness_provider_canonical
    ON vendor_model_readiness (provider_id, canonical_model_id);

CREATE INDEX idx_vendor_model_readiness_canonical
    ON vendor_model_readiness (canonical_model_id);
