-- Stable credential identity, server-keyed deduplication, durable leased
-- onboarding/rotation jobs, per-generation model readiness, live official
-- pricing snapshots, and per-modality token usage breakdown.

CREATE TABLE vendor_credential_metadata (
    vendor_id UUID PRIMARY KEY REFERENCES vendors(id) ON DELETE CASCADE,
    provider_id UUID REFERENCES provider_businesses(id),
    short_label TEXT NOT NULL CHECK (char_length(btrim(short_label)) BETWEEN 1 AND 32),
    key_alias TEXT CHECK (key_alias IS NULL OR char_length(btrim(key_alias)) BETWEEN 1 AND 100),
    key_last4 TEXT CHECK (key_last4 IS NULL OR char_length(key_last4) BETWEEN 1 AND 8),
    same_last4_disambiguator INT NOT NULL DEFAULT 1 CHECK (same_last4_disambiguator >= 1),
    security_domain_key TEXT NOT NULL CHECK (char_length(btrim(security_domain_key)) BETWEEN 1 AND 128),
    adapter TEXT NOT NULL CHECK (char_length(btrim(adapter)) BETWEEN 1 AND 32),
    api_base_normalized TEXT NOT NULL CHECK (char_length(btrim(api_base_normalized)) BETWEEN 1 AND 2048),
    credential_hmac_sha256 BYTEA CHECK (credential_hmac_sha256 IS NULL OR octet_length(credential_hmac_sha256) = 32),
    account_scope_key TEXT CHECK (account_scope_key IS NULL OR char_length(btrim(account_scope_key)) BETWEEN 1 AND 200),
    added_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    last_rotated_at TIMESTAMPTZ,
    paused_at TIMESTAMPTZ,
    retired_at TIMESTAMPTZ,
    last_verified_at TIMESTAMPTZ,
    last_verified_revision BIGINT CHECK (last_verified_revision IS NULL OR last_verified_revision >= 1),
    last_verification_status TEXT CHECK (
        last_verification_status IS NULL OR last_verification_status IN (
            'unverified',
            'verified',
            'auth_failed',
            'region_restricted_451',
            'quota_exceeded',
            'unreachable',
            'partial'
        )
    ),
    last_verification_summary TEXT CHECK (last_verification_summary IS NULL OR char_length(last_verification_summary) <= 500),
    active_vendor_revision BIGINT NOT NULL DEFAULT 1 CHECK (active_vendor_revision >= 1),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

-- Atomic tenant/security-domain deduplication for active/paused non-retired keys.
-- Paused keys remain in this unique index so re-submitting the same secret
-- returns the existing paused item rather than silently resurrecting or duplicating it.
CREATE UNIQUE INDEX vendor_credential_metadata_dedup_uidx
    ON vendor_credential_metadata (
        security_domain_key,
        adapter,
        api_base_normalized,
        credential_hmac_sha256
    )
    WHERE credential_hmac_sha256 IS NOT NULL AND retired_at IS NULL;

CREATE INDEX vendor_credential_metadata_provider_idx
    ON vendor_credential_metadata (provider_id, added_at, vendor_id)
    WHERE provider_id IS NOT NULL;

-- Backfill existing vendors deterministically with stable non-renumbering short labels.
INSERT INTO vendor_credential_metadata (
    vendor_id,
    provider_id,
    short_label,
    key_alias,
    security_domain_key,
    adapter,
    api_base_normalized,
    added_at,
    paused_at,
    retired_at,
    active_vendor_revision
)
SELECT
    v.id,
    vso.provider_id,
    'K-' || lpad(
        row_number() OVER (
            PARTITION BY COALESCE(vso.provider_id::text, v.id::text)
            ORDER BY v.created_at ASC, v.id ASC
        )::text,
        2,
        '0'
    ),
    NULLIF(btrim(v.name), ''),
    CASE
        WHEN pvo.organization_id IS NOT NULL THEN 'org:' || pvo.organization_id::text
        ELSE 'commercial'
    END,
    v.adapter,
    rtrim(lower(btrim(v.api_base)), '/'),
    v.created_at,
    CASE WHEN NOT v.enabled AND octet_length(v.credential_ciphertext) > 0 THEN v.updated_at ELSE NULL END,
    CASE WHEN NOT v.enabled AND octet_length(v.credential_ciphertext) = 0 THEN v.updated_at ELSE NULL END,
    v.revision
FROM vendors v
LEFT JOIN vendor_supplier_ownership vso ON vso.vendor_id = v.id
LEFT JOIN personal_vendor_ownership pvo ON pvo.vendor_id = v.id
ON CONFLICT (vendor_id) DO NOTHING;

-- Durable leased onboarding, discovery, pricing-check, bounded-probe, and
-- candidate-before-cutover key-rotation jobs.
CREATE TABLE vendor_onboarding_jobs (
    id UUID PRIMARY KEY,
    vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE CASCADE,
    provider_id UUID REFERENCES provider_businesses(id),
    job_kind TEXT NOT NULL CHECK (
        job_kind IN ('connect', 'rotate_candidate', 'reverify', 'refresh_pricing')
    ),
    expected_vendor_revision BIGINT NOT NULL CHECK (expected_vendor_revision >= 1),
    candidate_revision BIGINT CHECK (candidate_revision IS NULL OR candidate_revision >= 2),
    candidate_ciphertext BYTEA,
    candidate_last4 TEXT CHECK (candidate_last4 IS NULL OR char_length(candidate_last4) BETWEEN 1 AND 8),
    candidate_hmac_sha256 BYTEA CHECK (candidate_hmac_sha256 IS NULL OR octet_length(candidate_hmac_sha256) = 32),
    candidate_account_scope_key TEXT CHECK (candidate_account_scope_key IS NULL OR char_length(btrim(candidate_account_scope_key)) BETWEEN 1 AND 200),
    status TEXT NOT NULL CHECK (
        status IN (
            'queued',
            'running',
            'waiting_pricing',
            'waiting_verification',
            'waiting_confirmation',
            'succeeded',
            'failed',
            'cancelled'
        )
    ),
    phase TEXT NOT NULL CHECK (
        phase IN (
            'auth_check',
            'catalog_discovery',
            'pricing_evidence',
            'bounded_probe',
            'coverage_diff',
            'atomic_swap',
            'done'
        )
    ),
    probe_budget_authorized BOOLEAN NOT NULL DEFAULT FALSE,
    probe_budget_cap_nanos BIGINT NOT NULL DEFAULT 0 CHECK (probe_budget_cap_nanos >= 0),
    probe_spent_nanos BIGINT NOT NULL DEFAULT 0 CHECK (probe_spent_nanos >= 0),
    probe_payer TEXT NOT NULL DEFAULT 'platform' CHECK (probe_payer IN ('platform', 'owner_account')),
    auto_publish_standard_price BOOLEAN NOT NULL DEFAULT TRUE,
    auto_publish_retail_margin_bps INT NOT NULL DEFAULT 0 CHECK (
        auto_publish_retail_margin_bps >= 0 AND auto_publish_retail_margin_bps < 10000
    ),
    discovered_count INT NOT NULL DEFAULT 0 CHECK (discovered_count >= 0),
    priced_count INT NOT NULL DEFAULT 0 CHECK (priced_count >= 0),
    verified_count INT NOT NULL DEFAULT 0 CHECK (verified_count >= 0),
    ready_count INT NOT NULL DEFAULT 0 CHECK (ready_count >= 0),
    missing_pricing_count INT NOT NULL DEFAULT 0 CHECK (missing_pricing_count >= 0),
    error_code TEXT CHECK (error_code IS NULL OR char_length(error_code) <= 128),
    error_category TEXT CHECK (
        error_category IS NULL OR error_category IN (
            'auth',
            'region_451',
            'quota',
            'timeout',
            'network',
            'coverage_regression',
            'pricing_missing',
            'probe_uncertain',
            'duplicate_key',
            'unknown'
        )
    ),
    error_message TEXT CHECK (error_message IS NULL OR char_length(error_message) <= 500),
    coverage_diff JSONB NOT NULL DEFAULT '{}'::jsonb,
    lease_owner TEXT CHECK (lease_owner IS NULL OR char_length(lease_owner) <= 128),
    lease_expires_at TIMESTAMPTZ,
    claim_generation BIGINT NOT NULL DEFAULT 0 CHECK (claim_generation >= 0),
    attempt_count INT NOT NULL DEFAULT 0 CHECK (attempt_count >= 0),
    next_retry_at TIMESTAMPTZ,
    idempotency_key UUID NOT NULL,
    actor_kind TEXT NOT NULL DEFAULT 'installation' CHECK (actor_kind IN ('installation', 'operator', 'system')),
    actor_operator_id UUID REFERENCES admin_operators(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    completed_at TIMESTAMPTZ,
    UNIQUE (vendor_id, idempotency_key),
    CHECK (
        job_kind <> 'rotate_candidate'
        OR candidate_revision IS NOT NULL
    )
);

-- At most one active candidate rotation job per vendor so candidate A and B can
-- never interleave or hijack each other's target revision or confirmation.
CREATE UNIQUE INDEX vendor_onboarding_jobs_active_rotate_uidx
    ON vendor_onboarding_jobs (vendor_id)
    WHERE job_kind = 'rotate_candidate'
      AND status IN ('queued', 'running', 'waiting_pricing', 'waiting_confirmation');

CREATE INDEX vendor_onboarding_jobs_vendor_latest_idx
    ON vendor_onboarding_jobs (vendor_id, created_at DESC, id DESC);

CREATE INDEX vendor_onboarding_jobs_runnable_idx
    ON vendor_onboarding_jobs (status, next_retry_at, lease_expires_at)
    WHERE status IN ('queued', 'running', 'waiting_pricing');

-- Durable paid-probe dispatch ledger per `(job_id, model_alias)`:
-- Prevents duplicate paid upstream probes when a job lease expires and is
-- reclaimed at a higher `claim_generation`, separates reserved conservative
-- bounds from actual post-usage cost, and preserves uncertain dispatch state
-- so unknown-outcome paid probes are never blindly retried.
CREATE TABLE vendor_onboarding_job_probes (
    job_id UUID NOT NULL REFERENCES vendor_onboarding_jobs(id) ON DELETE CASCADE,
    vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE CASCADE,
    vendor_revision BIGINT NOT NULL CHECK (vendor_revision >= 1),
    model_alias TEXT NOT NULL CHECK (char_length(btrim(model_alias)) BETWEEN 1 AND 255),
    upstream_model TEXT NOT NULL CHECK (char_length(btrim(upstream_model)) BETWEEN 1 AND 255),
    probe_state TEXT NOT NULL CHECK (
        probe_state IN (
            'dispatched_uncertain',
            'confirmed_verified',
            'confirmed_unverified',
            'confirmed_not_executed',
            'skipped_no_budget'
        )
    ),
    claim_generation BIGINT NOT NULL CHECK (claim_generation >= 1),
    http_status INT,
    response_model TEXT,
    usage_json JSONB,
    currency TEXT CHECK (currency IS NULL OR currency ~ '^[A-Z]{3}$'),
    reserved_cost_nanos BIGINT NOT NULL DEFAULT 0 CHECK (reserved_cost_nanos >= 0),
    actual_cost_nanos BIGINT CHECK (actual_cost_nanos IS NULL OR actual_cost_nanos >= 0),
    cost_nanos BIGINT NOT NULL DEFAULT 0 CHECK (cost_nanos >= 0),
    rate_snapshot JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (job_id, model_alias)
);

CREATE INDEX vendor_onboarding_job_probes_vendor_rev_idx
    ON vendor_onboarding_job_probes (vendor_id, vendor_revision);

-- Platform-borne (or owner-account-borne) probe expense accounting ledger.
-- Strictly segregated from customer charges: records exact rate snapshot,
-- conservative pre-dispatch reserve, actual post-usage settlement, or
-- `reconciliation_required` when execution/usage outcome is uncertain.
CREATE TABLE platform_probe_expenses (
    id UUID PRIMARY KEY,
    job_id UUID NOT NULL REFERENCES vendor_onboarding_jobs(id) ON DELETE CASCADE,
    vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE CASCADE,
    provider_id UUID REFERENCES provider_businesses(id),
    vendor_revision BIGINT NOT NULL CHECK (vendor_revision >= 1),
    model_alias TEXT NOT NULL CHECK (char_length(btrim(model_alias)) BETWEEN 1 AND 255),
    upstream_model TEXT NOT NULL CHECK (char_length(btrim(upstream_model)) BETWEEN 1 AND 255),
    payer TEXT NOT NULL CHECK (payer IN ('platform', 'owner_account')),
    currency TEXT NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    reserved_bound_nanos BIGINT NOT NULL CHECK (reserved_bound_nanos >= 0),
    actual_cost_nanos BIGINT CHECK (actual_cost_nanos IS NULL OR actual_cost_nanos >= 0),
    prompt_tokens BIGINT CHECK (prompt_tokens IS NULL OR prompt_tokens >= 0),
    cached_input_tokens BIGINT CHECK (cached_input_tokens IS NULL OR cached_input_tokens >= 0),
    completion_tokens BIGINT CHECK (completion_tokens IS NULL OR completion_tokens >= 0),
    reasoning_tokens BIGINT CHECK (reasoning_tokens IS NULL OR reasoning_tokens >= 0),
    rate_snapshot JSONB NOT NULL,
    usage_snapshot JSONB,
    settlement_status TEXT NOT NULL CHECK (
        settlement_status IN ('settled', 'reconciliation_required', 'released_not_executed')
    ),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    settled_at TIMESTAMPTZ,
    UNIQUE (job_id, model_alias)
);

CREATE INDEX platform_probe_expenses_vendor_idx
    ON platform_probe_expenses (vendor_id, created_at DESC);

-- Per-vendor, per-generation, per-model durable discovery/pricing/probe readiness.
CREATE TABLE vendor_model_readiness (
    vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE CASCADE,
    model_alias TEXT NOT NULL CHECK (char_length(btrim(model_alias)) BETWEEN 1 AND 255),
    upstream_model TEXT NOT NULL CHECK (char_length(btrim(upstream_model)) BETWEEN 1 AND 255),
    vendor_revision BIGINT NOT NULL CHECK (vendor_revision >= 1),
    discovery_status TEXT NOT NULL CHECK (
        discovery_status IN ('discovered', 'missing_from_latest_page', 'unsupported')
    ),
    pricing_status TEXT NOT NULL CHECK (
        pricing_status IN (
            'verified_official',
            'verified_contract',
            'channel_advertised',
            'awaiting_official_reference',
            'missing_agreement',
            'unavailable'
        )
    ),
    pricing_source_url TEXT,
    pricing_source_digest TEXT,
    pricing_observed_at TIMESTAMPTZ,
    pricing_basis TEXT,
    pricing_details JSONB NOT NULL DEFAULT '{}'::jsonb,
    probe_status TEXT NOT NULL CHECK (
        probe_status IN (
            'not_run',
            'skipped_no_budget',
            'skipped_missing_pricing',
            'verified',
            'capability_unconfirmed',
            'failed_auth',
            'failed_region_451',
            'failed_quota',
            'failed_timeout',
            'failed_other',
            'uncertain'
        )
    ),
    probe_response_model TEXT,
    probe_usage JSONB,
    probe_http_status INT,
    probe_verified_at TIMESTAMPTZ,
    probe_cost_nanos BIGINT NOT NULL DEFAULT 0 CHECK (probe_cost_nanos >= 0),
    callable_ready BOOLEAN NOT NULL DEFAULT FALSE,
    next_check_at TIMESTAMPTZ,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (vendor_id, model_alias, vendor_revision)
);

CREATE INDEX vendor_model_readiness_vendor_rev_idx
    ON vendor_model_readiness (vendor_id, vendor_revision);

-- Live official pricing document snapshots (deduplicated by economic content digest).
CREATE TABLE official_pricing_snapshots (
    id UUID PRIMARY KEY,
    provider_type TEXT NOT NULL CHECK (char_length(btrim(provider_type)) BETWEEN 1 AND 64),
    source_url TEXT NOT NULL CHECK (char_length(btrim(source_url)) BETWEEN 1 AND 2048),
    source_digest TEXT NOT NULL CHECK (char_length(btrim(source_digest)) = 64),
    normalization_version INT NOT NULL CHECK (normalization_version >= 1),
    currency TEXT CHECK (currency IS NULL OR currency ~ '^[A-Z]{3}$'),
    status TEXT NOT NULL CHECK (status IN ('available', 'partial', 'unavailable')),
    payload_json JSONB NOT NULL,
    observed_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    last_verified_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (provider_type, source_url, source_digest, normalization_version)
);

CREATE INDEX official_pricing_snapshots_latest_idx
    ON official_pricing_snapshots (provider_type, last_verified_at DESC);

-- Lossless per-modality token usage breakdown (e.g., Gemini promptTokensDetails
-- and cacheTokensDetails separating TEXT, IMAGE, VIDEO, AUDIO, DOCUMENT).
CREATE TABLE request_modality_token_details (
    attempt_id UUID NOT NULL REFERENCES attempts(id) ON DELETE CASCADE,
    modality TEXT NOT NULL CHECK (modality IN ('TEXT', 'IMAGE', 'VIDEO', 'AUDIO', 'DOCUMENT', 'OTHER')),
    input_tokens BIGINT NOT NULL DEFAULT 0 CHECK (input_tokens >= 0),
    cached_input_tokens BIGINT NOT NULL DEFAULT 0 CHECK (cached_input_tokens >= 0),
    output_tokens BIGINT NOT NULL DEFAULT 0 CHECK (output_tokens >= 0),
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY (attempt_id, modality),
    CHECK (cached_input_tokens <= input_tokens)
);

CREATE INDEX request_modality_token_details_attempt_idx
    ON request_modality_token_details (attempt_id);

-- Preserve explicit pause, resume, and key-rotation audit events alongside existing actions.
ALTER TABLE vendor_audit_events DROP CONSTRAINT vendor_audit_events_action_check;
ALTER TABLE vendor_audit_events ADD CONSTRAINT vendor_audit_events_action_check
    CHECK (action = ANY (ARRAY[
        'vendor_created', 'vendor_updated', 'vendor_seeded', 'vendor_retired',
        'vendor_paused', 'vendor_resumed', 'vendor_rotated',
        'vendor_model_created', 'vendor_model_updated', 'vendor_model_seeded',
        'supplier_associated', 'personal_owner_assigned'
    ]));

-- Generation-isolated safe-failure cooldown (niu-b5il.100):
-- A late pre-execution failure (e.g., 401/402/503) from an older rotated-out
-- vendor revision must NEVER poison the newly rotated vendor generation's
-- cooldown window while still releasing the customer's unexecuted hold.
CREATE OR REPLACE FUNCTION niu_record_vendor_safe_failure(failed_attempt UUID)
RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE credential UUID; observed TIMESTAMPTZ;
BEGIN
    SELECT r.vendor_id INTO credential
    FROM managed_attempt_routes r
    JOIN attempts a ON a.id = r.attempt_id
    JOIN request_failures f ON f.attempt_id = a.id
    JOIN vendors v ON v.id = r.vendor_id AND v.revision = r.vendor_revision
    WHERE a.id = failed_attempt
      AND a.execution = 'confirmed_not_executed'
      AND a.dispatched_at IS NOT NULL
      AND a.usage_confidence = 'unknown'
      AND r.nonexecution_policy IN (
          'openrouter-text-auth-rejection-v1',
          'gateway-safe-preexecution-v2'
      )
      AND (
          (f.kind = 'upstream_http_error' AND f.upstream_http_status IN (401, 402, 502, 503, 529))
          OR f.kind = 'upstream_connection_error'
      )
      AND NOT EXISTS (SELECT 1 FROM media_recovery_routes m WHERE m.attempt_id = a.id);
    IF credential IS NULL THEN RETURN; END IF;
    INSERT INTO vendor_cooldowns(vendor_id) VALUES(credential) ON CONFLICT DO NOTHING;
    PERFORM vendor_id FROM vendor_cooldowns WHERE vendor_id = credential FOR UPDATE;
    observed := clock_timestamp();
    DELETE FROM vendor_cooldown_failures
    WHERE vendor_id = credential AND recorded_at <= observed - INTERVAL '60 seconds';
    INSERT INTO vendor_cooldown_failures(attempt_id, vendor_id, recorded_at)
    VALUES(failed_attempt, credential, observed) ON CONFLICT DO NOTHING;
    IF NOT FOUND THEN RETURN; END IF;
    IF (
        SELECT count(*) FROM vendor_cooldown_failures
        WHERE vendor_id = credential AND recorded_at > observed - INTERVAL '60 seconds'
    ) >= 3 THEN
        UPDATE vendor_cooldowns
        SET cooldown_until = GREATEST(COALESCE(cooldown_until, observed), observed + INTERVAL '60 seconds')
        WHERE vendor_id = credential;
    END IF;
END;
$$;
