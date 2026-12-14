-- Preset credential identity, protected equality deduplication, versioned
-- business usage attribution, durable verification lifecycle, and recoverable
-- onboarding/replacement/resumption jobs (signed design A1 + B1 reserve).
-- Purely additive and compatible with migrations 0476 and 0477.

ALTER TABLE vendors
    ADD COLUMN IF NOT EXISTS key_ordinal INTEGER CHECK (key_ordinal IS NULL OR key_ordinal >= 1),
    ADD COLUMN IF NOT EXISTS credential_hint TEXT CHECK (credential_hint IS NULL OR char_length(credential_hint) BETWEEN 1 AND 32),
    ADD COLUMN IF NOT EXISTS credential_fingerprint BYTEA CHECK (credential_fingerprint IS NULL OR octet_length(credential_fingerprint) = 32),
    ADD COLUMN IF NOT EXISTS credential_effective_revision BIGINT NOT NULL DEFAULT 1 CHECK (credential_effective_revision >= 1),
    ADD COLUMN IF NOT EXISTS credential_rotated_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS verification_status TEXT NOT NULL DEFAULT 'unverified'
        CHECK (verification_status IN ('unverified', 'verifying', 'verified', 'failed', 'transient_error')),
    ADD COLUMN IF NOT EXISTS verification_started_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS last_verified_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS last_verification_error_code TEXT CHECK (last_verification_error_code IS NULL OR char_length(last_verification_error_code) BETWEEN 1 AND 64),
    ADD COLUMN IF NOT EXISTS last_verification_error TEXT CHECK (last_verification_error IS NULL OR char_length(last_verification_error) <= 240),
    ADD COLUMN IF NOT EXISTS next_verification_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS pending_operation TEXT CHECK (pending_operation IS NULL OR pending_operation IN ('connect', 'replace', 'resume')),
    ADD COLUMN IF NOT EXISTS pending_started_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS pending_error_code TEXT CHECK (pending_error_code IS NULL OR char_length(pending_error_code) BETWEEN 1 AND 64),
    ADD COLUMN IF NOT EXISTS pending_error TEXT CHECK (pending_error IS NULL OR char_length(pending_error) <= 240),
    ADD COLUMN IF NOT EXISTS pending_next_check_at TIMESTAMPTZ;

-- Deterministically assign stable per-provider ordinals and initial credential
-- effective timestamps without altering routing publication fields.
WITH ranked AS (
    SELECT v.id,
           ROW_NUMBER() OVER (
               PARTITION BY COALESCE(o.provider_id, v.id)
               ORDER BY v.created_at, v.id
           )::INTEGER AS ordinal
    FROM vendors v
    LEFT JOIN vendor_supplier_ownership o ON o.vendor_id = v.id
    WHERE v.key_ordinal IS NULL
)
UPDATE vendors v
SET key_ordinal = ranked.ordinal
FROM ranked
WHERE v.id = ranked.id;

UPDATE vendors
SET credential_rotated_at = COALESCE(credential_rotated_at, created_at)
WHERE octet_length(credential_ciphertext) > 0
  AND credential_rotated_at IS NULL;

-- Immutable per-key effective revision intervals so key replacement never
-- attributes an older key's business calls to the new key while preserving
-- historical attribution across rotations and retirements.
CREATE TABLE IF NOT EXISTS vendor_credential_versions (
    vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE RESTRICT,
    effective_from_revision BIGINT NOT NULL CHECK (effective_from_revision >= 1),
    effective_until_revision BIGINT CHECK (
        effective_until_revision IS NULL OR effective_until_revision >= effective_from_revision
    ),
    credential_hint TEXT CHECK (credential_hint IS NULL OR char_length(credential_hint) BETWEEN 1 AND 32),
    activated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    retired_at TIMESTAMPTZ,
    PRIMARY KEY (vendor_id, effective_from_revision)
);

CREATE UNIQUE INDEX IF NOT EXISTS vendor_credential_versions_active_idx
    ON vendor_credential_versions(vendor_id)
    WHERE effective_until_revision IS NULL;

INSERT INTO vendor_credential_versions(vendor_id, effective_from_revision, credential_hint, activated_at)
SELECT v.id, v.credential_effective_revision, v.credential_hint, COALESCE(v.credential_rotated_at, v.created_at)
FROM vendors v
WHERE octet_length(v.credential_ciphertext) > 0
ON CONFLICT (vendor_id, effective_from_revision) DO NOTHING;

-- Scoped protected-equality lookup index (non-unique at DDL level so legacy
-- pre-0478 duplicate rows never break migration; atomic dedupe is enforced inside
-- the serialized route-write lock).
CREATE INDEX IF NOT EXISTS vendors_credential_fingerprint_idx
    ON vendors(credential_fingerprint)
    WHERE credential_fingerprint IS NOT NULL AND octet_length(credential_ciphertext) > 0;

-- Fast version-scoped lookup of real dispatched business last_used_at per key,
-- strictly separate from admin verification probes.
CREATE INDEX IF NOT EXISTS managed_attempt_routes_vendor_rev_idx
    ON managed_attempt_routes(vendor_id, vendor_revision, attempt_id);
CREATE INDEX IF NOT EXISTS personal_attempt_routes_vendor_rev_idx
    ON personal_attempt_routes(vendor_id, vendor_revision, attempt_id);

-- Durable, recoverable outbox/job table for credential onboarding, replacement,
-- resumption, and B1 model discovery/pricing/probe/publication work.
-- `candidate_ciphertext` stores an AEAD-encrypted candidate secret bound to:
--   * (job_id, access_scope, personal_organization_id, preset_id, canonical_endpoint) for connect
--   * (job_id, vendor_id, expected_vendor_revision) for replace
-- so confirmed first-time connects AND replacements survive process restarts
-- without plaintext on disk, and is erased (SET NULL) on completion, denial,
-- cancellation, or exhaustion.
-- `provider_credential_jobs_active_fp_uniq` guarantees at most ONE unfinished
-- reservation per scoped candidate fingerprint across connect and replace.
-- Never store plaintext credentials or raw upstream responses in `detail` or `last_error`.
CREATE TABLE IF NOT EXISTS provider_credential_jobs (
    id UUID PRIMARY KEY,
    request_scope_key TEXT NOT NULL CHECK (char_length(request_scope_key) BETWEEN 1 AND 256),
    vendor_id UUID REFERENCES vendors(id) ON DELETE RESTRICT,
    provider_id UUID REFERENCES provider_businesses(id) ON DELETE RESTRICT,
    preset_id TEXT CHECK (preset_id IS NULL OR char_length(preset_id) BETWEEN 1 AND 64),
    adapter TEXT CHECK (adapter IS NULL OR char_length(adapter) BETWEEN 1 AND 64),
    api_base TEXT CHECK (api_base IS NULL OR char_length(api_base) BETWEEN 1 AND 2048),
    access_scope TEXT CHECK (access_scope IS NULL OR access_scope IN ('commercial', 'personal', 'internal')),
    personal_organization_id UUID,
    operation TEXT NOT NULL CHECK (operation IN ('connect', 'replace', 'resume', 'revalidate')),
    idempotency_key TEXT CHECK (idempotency_key IS NULL OR char_length(idempotency_key) BETWEEN 1 AND 128),
    expected_vendor_revision BIGINT CHECK (expected_vendor_revision IS NULL OR expected_vendor_revision >= 1),
    candidate_ciphertext BYTEA CHECK (candidate_ciphertext IS NULL OR octet_length(candidate_ciphertext) BETWEEN 30 AND 16384),
    candidate_hint TEXT CHECK (candidate_hint IS NULL OR char_length(candidate_hint) BETWEEN 1 AND 32),
    candidate_fingerprint BYTEA CHECK (candidate_fingerprint IS NULL OR octet_length(candidate_fingerprint) = 32),
    status TEXT NOT NULL CHECK (status IN ('queued', 'running', 'succeeded', 'partial', 'failed', 'transient_error', 'canceled')),
    stage TEXT NOT NULL DEFAULT 'verify_credential' CHECK (stage IN (
        'verify_credential', 'discover_models', 'resolve_pricing', 'live_probe', 'publish', 'completed'
    )),
    ready_count INTEGER NOT NULL DEFAULT 0 CHECK (ready_count >= 0),
    recovering_count INTEGER NOT NULL DEFAULT 0 CHECK (recovering_count >= 0),
    failed_count INTEGER NOT NULL DEFAULT 0 CHECK (failed_count >= 0),
    detail JSONB NOT NULL DEFAULT '{}'::jsonb CHECK (jsonb_typeof(detail) = 'object'),
    last_error_code TEXT CHECK (last_error_code IS NULL OR char_length(last_error_code) BETWEEN 1 AND 64),
    last_error TEXT CHECK (last_error IS NULL OR char_length(last_error) <= 240),
    attempt_count INTEGER NOT NULL DEFAULT 0 CHECK (attempt_count >= 0),
    next_attempt_at TIMESTAMPTZ,
    lease_owner TEXT CHECK (lease_owner IS NULL OR char_length(lease_owner) <= 128),
    lease_expires_at TIMESTAMPTZ,
    lease_generation BIGINT NOT NULL DEFAULT 1 CHECK (lease_generation >= 1),
    started_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    finished_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS provider_credential_jobs_vendor_idx
    ON provider_credential_jobs(vendor_id, created_at DESC, id DESC)
    WHERE vendor_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS provider_credential_jobs_due_idx
    ON provider_credential_jobs(next_attempt_at)
    WHERE status IN ('queued', 'transient_error') AND next_attempt_at IS NOT NULL;
CREATE INDEX IF NOT EXISTS provider_credential_jobs_running_lease_idx
    ON provider_credential_jobs(lease_expires_at)
    WHERE status = 'running' AND lease_expires_at IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS provider_credential_jobs_active_fp_uniq
    ON provider_credential_jobs(candidate_fingerprint)
    WHERE candidate_fingerprint IS NOT NULL
      AND status IN ('queued', 'running', 'transient_error');
CREATE UNIQUE INDEX IF NOT EXISTS provider_credential_jobs_idempotency_idx
    ON provider_credential_jobs(request_scope_key, operation, idempotency_key)
    WHERE idempotency_key IS NOT NULL;

-- Durable per-model execution probe intent and internal verification expense
-- ledger. Intent commits BEFORE any billable upstream execution call, bound to
-- credential generation (`vendor_id`, `expected_vendor_revision`,
-- `candidate_fingerprint`), route (`model_alias`, `vendor_model_revision`,
-- `upstream_model`), and commercial qualification/authorization bindings.
--
-- Lifecycle invariants:
--   * `'not_sent'` -> intent reserved before network dispatch.
--   * `'may_have_executed'` -> committed immediately before HTTP send; on
--     timeout, crash, mid-stream drop, or post-response write failure, recovery
--     MUST reconcile rather than blindly resending a duplicate paid probe or
--     switching live traffic.
--   * `'confirmed_not_executed'` -> deterministic pre-execution failure
--     (connect refused, 429, 502/503, WAF block); eligible for bounded retry.
--   * `'confirmed_verified'` -> positive upstream execution evidence persisted
--     with actual/estimated internal verification expense.
--   * `'confirmed_rejected'` -> definitive key/scope/quota/model rejection.
--   * `'catalog_only_unprobed'` -> non-executable model class (e.g. async
--     video) intentionally skipped; NEVER recorded as execution-verified.
-- Strictly internal platform expense accounting — never billed to customers
-- and never attributed to business `last_used_at`.
CREATE TABLE IF NOT EXISTS provider_credential_job_probes (
    id UUID PRIMARY KEY,
    job_id UUID NOT NULL REFERENCES provider_credential_jobs(id) ON DELETE CASCADE,
    vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE RESTRICT,
    expected_vendor_revision BIGINT NOT NULL CHECK (expected_vendor_revision >= 1),
    candidate_fingerprint BYTEA CHECK (candidate_fingerprint IS NULL OR octet_length(candidate_fingerprint) = 32),
    model_alias TEXT NOT NULL CHECK (char_length(model_alias) BETWEEN 1 AND 200),
    vendor_model_revision BIGINT NOT NULL CHECK (vendor_model_revision >= 1),
    upstream_model TEXT NOT NULL CHECK (char_length(upstream_model) BETWEEN 1 AND 200),
    provider_id UUID REFERENCES provider_businesses(id) ON DELETE RESTRICT,
    offer_id UUID REFERENCES provider_offers(id) ON DELETE RESTRICT,
    offer_revision_id UUID REFERENCES provider_offer_revisions(id) ON DELETE RESTRICT,
    qualification_review_id UUID,
    authorization_id UUID,
    probe_kind TEXT NOT NULL CHECK (probe_kind IN ('chat', 'embeddings', 'decision', 'catalog_only')),
    execution_state TEXT NOT NULL CHECK (execution_state IN (
        'not_sent',
        'may_have_executed',
        'confirmed_not_executed',
        'confirmed_verified',
        'confirmed_rejected',
        'catalog_only_unprobed'
    )),
    lease_generation BIGINT NOT NULL CHECK (lease_generation >= 1),
    dispatch_attempts INTEGER NOT NULL DEFAULT 0 CHECK (dispatch_attempts >= 0),
    http_status INTEGER CHECK (http_status IS NULL OR http_status BETWEEN 100 AND 599),
    error_code TEXT CHECK (error_code IS NULL OR char_length(error_code) BETWEEN 1 AND 64),
    error_message TEXT CHECK (error_message IS NULL OR char_length(error_message) <= 240),
    currency TEXT NOT NULL DEFAULT 'USD' CHECK (currency ~ '^[A-Z]{3}$'),
    reserved_cost_nanos BIGINT NOT NULL DEFAULT 0 CHECK (reserved_cost_nanos >= 0),
    settled_cost_nanos BIGINT NOT NULL DEFAULT 0 CHECK (settled_cost_nanos >= 0),
    prompt_tokens BIGINT NOT NULL DEFAULT 0 CHECK (prompt_tokens >= 0),
    completion_tokens BIGINT NOT NULL DEFAULT 0 CHECK (completion_tokens >= 0),
    dispatched_at TIMESTAMPTZ,
    completed_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (job_id, model_alias)
);

CREATE INDEX IF NOT EXISTS provider_credential_job_probes_vendor_idx
    ON provider_credential_job_probes(vendor_id, expected_vendor_revision, created_at DESC);
CREATE INDEX IF NOT EXISTS provider_credential_job_probes_uncertain_idx
    ON provider_credential_job_probes(job_id, execution_state)
    WHERE execution_state = 'may_have_executed';
