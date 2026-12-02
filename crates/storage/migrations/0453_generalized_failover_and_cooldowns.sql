-- Generalize safe pre-execution failover, passive credential cooldowns, and
-- authentication-rejection connection incidents across all managed text Providers
-- and all 4 native text protocols (Chat, Responses, Messages, GenerateContent).
-- Preserves all historical v1 policy revisions and strict nonexecution invariants.

ALTER TABLE managed_attempt_routes
    DROP CONSTRAINT IF EXISTS managed_attempt_routes_nonexecution_policy_check;
ALTER TABLE managed_attempt_routes
    ADD CONSTRAINT managed_attempt_routes_nonexecution_policy_check CHECK (
        nonexecution_policy IN (
            'openrouter-text-auth-rejection-v1',
            'gateway-safe-preexecution-v2'
        )
    );

ALTER TABLE gateway_retry_policies
    DROP CONSTRAINT IF EXISTS gateway_retry_policies_policy_revision_check;
ALTER TABLE gateway_retry_policies
    ADD CONSTRAINT gateway_retry_policies_policy_revision_check CHECK (
        policy_revision IN (
            'openrouter-chat-auth-rejection-v1',
            'openrouter-responses-auth-rejection-v1',
            'gateway-chat-failover-v2',
            'gateway-responses-failover-v2',
            'gateway-messages-failover-v2',
            'gateway-content-failover-v2'
        )
    );

-- Passive circuit-breaker cooldown: 3 confirmed pre-execution failures
-- (HTTP 401/429/502/503/529 or TCP/DNS connect failure) within 60 seconds
-- pause new selection for that credential for 60 seconds. Uncertain execution
-- (timeouts, mid-stream disconnects, async media) never counts.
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
          (f.kind = 'upstream_http_error' AND f.upstream_http_status IN (401, 429, 502, 503, 529))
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

-- Record authentication_rejected incidents across all managed text Providers.
CREATE OR REPLACE FUNCTION niu_record_connection_incident(p_attempt UUID)
RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE route RECORD; observed TIMESTAMPTZ; incident BIGINT;
BEGIN
    PERFORM id FROM attempts WHERE id = p_attempt FOR UPDATE;
    IF EXISTS (SELECT 1 FROM connection_incident_observations WHERE attempt_id = p_attempt) THEN RETURN; END IF;
    SELECT r.vendor_id, r.model_alias, r.vendor_revision, r.model_revision,
        CASE
            WHEN f.kind = 'upstream_account_restricted' AND f.upstream_http_status = 403 THEN 'account_restricted'
            WHEN f.kind = 'upstream_http_error' AND f.upstream_http_status = 401
              AND r.nonexecution_policy IN (
                  'openrouter-text-auth-rejection-v1',
                  'gateway-safe-preexecution-v2'
              )
              AND a.execution = 'confirmed_not_executed' THEN 'authentication_rejected'
        END AS cause INTO route
    FROM managed_attempt_routes r
    JOIN attempts a ON a.id = r.attempt_id
    JOIN request_failures f ON f.attempt_id = a.id
    WHERE a.id = p_attempt AND a.dispatched_at IS NOT NULL;
    IF route.cause IS NULL THEN RETURN; END IF;
    observed := clock_timestamp();
    INSERT INTO connection_incidents(vendor_id, model_alias, cause, first_observed_at, last_observed_at)
    VALUES(route.vendor_id, route.model_alias, route.cause, observed, observed)
    ON CONFLICT(vendor_id, model_alias, cause) WHERE resolved_at IS NULL
    DO UPDATE SET
        first_observed_at = LEAST(connection_incidents.first_observed_at, EXCLUDED.first_observed_at),
        last_observed_at = GREATEST(connection_incidents.last_observed_at, EXCLUDED.last_observed_at),
        observations = connection_incidents.observations + 1
    RETURNING id INTO incident;
    INSERT INTO connection_incident_observations(attempt_id, incident_id, vendor_revision, model_revision, observed_at)
    VALUES(p_attempt, incident, route.vendor_revision, route.model_revision, observed);
END;
$$;
