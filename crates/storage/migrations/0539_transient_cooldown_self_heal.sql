-- Migration 0539: Prevent transient upstream HTTP 502/503/529 and transport
-- blips from causing permanent connection-wide cooldown blackouts (niu-4ztj).
--
-- 1. Exclude upstream HTTP 502/503/529 from connection-wide `vendor_cooldowns`
--    (matching migration 0456's exclusion of HTTP 429): on multi-model
--    aggregators such as OpenRouter, transient 502/503/529 errors frequently
--    originate from one sub-provider or model and must never isolate unrelated
--    healthy sibling models on the same API key.
-- 2. Keep connection-wide `vendor_cooldowns` for true credential/endpoint-level
--    failures, distinguishing hard auth/billing refusals from transient
--    transport blips:
--    - HTTP 401/402: 60s cooldown + `recovery_required = TRUE` (requires new
--      valid execution/verification evidence after key rotation or top-up).
--    - `upstream_connection_error`: bounded 60s cooldown ONLY
--      (`recovery_required = FALSE` unless an unrecovered 401/402 is already
--      active), so connections automatically self-heal once `cooldown_until`
--      elapses instead of locking commercial models offline indefinitely.
-- 3. Clear any previously stuck `recovery_required = TRUE` rows whose latest
--    recorded failure was a transient 502/503/529, overload, or transport error.

CREATE OR REPLACE FUNCTION niu_record_vendor_safe_failure(failed_attempt UUID)
RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE
    credential UUID;
    active_rev BIGINT;
    failure_http INT;
    failure_kind_val TEXT;
    hard_credential_failure BOOLEAN;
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
          (f.kind = 'upstream_http_error' AND f.upstream_http_status IN (401, 402))
          OR f.kind = 'upstream_connection_error'
      )
      AND NOT EXISTS (SELECT 1 FROM media_recovery_routes m WHERE m.attempt_id = a.id);
    IF credential IS NULL THEN RETURN; END IF;
    hard_credential_failure := (
        failure_kind_val = 'upstream_http_error' AND failure_http IN (401, 402)
    );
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
            recovery_required = vendor_cooldowns.recovery_required OR hard_credential_failure,
            last_failure_http_status = failure_http,
            last_failure_kind = failure_kind_val,
            auto_recheck_attempts = CASE
                WHEN vendor_cooldowns.recovery_required OR hard_credential_failure THEN 0
                ELSE vendor_cooldowns.auto_recheck_attempts
            END,
            auto_recheck_state = CASE
                WHEN vendor_cooldowns.recovery_required OR hard_credential_failure THEN 'scheduled'
                ELSE 'idle'
            END,
            auto_recheck_blocked_reason = CASE
                WHEN vendor_cooldowns.recovery_required OR hard_credential_failure THEN NULL
                ELSE NULL
            END
        WHERE vendor_id = credential;
    END IF;
END;
$$;

-- Heal any connection cooldown previously stuck in permanent recovery_required
-- solely due to transient 502/503/529, overload, or transport failures.
UPDATE vendor_cooldowns
SET recovery_required = FALSE,
    auto_recheck_state = 'idle',
    auto_recheck_blocked_reason = NULL
WHERE recovery_required = TRUE
  AND (
      (last_failure_kind = 'upstream_http_error' AND last_failure_http_status IN (502, 503, 529))
      OR last_failure_kind IN ('upstream_connection_error', 'overloaded')
  );
