-- Evidence-only upstream health & cooldown recovery, per-model 429 Retry-After
-- pacing, pooled sub-key health truth, and bounded recovery recheck state.
--
-- Invariants enforced by this migration:
-- 1. Cooldown / backoff expiry (`unhealthy_until <= now()` or `cooldown_until <= now()`)
--    ONLY opens eligibility for bounded recheck; it NEVER restores `healthy` or
--    `callable` without new valid execution evidence for the current credential
--    generation and target model dispatched strictly after the latest failure.
-- 2. Upstream HTTP 429 (`rate_limited`) is isolated per `(vendor_id, model_alias)`
--    with explicit `Retry-After` tracking and NEVER triggers connection-wide
--    `vendor_cooldowns` against healthy sibling models on the same API key.
-- 3. Single shared SQL predicates (`niu_vendor_cooldown_isolated`,
--    `niu_vendor_model_health_isolated`, `niu_model_has_healthy_vendor`,
--    `niu_model_health_issue`) unify real routing, published snapshots, public
--    catalog, admin provider summaries, key readiness, and procurement offers
--    across both primary keys and pooled sibling keys (`niu_vendor_serves_model`).

DO $$
DECLARE
    rec RECORD;
BEGIN
    FOR rec IN
        SELECT conname
        FROM pg_constraint
        WHERE conrelid = 'vendor_model_health'::regclass
          AND contype = 'c'
          AND pg_get_constraintdef(oid) LIKE '%status%'
          AND pg_get_constraintdef(oid) LIKE '%refused%'
    LOOP
        EXECUTE format('ALTER TABLE vendor_model_health DROP CONSTRAINT %I', rec.conname);
    END LOOP;
END
$$;

ALTER TABLE vendor_model_health
    ADD CONSTRAINT vendor_model_health_status_check
    CHECK (status IN ('healthy', 'refused', 'not_found', 'region_unavailable', 'rate_limited'));

ALTER TABLE vendor_model_health
    ADD COLUMN IF NOT EXISTS vendor_revision BIGINT,
    ADD COLUMN IF NOT EXISTS model_revision BIGINT,
    ADD COLUMN IF NOT EXISTS upstream_model TEXT,
    ADD COLUMN IF NOT EXISTS last_failure_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS retry_after_seconds INT CHECK (
        retry_after_seconds IS NULL OR retry_after_seconds BETWEEN 1 AND 31536000
    ),
    ADD COLUMN IF NOT EXISTS retry_after_until TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS recovered_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS recovery_evidence_source TEXT CHECK (
        recovery_evidence_source IS NULL
        OR recovery_evidence_source IN (
            'live_execution',
            'bounded_probe',
            'onboarding_probe',
            'auto_recovery',
            'key_rotation'
        )
    ),
    ADD COLUMN IF NOT EXISTS recovery_evidence_attempt_id UUID,
    ADD COLUMN IF NOT EXISTS recovery_evidence_job_id UUID,
    ADD COLUMN IF NOT EXISTS recovery_evidence_dispatched_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS auto_recheck_attempts INT NOT NULL DEFAULT 0 CHECK (auto_recheck_attempts >= 0),
    ADD COLUMN IF NOT EXISTS auto_recheck_state TEXT NOT NULL DEFAULT 'idle' CHECK (
        auto_recheck_state IN ('idle', 'scheduled', 'in_progress', 'budget_required', 'uncertain_stopped')
    ),
    ADD COLUMN IF NOT EXISTS auto_recheck_blocked_reason TEXT,
    ADD COLUMN IF NOT EXISTS auto_recheck_lease_owner TEXT,
    ADD COLUMN IF NOT EXISTS auto_recheck_lease_expires_at TIMESTAMPTZ;

-- Deterministically bind existing rows to current credential generation and model
-- identity without fabricating recovery evidence.
UPDATE vendor_model_health mh
SET vendor_revision = COALESCE(m.active_vendor_revision, v.revision)
FROM vendors v
LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
WHERE mh.vendor_id = v.id
  AND mh.vendor_revision IS NULL;

UPDATE vendor_model_health mh
SET model_revision = vm.revision,
    upstream_model = vm.upstream_model
FROM vendor_models vm
WHERE vm.alias = mh.model_alias
  AND (mh.model_revision IS NULL OR mh.upstream_model IS NULL);

UPDATE vendor_model_health
SET last_failure_at = last_checked_at,
    auto_recheck_state = CASE
        WHEN auto_recheck_state = 'idle' THEN 'scheduled'
        ELSE auto_recheck_state
    END
WHERE status <> 'healthy'
  AND last_failure_at IS NULL;

UPDATE vendor_model_health
SET retry_after_until = unhealthy_until
WHERE retry_after_seconds IS NOT NULL
  AND retry_after_until IS NULL
  AND unhealthy_until IS NOT NULL
  AND unhealthy_until > clock_timestamp();

CREATE INDEX IF NOT EXISTS vendor_model_health_unhealthy_status_idx
    ON vendor_model_health (vendor_id, model_alias)
    WHERE status <> 'healthy';

CREATE INDEX IF NOT EXISTS vendor_model_health_due_recheck_idx
    ON vendor_model_health (unhealthy_until)
    WHERE status <> 'healthy';

ALTER TABLE vendor_cooldowns
    ADD COLUMN IF NOT EXISTS tripped_vendor_revision BIGINT,
    ADD COLUMN IF NOT EXISTS tripped_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS recovery_required BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS last_failure_http_status INT CHECK (
        last_failure_http_status IS NULL OR last_failure_http_status BETWEEN 100 AND 599
    ),
    ADD COLUMN IF NOT EXISTS last_failure_kind TEXT,
    ADD COLUMN IF NOT EXISTS retry_after_until TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS recovered_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS recovery_evidence_source TEXT CHECK (
        recovery_evidence_source IS NULL
        OR recovery_evidence_source IN (
            'live_execution',
            'bounded_probe',
            'onboarding_probe',
            'auto_recovery',
            'key_rotation'
        )
    ),
    ADD COLUMN IF NOT EXISTS recovery_evidence_attempt_id UUID,
    ADD COLUMN IF NOT EXISTS recovery_evidence_job_id UUID,
    ADD COLUMN IF NOT EXISTS recovery_evidence_dispatched_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS auto_recheck_attempts INT NOT NULL DEFAULT 0 CHECK (auto_recheck_attempts >= 0),
    ADD COLUMN IF NOT EXISTS auto_recheck_state TEXT NOT NULL DEFAULT 'idle' CHECK (
        auto_recheck_state IN ('idle', 'scheduled', 'in_progress', 'budget_required', 'uncertain_stopped')
    ),
    ADD COLUMN IF NOT EXISTS auto_recheck_blocked_reason TEXT,
    ADD COLUMN IF NOT EXISTS auto_recheck_lease_owner TEXT,
    ADD COLUMN IF NOT EXISTS auto_recheck_lease_expires_at TIMESTAMPTZ;

-- Preserve recovery gate for any cooldown that is actively open at upgrade time
-- without retroactively tripping historical already-expired legacy rows.
UPDATE vendor_cooldowns c
SET tripped_vendor_revision = COALESCE(m.active_vendor_revision, v.revision),
    tripped_at = COALESCE(c.tripped_at, c.cooldown_until - INTERVAL '60 seconds'),
    recovery_required = TRUE,
    auto_recheck_state = CASE
        WHEN c.auto_recheck_state = 'idle' THEN 'scheduled'
        ELSE c.auto_recheck_state
    END
FROM vendors v
LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
WHERE c.vendor_id = v.id
  AND c.cooldown_until > clock_timestamp()
  AND c.tripped_vendor_revision IS NULL;

CREATE INDEX IF NOT EXISTS vendor_cooldowns_recovery_idx
    ON vendor_cooldowns (cooldown_until)
    WHERE recovery_required;

-- Extend onboarding job kinds and vendor audit actions for budgeted health
-- verification and bounded automatic recovery probes.
ALTER TABLE vendor_audit_events DROP CONSTRAINT IF EXISTS vendor_audit_events_action_check;
ALTER TABLE vendor_audit_events ADD CONSTRAINT vendor_audit_events_action_check
    CHECK (action = ANY (ARRAY[
        'vendor_created', 'vendor_updated', 'vendor_seeded', 'vendor_retired',
        'vendor_paused', 'vendor_resumed', 'vendor_rotated',
        'vendor_model_created', 'vendor_model_updated', 'vendor_model_seeded',
        'vendor_model_protocols_qualified',
        'vendor_model_health_verified', 'vendor_cooldown_recovered',
        'supplier_associated', 'personal_owner_assigned'
    ]));

DO $$
DECLARE
    rec RECORD;
BEGIN
    FOR rec IN
        SELECT conname
        FROM pg_constraint
        WHERE conrelid = 'vendor_onboarding_jobs'::regclass
          AND contype = 'c'
          AND pg_get_constraintdef(oid) LIKE '%job_kind%'
          AND pg_get_constraintdef(oid) LIKE '%refresh_pricing%'
    LOOP
        EXECUTE format('ALTER TABLE vendor_onboarding_jobs DROP CONSTRAINT %I', rec.conname);
    END LOOP;
END
$$;

ALTER TABLE vendor_onboarding_jobs
    ADD CONSTRAINT vendor_onboarding_jobs_job_kind_check
    CHECK (job_kind IN (
        'connect',
        'rotate_candidate',
        'reverify',
        'refresh_pricing',
        'protocol_qualification',
        'health_probe',
        'auto_recovery'
    ));

-- Update passive safe-failure circuit breaker to record revision-pinned
-- `recovery_required = TRUE` when tripping (429 remains strictly excluded from
-- connection-wide cooldowns).
CREATE OR REPLACE FUNCTION niu_record_vendor_safe_failure(failed_attempt UUID)
RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE
    credential UUID;
    active_rev BIGINT;
    failure_http INT;
    failure_kind_val TEXT;
    observed TIMESTAMPTZ;
BEGIN
    SELECT r.vendor_id,
           COALESCE(m.active_vendor_revision, v.revision),
           f.upstream_http_status::int,
           f.kind
      INTO credential, active_rev, failure_http, failure_kind_val
    FROM managed_attempt_routes r
    JOIN attempts a ON a.id = r.attempt_id
    JOIN request_failures f ON f.attempt_id = a.id
    JOIN vendors v ON v.id = r.vendor_id AND v.revision = r.vendor_revision
    LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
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
        SET cooldown_until = GREATEST(COALESCE(cooldown_until, observed), observed + INTERVAL '60 seconds'),
            tripped_vendor_revision = active_rev,
            tripped_at = GREATEST(COALESCE(tripped_at, observed), observed),
            recovery_required = TRUE,
            last_failure_http_status = failure_http,
            last_failure_kind = failure_kind_val,
            auto_recheck_attempts = 0,
            auto_recheck_state = 'scheduled',
            auto_recheck_blocked_reason = NULL
        WHERE vendor_id = credential;
    END IF;
END;
$$;

-- Single shared predicate: TRUE when a credential is in active cooldown OR its
-- cooldown expired without new valid execution evidence on the current generation.
CREATE OR REPLACE FUNCTION niu_vendor_cooldown_isolated(p_vendor_id UUID)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1
        FROM vendors v
        JOIN vendor_cooldowns c ON c.vendor_id = v.id
        LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
        WHERE v.id = p_vendor_id
          AND (
              c.cooldown_until > statement_timestamp()
              OR (
                  c.recovery_required
                  AND (
                      c.tripped_vendor_revision IS NULL
                      OR c.tripped_vendor_revision = COALESCE(m.active_vendor_revision, v.revision)
                  )
              )
          )
    )
$$;

-- Single shared predicate: TRUE when `(p_vendor_id, p_model_alias)` has an
-- unrecovered per-model health isolation (`status <> 'healthy'`) bound to the
-- current credential generation and upstream model identity. Works identically
-- for primary keys and pooled sibling keys (joined by `vm.alias = mh.model_alias`).
-- Cooldown expiry (`unhealthy_until <= now()`) does NOT clear this flag.
CREATE OR REPLACE FUNCTION niu_vendor_model_health_isolated(p_vendor_id UUID, p_model_alias TEXT)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1
        FROM vendor_model_health mh
        JOIN vendors v ON v.id = mh.vendor_id
        LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id
        LEFT JOIN vendor_models vm ON vm.alias = mh.model_alias
        WHERE mh.vendor_id = p_vendor_id
          AND mh.model_alias = p_model_alias
          AND mh.status <> 'healthy'
          AND (
              mh.vendor_revision IS NULL
              OR mh.vendor_revision = COALESCE(meta.active_vendor_revision, v.revision)
          )
          AND (
              mh.upstream_model IS NULL
              OR vm.alias IS NULL
              OR mh.upstream_model = vm.upstream_model
          )
    )
$$;

-- Single shared predicate: TRUE iff `p_model_alias` is enabled AND served by at
-- least one enabled, non-paused, non-retired, non-isolated key (primary OR
-- pooled sibling via `niu_vendor_serves_model`).
CREATE OR REPLACE FUNCTION niu_model_has_healthy_vendor(p_model_alias TEXT)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1
        FROM vendor_models m
        JOIN vendors cand ON TRUE
        LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = cand.id
        WHERE m.alias = p_model_alias
          AND m.enabled
          AND cand.enabled
          AND octet_length(cand.credential_ciphertext) > 0
          AND meta.paused_at IS NULL
          AND meta.retired_at IS NULL
          AND niu_vendor_serves_model(cand.id, m.alias)
          AND NOT niu_vendor_cooldown_isolated(cand.id)
          AND NOT niu_vendor_model_health_isolated(cand.id, m.alias)
    )
$$;

-- Returns the primary upstream health isolation issue code when `p_model_alias`
-- has at least one enabled serving key, none of which are currently healthy.
CREATE OR REPLACE FUNCTION niu_model_health_issue(p_model_alias TEXT)
RETURNS TEXT LANGUAGE SQL STABLE AS $$
    SELECT CASE
        WHEN NOT niu_model_has_enabled_vendor(p_model_alias) THEN NULL
        WHEN niu_model_has_healthy_vendor(p_model_alias) THEN NULL
        ELSE COALESCE(
            (
                SELECT CASE mh.status
                    WHEN 'region_unavailable' THEN 'upstream_region_unavailable'
                    WHEN 'not_found' THEN 'upstream_model_not_found'
                    WHEN 'rate_limited' THEN 'upstream_rate_limited'
                    ELSE 'upstream_refused'
                END
                FROM vendor_models m
                JOIN vendors cand ON cand.enabled AND octet_length(cand.credential_ciphertext) > 0
                LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = cand.id
                JOIN vendor_model_health mh
                  ON mh.vendor_id = cand.id
                 AND mh.model_alias = m.alias
                WHERE m.alias = p_model_alias
                  AND meta.paused_at IS NULL
                  AND meta.retired_at IS NULL
                  AND niu_vendor_serves_model(cand.id, m.alias)
                  AND niu_vendor_model_health_isolated(cand.id, m.alias)
                ORDER BY CASE mh.status
                    WHEN 'region_unavailable' THEN 1
                    WHEN 'refused' THEN 2
                    WHEN 'not_found' THEN 3
                    WHEN 'rate_limited' THEN 4
                    ELSE 5
                END, mh.last_checked_at DESC
                LIMIT 1
            ),
            'credential_cooling_down'
        )
    END
$$;
