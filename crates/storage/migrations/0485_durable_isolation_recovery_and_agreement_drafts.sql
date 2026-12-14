-- Durable credential failure isolation (AA1 .88 / X1 .81), credential-version-linked
-- incident retirement (AG1 .95 / 257-261), and agreement draft + account-level monthly
-- minimum spend commitments (AB1/AF1 / AH1 .98 / 262-265).
-- Purely additive and backward-compatible with prior gateway schemas.

-- 0. Exact dispatched-revision -> credential-version resolver using immutable
--    vendor_credential_versions intervals. Prevents late-arriving failures or
--    successes from a retired credential revision from isolating a newly rotated
--    key or clearing a newer key's open incident.
CREATE OR REPLACE FUNCTION niu_attempt_credential_version(p_vendor_id UUID, p_vendor_revision BIGINT)
RETURNS BIGINT LANGUAGE SQL STABLE AS $$
    SELECT vcv.effective_from_revision
    FROM vendor_credential_versions vcv
    WHERE vcv.vendor_id = p_vendor_id
      AND vcv.effective_from_revision <= p_vendor_revision
      AND (
          vcv.effective_until_revision IS NULL
          OR p_vendor_revision <= vcv.effective_until_revision
      )
    ORDER BY vcv.effective_from_revision DESC
    LIMIT 1
$$;

-- 1. Durable credential isolation state on vendor_cooldowns:
--    - HTTP 401 (authentication_rejected) isolates immediately on the first
--      confirmed pre-execution rejection for the CURRENT credential revision
--      instead of waiting for 3 failures.
--    - Repeated outage/connection failures isolate until verified recovery
--      evidence arrives (or the credential is rotated / admin clears it),
--      never re-admitting a dead source into live customer traffic merely
--      because a 60-second timer elapsed.
ALTER TABLE vendor_cooldowns
    ADD COLUMN IF NOT EXISTS isolated_credential_revision BIGINT,
    ADD COLUMN IF NOT EXISTS isolation_cause TEXT
        CHECK (
            isolation_cause IS NULL
            OR isolation_cause IN (
                'authentication_rejected',
                'repeated_upstream_failures',
                'retry_after',
                'manual'
            )
        ),
    ADD COLUMN IF NOT EXISTS requires_recovery_evidence BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN IF NOT EXISTS isolated_at TIMESTAMPTZ;

CREATE OR REPLACE FUNCTION niu_vendor_cooldown_active(p_vendor_id UUID)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1
        FROM vendor_cooldowns c
        JOIN vendors v ON v.id = c.vendor_id
        WHERE c.vendor_id = p_vendor_id
          AND (
              (
                  c.cooldown_until > statement_timestamp()
                  AND (
                      c.isolated_credential_revision IS NULL
                      OR c.isolated_credential_revision = v.credential_effective_revision
                  )
              )
              OR (
                  c.requires_recovery_evidence
                  AND c.isolated_credential_revision IS NOT NULL
                  AND c.isolated_credential_revision = v.credential_effective_revision
              )
          )
    )
$$;

-- 2. Extend vendor_model_health to record upstream 401 authentication rejections
--    and connection outages linked to credential_version so health records never
--    remain falsely `healthy 200` during auth/outage failures.
ALTER TABLE vendor_model_health
    DROP CONSTRAINT IF EXISTS vendor_model_health_status_check;

ALTER TABLE vendor_model_health
    ADD CONSTRAINT vendor_model_health_status_check
    CHECK (
        status IN (
            'healthy',
            'refused',
            'not_found',
            'region_unavailable',
            'auth_rejected',
            'connection_failed'
        )
    );

ALTER TABLE vendor_model_health
    ADD COLUMN IF NOT EXISTS credential_version BIGINT,
    ADD COLUMN IF NOT EXISTS requires_recovery_evidence BOOLEAN NOT NULL DEFAULT FALSE;

CREATE OR REPLACE FUNCTION niu_vendor_model_health_unhealthy(p_vendor_id UUID, p_model_alias TEXT)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1
        FROM vendor_model_health mh
        JOIN vendors v ON v.id = mh.vendor_id
        WHERE mh.vendor_id = p_vendor_id
          AND mh.model_alias = p_model_alias
          AND mh.status <> 'healthy'
          AND (
              mh.credential_version IS NULL
              OR mh.credential_version = v.credential_effective_revision
          )
          AND (
              mh.unhealthy_until > statement_timestamp()
              OR mh.requires_recovery_evidence
          )
    )
$$;

-- 3. Link connection_incidents to the exact dispatched credential_version and track
--    how each incident retired (credential replacement, verified readiness probe, or
--    live recovered request) so replacing a key retires stale replacement prompts
--    everywhere without losing historical attribution.
ALTER TABLE connection_incidents
    ADD COLUMN IF NOT EXISTS credential_version BIGINT,
    ADD COLUMN IF NOT EXISTS resolved_by_credential_revision BIGINT,
    ADD COLUMN IF NOT EXISTS resolution_kind TEXT
        CHECK (
            resolution_kind IS NULL
            OR resolution_kind IN (
                'recovered_request',
                'credential_replaced',
                'readiness_probe',
                'admin_cleared'
            )
        );

-- Relax the legacy 0413 CHECK ((resolved_at IS NULL) = (recovery_attempt_id IS NULL))
-- so incidents retired by credential replacement, verified readiness probes, or admin
-- clearance can be durably resolved without fabricating a recovery_attempt_id, while
-- still requiring an explicit resolution cause whenever resolved_at is non-null.
DO $$
DECLARE c_name TEXT;
BEGIN
    FOR c_name IN
        SELECT conname
        FROM pg_constraint
        WHERE conrelid = 'connection_incidents'::regclass
          AND contype = 'c'
          AND pg_get_constraintdef(oid) LIKE '%recovery_attempt_id%'
    LOOP
        EXECUTE format('ALTER TABLE connection_incidents DROP CONSTRAINT %I', c_name);
    END LOOP;
END $$;

ALTER TABLE connection_incidents
    ADD CONSTRAINT connection_incidents_resolution_check CHECK (
        (resolved_at IS NULL AND recovery_attempt_id IS NULL AND resolution_kind IS NULL)
        OR (
            resolved_at IS NOT NULL
            AND (
                recovery_attempt_id IS NOT NULL
                OR resolution_kind IN ('credential_replaced', 'readiness_probe', 'admin_cleared')
            )
        )
    );

-- Historical backfill: assign credential_version ONLY when every observation of
-- that incident maps unambiguously to one vendor_credential_versions interval.
-- Ambiguous or unlinked legacy incidents remain NULL rather than guessing.
UPDATE connection_incidents i
SET credential_version = resolved.ver
FROM (
    SELECT
        o.incident_id,
        MIN(niu_attempt_credential_version(ci.vendor_id, o.vendor_revision)) AS ver
    FROM connection_incident_observations o
    JOIN connection_incidents ci ON ci.id = o.incident_id
    WHERE ci.credential_version IS NULL
    GROUP BY o.incident_id
    HAVING COUNT(DISTINCT niu_attempt_credential_version(ci.vendor_id, o.vendor_revision)) = 1
       AND BOOL_AND(niu_attempt_credential_version(ci.vendor_id, o.vendor_revision) IS NOT NULL)
) resolved
WHERE i.id = resolved.incident_id
  AND i.credential_version IS NULL;

-- Retire any already-stale open incidents whose unambiguous credential_version
-- strictly precedes the vendor's current credential_effective_revision.
UPDATE connection_incidents i
SET resolved_at = COALESCE(v.credential_rotated_at, clock_timestamp()),
    resolved_by_credential_revision = v.credential_effective_revision,
    resolution_kind = 'credential_replaced'
FROM vendors v
WHERE v.id = i.vendor_id
  AND i.resolved_at IS NULL
  AND i.credential_version IS NOT NULL
  AND i.credential_version < v.credential_effective_revision;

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

    -- Match the attempt's dispatched vendor_revision to its exact credential
    -- version interval. A late failure from a superseded key MUST NEVER isolate
    -- or pollute cooldown state for the newly rotated credential.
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
    -- Re-verify current credential version under the cooldown row lock.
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
            END
        WHERE vendor_id = credential;
    END IF;
END;
$$;

CREATE OR REPLACE FUNCTION niu_record_connection_incident(p_attempt UUID)
RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE
    route RECORD;
    observed TIMESTAMPTZ;
    incident BIGINT;
    attempt_cred_rev BIGINT;
    retired_ts TIMESTAMPTZ;
BEGIN
    PERFORM id FROM attempts WHERE id = p_attempt FOR UPDATE;
    IF EXISTS (SELECT 1 FROM connection_incident_observations WHERE attempt_id = p_attempt) THEN RETURN; END IF;
    SELECT r.vendor_id, r.model_alias, r.vendor_revision, r.model_revision,
        v.credential_effective_revision AS current_cred_rev,
        v.credential_rotated_at AS current_rotated_at,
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
    JOIN vendors v ON v.id = r.vendor_id
    JOIN attempts a ON a.id = r.attempt_id
    JOIN request_failures f ON f.attempt_id = a.id
    WHERE a.id = p_attempt AND a.dispatched_at IS NOT NULL;
    IF route.cause IS NULL THEN RETURN; END IF;

    observed := clock_timestamp();
    attempt_cred_rev := niu_attempt_credential_version(route.vendor_id, route.vendor_revision);
    IF attempt_cred_rev IS NULL AND route.vendor_revision >= route.current_cred_rev THEN
        attempt_cred_rev := route.current_cred_rev;
    END IF;

    -- Late failure from an already-superseded credential revision: attach to that
    -- historical credential version's retired incident (or insert already retired)
    -- so audit observations are never lost and never reopen an action on the new key.
    IF (attempt_cred_rev IS NOT NULL AND attempt_cred_rev < route.current_cred_rev)
       OR (attempt_cred_rev IS NULL AND route.vendor_revision < route.current_cred_rev)
    THEN
        SELECT vcv.retired_at INTO retired_ts
        FROM vendor_credential_versions vcv
        WHERE vcv.vendor_id = route.vendor_id
          AND vcv.effective_from_revision = attempt_cred_rev;

        SELECT id INTO incident
        FROM connection_incidents
        WHERE vendor_id = route.vendor_id
          AND model_alias = route.model_alias
          AND cause = route.cause
          AND credential_version IS NOT DISTINCT FROM attempt_cred_rev
          AND resolved_at IS NOT NULL
        ORDER BY id DESC
        LIMIT 1
        FOR UPDATE;

        IF incident IS NOT NULL THEN
            UPDATE connection_incidents
            SET first_observed_at = LEAST(first_observed_at, observed),
                last_observed_at = GREATEST(last_observed_at, observed),
                observations = observations + 1
            WHERE id = incident;
        ELSE
            INSERT INTO connection_incidents(
                vendor_id, model_alias, cause, credential_version,
                first_observed_at, last_observed_at,
                resolved_at, resolved_by_credential_revision, resolution_kind
            )
            VALUES(
                route.vendor_id, route.model_alias, route.cause, attempt_cred_rev,
                observed, observed,
                COALESCE(retired_ts, route.current_rotated_at, observed),
                route.current_cred_rev,
                'credential_replaced'
            )
            RETURNING id INTO incident;
        END IF;

        INSERT INTO connection_incident_observations(attempt_id, incident_id, vendor_revision, model_revision, observed_at)
        VALUES(p_attempt, incident, route.vendor_revision, route.model_revision, observed);
        RETURN;
    END IF;

    -- Retire any lingering open incident from a strictly older credential version
    -- before inserting/merging an active incident for the current credential version.
    UPDATE connection_incidents
    SET resolved_at = COALESCE(route.current_rotated_at, observed),
        resolved_by_credential_revision = route.current_cred_rev,
        resolution_kind = 'credential_replaced'
    WHERE vendor_id = route.vendor_id
      AND model_alias = route.model_alias
      AND cause = route.cause
      AND resolved_at IS NULL
      AND credential_version IS NOT NULL
      AND attempt_cred_rev IS NOT NULL
      AND credential_version < attempt_cred_rev;

    INSERT INTO connection_incidents(
        vendor_id, model_alias, cause, credential_version, first_observed_at, last_observed_at
    )
    VALUES(route.vendor_id, route.model_alias, route.cause, attempt_cred_rev, observed, observed)
    ON CONFLICT(vendor_id, model_alias, cause) WHERE resolved_at IS NULL
    DO UPDATE SET
        credential_version = COALESCE(connection_incidents.credential_version, EXCLUDED.credential_version),
        first_observed_at = LEAST(connection_incidents.first_observed_at, EXCLUDED.first_observed_at),
        last_observed_at = GREATEST(connection_incidents.last_observed_at, EXCLUDED.last_observed_at),
        observations = connection_incidents.observations + 1
    RETURNING id INTO incident;
    INSERT INTO connection_incident_observations(attempt_id, incident_id, vendor_revision, model_revision, observed_at)
    VALUES(p_attempt, incident, route.vendor_revision, route.model_revision, observed);
END;
$$;

CREATE OR REPLACE FUNCTION niu_resolve_connection_incidents(p_attempt UUID)
RETURNS VOID LANGUAGE plpgsql AS $$
DECLARE
    success RECORD;
    attempt_cred_rev BIGINT;
BEGIN
    SELECT r.vendor_id, r.model_alias, r.vendor_revision, r.model_revision,
           v.credential_effective_revision AS current_cred_rev,
           a.dispatched_at
    INTO success
    FROM attempts a
    JOIN managed_attempt_routes r ON r.attempt_id = a.id
    JOIN vendors v ON v.id = r.vendor_id AND v.revision = r.vendor_revision AND v.enabled
    JOIN vendor_models m ON m.alias = r.model_alias AND m.vendor_id = r.vendor_id AND m.revision = r.model_revision AND m.enabled
    JOIN request_timings t ON t.attempt_id = a.id
    WHERE a.id = p_attempt
      AND a.execution = 'confirmed_completed'
      AND t.complete
      AND t.http_status BETWEEN 200 AND 299
      AND NOT EXISTS (SELECT 1 FROM request_failures f WHERE f.attempt_id = a.id)
    FOR SHARE OF v, m;
    IF success.dispatched_at IS NULL THEN RETURN; END IF;

    attempt_cred_rev := niu_attempt_credential_version(success.vendor_id, success.vendor_revision);
    IF attempt_cred_rev IS NULL AND success.vendor_revision >= success.current_cred_rev THEN
        attempt_cred_rev := success.current_cred_rev;
    END IF;
    IF attempt_cred_rev IS NULL THEN
        RETURN;
    END IF;

    UPDATE connection_incidents i
    SET resolved_at = clock_timestamp(),
        recovery_attempt_id = p_attempt,
        resolved_by_credential_revision = attempt_cred_rev,
        resolution_kind = COALESCE(i.resolution_kind, 'recovered_request')
    WHERE i.vendor_id = success.vendor_id
      AND i.model_alias = success.model_alias
      AND i.resolved_at IS NULL
      AND i.last_observed_at < success.dispatched_at
      AND (
          i.credential_version = attempt_cred_rev
          OR (
              i.credential_version IS NULL
              AND attempt_cred_rev = success.current_cred_rev
          )
      )
      AND NOT EXISTS (
          SELECT 1 FROM connection_incident_observations o
          WHERE o.incident_id = i.id
            AND (o.vendor_revision > success.vendor_revision OR o.model_revision > success.model_revision)
      );
END;
$$;

-- 4. Procurement agreement drafts & account-level monthly minimum commitments (AH1 .98).
--    Unresolved or incomplete clauses can ONLY be stored as `status = 'draft'`,
--    never activating or superseding the active/scheduled procurement agreements.
ALTER TABLE provider_procurement_terms
    DROP CONSTRAINT IF EXISTS provider_procurement_terms_status_check;

ALTER TABLE provider_procurement_terms
    ADD CONSTRAINT provider_procurement_terms_status_check
    CHECK (status IN ('draft', 'active', 'superseded', 'revoked'));

ALTER TABLE provider_procurement_terms
    DROP CONSTRAINT IF EXISTS provider_procurement_terms_basis_kind_check;

ALTER TABLE provider_procurement_terms
    ADD CONSTRAINT provider_procurement_terms_basis_kind_check
    CHECK (
        basis_kind IN (
            'discount_off_official',
            'official_list',
            'fixed_net_rate',
            'internal_operating',
            'unresolved_draft'
        )
    );

ALTER TABLE provider_procurement_terms
    ADD COLUMN IF NOT EXISTS monthly_minimum_spend_nanos BIGINT
        CHECK (monthly_minimum_spend_nanos IS NULL OR monthly_minimum_spend_nanos >= 0),
    ADD COLUMN IF NOT EXISTS monthly_minimum_currency TEXT
        CHECK (monthly_minimum_currency IS NULL OR char_length(monthly_minimum_currency) = 3),
    ADD COLUMN IF NOT EXISTS monthly_minimum_basis TEXT
        CHECK (
            monthly_minimum_basis IS NULL
            OR monthly_minimum_basis IN ('post_discount_account_aggregate')
        ),
    ADD COLUMN IF NOT EXISTS unresolved_qualifiers JSONB NOT NULL DEFAULT '[]'::jsonb;

CREATE INDEX IF NOT EXISTS idx_provider_procurement_terms_draft
    ON provider_procurement_terms (provider_id, account_scope_key, created_at DESC)
    WHERE status = 'draft';
