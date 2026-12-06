-- Exclude upstream HTTP 429 (rate_limit_exceeded) from triggering passive
-- connection-wide credential cooldowns. Upstream 429s are commonly per-model
-- or short burst limits; pausing the entire Provider credential for 60s turns
-- healthy sibling models into HTTP 503 upstream_credential_cooldown failures.
-- Retain passive cooldowns for credential/payment/outage refusals
-- (HTTP 401/402/502/503/529) and TCP/DNS connection errors.
CREATE OR REPLACE FUNCTION niu_record_vendor_safe_failure(failed_attempt UUID)
RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE credential UUID; observed TIMESTAMPTZ;
BEGIN
    SELECT r.vendor_id INTO credential
    FROM managed_attempt_routes r
    JOIN attempts a ON a.id = r.attempt_id
    JOIN request_failures f ON f.attempt_id = a.id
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
