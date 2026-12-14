-- AO1 (.107): Durable bounded revalidation schedule and single-active-lease
-- coordination for isolated upstream credentials.
-- Purely additive and upgrade-safe on existing 0480..0485 databases.

ALTER TABLE vendor_cooldowns
    ADD COLUMN IF NOT EXISTS revalidation_next_check_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS revalidation_attempts INTEGER NOT NULL DEFAULT 0
        CHECK (revalidation_attempts >= 0),
    ADD COLUMN IF NOT EXISTS revalidation_lease_owner TEXT,
    ADD COLUMN IF NOT EXISTS revalidation_lease_until TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS last_revalidation_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS last_revalidation_outcome TEXT;

CREATE INDEX IF NOT EXISTS vendor_cooldowns_revalidation_due_idx
    ON vendor_cooldowns (revalidation_next_check_at)
    WHERE requires_recovery_evidence = TRUE AND revalidation_next_check_at IS NOT NULL;

-- Backfill already-isolated active credentials on upgraded databases so
-- bounded automatic revalidation begins immediately after restart without
-- requiring operator intervention or duplicate key entry.
UPDATE vendor_cooldowns c
SET revalidation_next_check_at = clock_timestamp()
FROM vendors v
WHERE v.id = c.vendor_id
  AND v.enabled
  AND octet_length(v.credential_ciphertext) > 0
  AND c.requires_recovery_evidence = TRUE
  AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision
  AND c.revalidation_next_check_at IS NULL;

-- Extend safe-failure isolation so entering requires_recovery_evidence schedules
-- the initial bounded automatic revalidation (30s) on the exact isolated
-- credential version without overriding an already-scheduled retry for that version.
CREATE OR REPLACE FUNCTION niu_record_vendor_safe_failure(failed_attempt UUID)
RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE
    credential UUID;
    dispatched_rev BIGINT;
    attempt_cred_rev BIGINT;
    current_cred_rev BIGINT;
    failure_kind TEXT;
    http_status SMALLINT;
    observed TIMESTAMPTZ;
    immediate_auth_isolation BOOLEAN;
BEGIN
    SELECT r.vendor_id, r.vendor_revision, v.credential_effective_revision, f.kind, f.upstream_http_status
    INTO credential, dispatched_rev, current_cred_rev, failure_kind, http_status
    FROM managed_attempt_routes r
    JOIN vendors v ON v.id = r.vendor_id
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

    attempt_cred_rev := niu_attempt_credential_version(credential, dispatched_rev);
    IF attempt_cred_rev IS NULL THEN
        IF dispatched_rev < current_cred_rev THEN
            RETURN;
        END IF;
        attempt_cred_rev := current_cred_rev;
    END IF;
    IF attempt_cred_rev <> current_cred_rev THEN
        RETURN;
    END IF;

    INSERT INTO vendor_cooldowns(vendor_id) VALUES(credential) ON CONFLICT DO NOTHING;
    PERFORM vendor_id FROM vendor_cooldowns WHERE vendor_id = credential FOR UPDATE;
    SELECT v.credential_effective_revision INTO current_cred_rev
    FROM vendors v WHERE v.id = credential;
    IF attempt_cred_rev IS DISTINCT FROM current_cred_rev THEN
        RETURN;
    END IF;

    observed := clock_timestamp();
    DELETE FROM vendor_cooldown_failures
    WHERE vendor_id = credential AND recorded_at <= observed - INTERVAL '60 seconds';
    INSERT INTO vendor_cooldown_failures(attempt_id, vendor_id, recorded_at)
    VALUES(failed_attempt, credential, observed) ON CONFLICT DO NOTHING;
    IF NOT FOUND THEN RETURN; END IF;

    immediate_auth_isolation := (failure_kind = 'upstream_http_error' AND http_status = 401);
    IF immediate_auth_isolation THEN
        UPDATE vendor_cooldowns
        SET cooldown_until = GREATEST(COALESCE(cooldown_until, observed), observed + INTERVAL '60 seconds'),
            isolated_credential_revision = attempt_cred_rev,
            isolation_cause = 'authentication_rejected',
            requires_recovery_evidence = TRUE,
            isolated_at = CASE
                WHEN isolated_credential_revision = attempt_cred_rev THEN COALESCE(isolated_at, observed)
                ELSE observed
            END,
            revalidation_next_check_at = CASE
                WHEN isolated_credential_revision = attempt_cred_rev
                     AND revalidation_next_check_at IS NOT NULL THEN revalidation_next_check_at
                ELSE observed + INTERVAL '30 seconds'
            END,
            revalidation_attempts = CASE
                WHEN isolated_credential_revision = attempt_cred_rev THEN revalidation_attempts
                ELSE 0
            END,
            revalidation_lease_owner = CASE
                WHEN isolated_credential_revision = attempt_cred_rev THEN revalidation_lease_owner
                ELSE NULL
            END,
            revalidation_lease_until = CASE
                WHEN isolated_credential_revision = attempt_cred_rev THEN revalidation_lease_until
                ELSE NULL
            END
        WHERE vendor_id = credential;
    ELSIF (
        SELECT count(*) FROM vendor_cooldown_failures
        WHERE vendor_id = credential AND recorded_at > observed - INTERVAL '60 seconds'
    ) >= 3 THEN
        UPDATE vendor_cooldowns
        SET cooldown_until = GREATEST(COALESCE(cooldown_until, observed), observed + INTERVAL '60 seconds'),
            isolated_credential_revision = attempt_cred_rev,
            isolation_cause = 'repeated_upstream_failures',
            requires_recovery_evidence = TRUE,
            isolated_at = CASE
                WHEN isolated_credential_revision = attempt_cred_rev THEN COALESCE(isolated_at, observed)
                ELSE observed
            END,
            revalidation_next_check_at = CASE
                WHEN isolated_credential_revision = attempt_cred_rev
                     AND revalidation_next_check_at IS NOT NULL THEN revalidation_next_check_at
                ELSE observed + INTERVAL '30 seconds'
            END,
            revalidation_attempts = CASE
                WHEN isolated_credential_revision = attempt_cred_rev THEN revalidation_attempts
                ELSE 0
            END,
            revalidation_lease_owner = CASE
                WHEN isolated_credential_revision = attempt_cred_rev THEN revalidation_lease_owner
                ELSE NULL
            END,
            revalidation_lease_until = CASE
                WHEN isolated_credential_revision = attempt_cred_rev THEN revalidation_lease_until
                ELSE NULL
            END
        WHERE vendor_id = credential;
    END IF;
END;
$$;
