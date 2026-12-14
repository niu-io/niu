-- Account-level procurement terms (I1 / N1 150-151) and truthful separated
-- pricing vs. verification readiness tracking on vendor_model_readiness (P0 .59).
-- Purely additive and backward-compatible with prior gateway binaries.

ALTER TABLE vendor_model_readiness
    DROP CONSTRAINT IF EXISTS vendor_model_readiness_stage_check;

ALTER TABLE vendor_model_readiness
    ADD CONSTRAINT vendor_model_readiness_stage_check
    CHECK (stage IN (
        'discovered',
        'awaiting_pricing',
        'checking_pricing',
        'pricing_required',
        'verifying',
        'ready',
        'verification_failed',
        'mismatch_suspended',
        'restricted',
        'paused'
    ));

ALTER TABLE vendor_model_readiness
    ADD COLUMN IF NOT EXISTS pricing_status TEXT NOT NULL DEFAULT 'not_started'
        CHECK (pricing_status IN (
            'not_started',
            'checking',
            'quoted',
            'contract_applied',
            'owner_funded',
            'existing_offer',
            'no_quote_endpoint',
            'quote_unavailable',
            'terms_required'
        )),
    ADD COLUMN IF NOT EXISTS pricing_checked_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS pricing_next_check_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS pricing_attempt_count INT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS pricing_evidence_revision BIGINT,
    ADD COLUMN IF NOT EXISTS pricing_source TEXT,
    ADD COLUMN IF NOT EXISTS probe_attempt_count INT NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS last_probe_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS probe_next_check_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS probe_error_code TEXT,
    ADD COLUMN IF NOT EXISTS lease_owner TEXT,
    ADD COLUMN IF NOT EXISTS lease_expires_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS lease_generation BIGINT NOT NULL DEFAULT 0;

-- Upgrade backfill (.59): any pre-0480 discovered rows that were stamped with
-- `checking_pricing` and a 6-hour catalog refresh `next_check_at` despite zero
-- real pricing attempts are reset to `discovered` + due now so the readiness
-- reconciler immediately re-evaluates them on restart without waiting 6 hours
-- or forcing the operator to reconnect.
UPDATE vendor_model_readiness r
SET
    stage = 'discovered',
    pricing_status = 'not_started',
    error_code = NULL,
    next_check_at = statement_timestamp(),
    updated_at = statement_timestamp()
FROM vendors v
WHERE r.vendor_id = v.id
  AND v.enabled
  AND octet_length(v.credential_ciphertext) > 0
  AND r.credential_version = v.credential_effective_revision
  AND r.stage IN ('discovered', 'checking_pricing')
  AND r.pricing_attempt_count = 0
  AND r.last_verified_at IS NULL;

CREATE INDEX IF NOT EXISTS idx_vendor_model_readiness_pending_work
    ON vendor_model_readiness (stage, next_check_at)
    WHERE stage IN ('discovered', 'checking_pricing', 'verifying');

-- Verified procurement terms scoped strictly by (provider_id, account_scope_key,
-- scope_key) and effective time interval. Future-scheduled terms coexist with
-- currently active terms without prematurely invalidating today's rates.
-- Procurement basis is kept strictly separate from customer retail pricing;
-- no default markup or implicit global model scope is ever assumed.
CREATE TABLE IF NOT EXISTS provider_procurement_terms (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    provider_id UUID NOT NULL REFERENCES provider_businesses(id) ON DELETE CASCADE,
    account_scope_key TEXT NOT NULL CHECK (char_length(btrim(account_scope_key)) BETWEEN 1 AND 200),
    account_verified BOOLEAN NOT NULL DEFAULT FALSE,
    scope_key TEXT NOT NULL CHECK (char_length(btrim(scope_key)) BETWEEN 1 AND 200),
    version BIGINT NOT NULL CHECK (version >= 1),
    status TEXT NOT NULL DEFAULT 'active'
        CHECK (status IN ('active', 'superseded', 'revoked')),
    basis_kind TEXT NOT NULL
        CHECK (basis_kind IN (
            'discount_off_official',
            'official_list',
            'fixed_net_rate',
            'internal_operating'
        )),
    currency TEXT NOT NULL CHECK (char_length(currency) = 3),
    discount_bps INT CHECK (discount_bps IS NULL OR (discount_bps >= 0 AND discount_bps <= 100000)),
    fixed_prompt_rate BIGINT CHECK (fixed_prompt_rate IS NULL OR fixed_prompt_rate >= 0),
    fixed_completion_rate BIGINT CHECK (fixed_completion_rate IS NULL OR fixed_completion_rate >= 0),
    fixed_cached_prompt_rate BIGINT CHECK (fixed_cached_prompt_rate IS NULL OR fixed_cached_prompt_rate >= 0),
    fixed_cache_write_prompt_rate BIGINT CHECK (fixed_cache_write_prompt_rate IS NULL OR fixed_cache_write_prompt_rate >= 0),
    fixed_reasoning_completion_rate BIGINT CHECK (fixed_reasoning_completion_rate IS NULL OR fixed_reasoning_completion_rate >= 0),
    model_scope JSONB NOT NULL,
    pricing_mode TEXT NOT NULL DEFAULT 'unspecified'
        CHECK (pricing_mode IN ('unspecified', 'floating', 'fixed')),
    effective_from TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp(),
    effective_until TIMESTAMPTZ,
    source_timezone TEXT NOT NULL DEFAULT 'UTC',
    clause_text TEXT NOT NULL DEFAULT '',
    parsed_summary JSONB NOT NULL DEFAULT '{}'::jsonb,
    idempotency_key TEXT,
    authorized_by_actor TEXT NOT NULL DEFAULT 'installation',
    created_at TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp(),
    UNIQUE (provider_id, account_scope_key, scope_key, version),
    CONSTRAINT provider_procurement_terms_effective_window_check
        CHECK (effective_until IS NULL OR effective_until > effective_from),
    CONSTRAINT provider_procurement_terms_net_no_discount_check
        CHECK (
            basis_kind NOT IN ('fixed_net_rate', 'internal_operating')
            OR discount_bps IS NULL
        )
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_provider_procurement_terms_idempotency
    ON provider_procurement_terms (provider_id, idempotency_key)
    WHERE idempotency_key IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_provider_procurement_terms_lookup
    ON provider_procurement_terms (provider_id, account_scope_key, status, effective_from DESC)
    WHERE status = 'active';
