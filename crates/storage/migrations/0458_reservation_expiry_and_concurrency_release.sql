-- Release cancelled or stale (>10 minutes) text inference reservations and exclude
-- failed (including response_stream_cancelled) or stale (>10 minutes) attempts from
-- API key concurrency limits.

-- Returns true when an uncertain text inference reservation is releasable because
-- the client cancelled the stream without provider-reported usage, or because the
-- uncompleted text attempt has exceeded the 10-minute (600s) staleness TTL.
-- Async media attempts are governed by media recovery polling and never expire here.
CREATE OR REPLACE FUNCTION niu_text_reservation_expired_or_cancelled(
    p_attempt_id UUID,
    p_reservation_created_at TIMESTAMPTZ,
    p_as_of TIMESTAMPTZ DEFAULT clock_timestamp()
) RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1
        FROM attempts a
        LEFT JOIN request_failures rf ON rf.attempt_id = a.id
        WHERE a.id = p_attempt_id
          AND a.execution = 'may_have_executed'
          AND a.completed_at IS NULL
          AND a.usage_confidence = 'unknown'
          AND NOT EXISTS (SELECT 1 FROM media_recovery_routes m WHERE m.attempt_id = a.id)
          AND NOT EXISTS (SELECT 1 FROM customer_media_attempt_pricing mp WHERE mp.attempt_id = a.id)
          AND NOT EXISTS (SELECT 1 FROM customer_unit_media_attempt_tariffs um WHERE um.attempt_id = a.id)
          AND NOT EXISTS (SELECT 1 FROM customer_charges c WHERE c.attempt_id = a.id)
          AND NOT EXISTS (
              SELECT 1 FROM customer_balance_entries e
              WHERE e.attempt_id = a.id AND e.kind = 'charge'
          )
          AND (
              rf.kind = 'response_stream_cancelled'
              OR GREATEST(
                  COALESCE(p_reservation_created_at, a.dispatched_at, a.created_at),
                  COALESCE(rf.recorded_at, p_reservation_created_at, a.dispatched_at, a.created_at)
              ) <= p_as_of - INTERVAL '10 minutes'
          )
    );
$$;

-- Permit terminal reservation release for cancelled or stale (>10 min) uncertain
-- text attempts alongside confirmed_not_executed and posted charges.
CREATE OR REPLACE FUNCTION protect_customer_balance_reservation() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        RAISE EXCEPTION 'customer reservations cannot be deleted';
    END IF;
    IF ROW(NEW.attempt_id, NEW.organization_id, NEW.account_id, NEW.currency, NEW.amount_nanos, NEW.created_at)
        IS DISTINCT FROM ROW(OLD.attempt_id, OLD.organization_id, OLD.account_id, OLD.currency, OLD.amount_nanos, OLD.created_at)
        OR OLD.released_at IS NOT NULL OR NEW.released_at IS NULL THEN
        RAISE EXCEPTION 'only a terminal reservation release is permitted';
    END IF;
    IF NOT EXISTS (
        SELECT 1 FROM attempts a
        WHERE a.id = OLD.attempt_id
          AND (
              a.execution IN ('not_sent', 'confirmed_not_executed')
              OR niu_text_reservation_expired_or_cancelled(OLD.attempt_id, OLD.created_at, clock_timestamp())
              OR EXISTS (
                  SELECT 1 FROM (
                      SELECT organization_id, project_id, attempt_id, currency, amount_nanos FROM customer_charges
                      UNION ALL
                      SELECT organization_id, project_id, attempt_id, currency, amount_nanos FROM customer_media_charges
                  ) c
                  WHERE c.attempt_id = a.id
                    AND c.organization_id = OLD.organization_id
                    AND c.project_id = a.project_id
                    AND c.currency = OLD.currency
                    AND (
                        c.amount_nanos = 0
                        OR EXISTS (
                            SELECT 1 FROM customer_balance_entries e
                            WHERE e.attempt_id = c.attempt_id
                              AND e.kind = 'charge'
                              AND e.organization_id = c.organization_id
                              AND e.project_id = c.project_id
                              AND e.account_id = OLD.account_id
                              AND e.currency = c.currency
                              AND e.amount_nanos = -c.amount_nanos
                        )
                    )
              )
          )
    ) THEN
        RAISE EXCEPTION 'unposted customer liability cannot be released';
    END IF;
    RETURN NEW;
END;
$$;

CREATE OR REPLACE FUNCTION niu_customer_account_outstanding(
    p_account UUID,
    p_exclude_attempt UUID DEFAULT NULL
) RETURNS NUMERIC LANGUAGE sql VOLATILE AS $$
    SELECT COALESCE(SUM(GREATEST(r.amount_nanos, COALESCE(m.amount_nanos, 0))), 0)
    FROM customer_balance_reservations r
    LEFT JOIN customer_media_charges m ON m.attempt_id = r.attempt_id
    WHERE r.account_id = p_account
      AND r.released_at IS NULL
      AND (p_exclude_attempt IS NULL OR r.attempt_id <> p_exclude_attempt)
      AND NOT EXISTS (
          SELECT 1 FROM customer_balance_entries e
          WHERE e.attempt_id = r.attempt_id AND e.kind = 'charge'
      )
      AND NOT niu_text_reservation_expired_or_cancelled(r.attempt_id, r.created_at, clock_timestamp())
$$;

CREATE OR REPLACE FUNCTION niu_customer_workspace_committed(
    p_organization UUID,
    p_project UUID,
    p_account UUID
) RETURNS NUMERIC LANGUAGE sql VOLATILE AS $$
    SELECT COALESCE((
        SELECT -SUM(e.amount_nanos) FROM customer_balance_entries e
        WHERE e.organization_id = p_organization
          AND e.project_id = p_project
          AND e.account_id = p_account
          AND e.kind = 'charge'
    ), 0)
    - COALESCE((
        SELECT SUM(r.amount_nanos) FROM customer_balance_entries r
        JOIN customer_balance_entries c ON c.id = r.reverses_entry_id
        WHERE r.account_id = p_account
          AND r.kind = 'refund'
          AND c.organization_id = p_organization
          AND c.project_id = p_project
          AND c.kind = 'charge'
    ), 0)
    + COALESCE((
        SELECT SUM(GREATEST(r.amount_nanos, COALESCE(m.amount_nanos, 0)))
        FROM customer_balance_reservations r
        LEFT JOIN customer_media_charges m ON m.attempt_id = r.attempt_id
        JOIN customer_attempt_balance_accounts b ON b.attempt_id = r.attempt_id
        WHERE b.organization_id = p_organization
          AND b.project_id = p_project
          AND r.account_id = p_account
          AND r.released_at IS NULL
          AND NOT EXISTS (
              SELECT 1 FROM customer_balance_entries e
              WHERE e.attempt_id = r.attempt_id AND e.kind = 'charge'
          )
          AND NOT niu_text_reservation_expired_or_cancelled(r.attempt_id, r.created_at, clock_timestamp())
    ), 0)
$$;

CREATE OR REPLACE FUNCTION niu_customer_key_committed(
    p_root UUID,
    p_account UUID
) RETURNS NUMERIC LANGUAGE sql VOLATILE AS $$
    WITH root_keys AS MATERIALIZED (
        SELECT organization_id, project_id, id
        FROM api_keys
        WHERE spending_root_id = p_root
    ),
    root_attempts AS MATERIALIZED (
        SELECT a.id AS attempt_id
        FROM root_keys k
        JOIN attempts a
          ON a.api_key_id = k.id
         AND a.organization_id = k.organization_id
         AND a.project_id = k.project_id
        UNION
        SELECT a.id AS attempt_id
        FROM root_keys k
        JOIN inspected_guardrail_bindings b ON b.key_id = k.id
        JOIN attempts a
          ON a.id = b.attempt_id
         AND a.organization_id = k.organization_id
         AND a.project_id = k.project_id
        UNION
        SELECT a.id AS attempt_id
        FROM root_keys k
        JOIN gateway_retry_policies rp ON rp.key_id = k.id
        JOIN attempts a
          ON a.operation_id = rp.operation_id
         AND a.organization_id = k.organization_id
         AND a.project_id = k.project_id
    )
    SELECT COALESCE((
        SELECT -SUM(e.amount_nanos)
        FROM root_attempts ra
        JOIN customer_balance_entries e ON e.attempt_id = ra.attempt_id
        WHERE e.account_id = p_account
          AND e.kind = 'charge'
    ), 0)
    - COALESCE((
        SELECT SUM(r.amount_nanos)
        FROM root_attempts ra
        JOIN customer_balance_entries c ON c.attempt_id = ra.attempt_id
        JOIN customer_balance_entries r ON r.reverses_entry_id = c.id
        WHERE c.account_id = p_account
          AND c.kind = 'charge'
          AND r.account_id = p_account
          AND r.kind = 'refund'
    ), 0)
    + COALESCE((
        SELECT SUM(GREATEST(r.amount_nanos, COALESCE(m.amount_nanos, 0)))
        FROM root_attempts ra
        JOIN customer_balance_reservations r ON r.attempt_id = ra.attempt_id
        LEFT JOIN customer_media_charges m ON m.attempt_id = r.attempt_id
        WHERE r.account_id = p_account
          AND r.released_at IS NULL
          AND NOT EXISTS (
              SELECT 1 FROM customer_balance_entries e
              WHERE e.attempt_id = r.attempt_id AND e.kind = 'charge'
          )
          AND NOT niu_text_reservation_expired_or_cancelled(r.attempt_id, r.created_at, clock_timestamp())
    ), 0)
$$;

CREATE OR REPLACE FUNCTION niu_customer_unit_workspace_committed(
    p_organization UUID,
    p_project UUID,
    p_exclude_attempt UUID DEFAULT NULL
) RETURNS NUMERIC LANGUAGE sql VOLATILE AS $$
    SELECT COALESCE((
        SELECT SUM(s.charged_atoms)
        FROM customer_unit_reservations r
        JOIN customer_unit_resolutions s ON s.attempt_id = r.attempt_id
        WHERE r.organization_id = p_organization
          AND r.project_id = p_project
          AND (p_exclude_attempt IS NULL OR r.attempt_id <> p_exclude_attempt)
          AND s.kind = 'charge'
    ), 0)
    - COALESCE((
        SELECT SUM(rest.end_atom - rest.first_atom)
        FROM customer_unit_reservations r
        JOIN customer_unit_resolutions s ON s.attempt_id = r.attempt_id
        JOIN customer_unit_restorations rest ON rest.attempt_id = s.attempt_id
        WHERE r.organization_id = p_organization
          AND r.project_id = p_project
          AND (p_exclude_attempt IS NULL OR r.attempt_id <> p_exclude_attempt)
          AND s.kind = 'charge'
    ), 0)
    + COALESCE((
        SELECT SUM(GREATEST(
            r.maximum_atoms::numeric + COALESCE(e.additional_atoms, 0),
            COALESCE(c.charged_atoms, mc.charged_atoms, 0)::numeric
        ))
        FROM customer_unit_reservations r
        LEFT JOIN customer_unit_reservation_extensions e ON e.attempt_id = r.attempt_id
        LEFT JOIN customer_unit_text_charges c ON c.attempt_id = r.attempt_id
        LEFT JOIN customer_unit_media_charges mc ON mc.attempt_id = r.attempt_id
        WHERE r.organization_id = p_organization
          AND r.project_id = p_project
          AND (p_exclude_attempt IS NULL OR r.attempt_id <> p_exclude_attempt)
          AND NOT EXISTS (
              SELECT 1 FROM customer_unit_resolutions s
              WHERE s.attempt_id = r.attempt_id
          )
          AND NOT niu_text_reservation_expired_or_cancelled(r.attempt_id, r.created_at, clock_timestamp())
    ), 0)
$$;

CREATE OR REPLACE FUNCTION niu_customer_unit_key_committed(
    p_organization UUID,
    p_project UUID,
    p_root UUID,
    p_exclude_attempt UUID DEFAULT NULL
) RETURNS NUMERIC LANGUAGE sql VOLATILE AS $$
    WITH root_keys AS MATERIALIZED (
        SELECT organization_id, project_id, id
        FROM api_keys
        WHERE organization_id = p_organization
          AND project_id = p_project
          AND spending_root_id = p_root
    ),
    root_attempts AS MATERIALIZED (
        SELECT a.id AS attempt_id
        FROM root_keys k
        JOIN attempts a
          ON a.api_key_id = k.id
         AND a.organization_id = k.organization_id
         AND a.project_id = k.project_id
        UNION
        SELECT a.id AS attempt_id
        FROM root_keys k
        JOIN inspected_guardrail_bindings b ON b.key_id = k.id
        JOIN attempts a
          ON a.id = b.attempt_id
         AND a.organization_id = k.organization_id
         AND a.project_id = k.project_id
        UNION
        SELECT a.id AS attempt_id
        FROM root_keys k
        JOIN gateway_retry_policies rp ON rp.key_id = k.id
        JOIN attempts a
          ON a.operation_id = rp.operation_id
         AND a.organization_id = k.organization_id
         AND a.project_id = k.project_id
    )
    SELECT COALESCE((
        SELECT SUM(s.charged_atoms)
        FROM root_attempts ra
        JOIN customer_unit_reservations r ON r.attempt_id = ra.attempt_id
        JOIN customer_unit_resolutions s ON s.attempt_id = r.attempt_id
        WHERE r.organization_id = p_organization
          AND r.project_id = p_project
          AND (p_exclude_attempt IS NULL OR r.attempt_id <> p_exclude_attempt)
          AND s.kind = 'charge'
    ), 0)
    - COALESCE((
        SELECT SUM(rest.end_atom - rest.first_atom)
        FROM root_attempts ra
        JOIN customer_unit_reservations r ON r.attempt_id = ra.attempt_id
        JOIN customer_unit_resolutions s ON s.attempt_id = r.attempt_id
        JOIN customer_unit_restorations rest ON rest.attempt_id = s.attempt_id
        WHERE r.organization_id = p_organization
          AND r.project_id = p_project
          AND (p_exclude_attempt IS NULL OR r.attempt_id <> p_exclude_attempt)
          AND s.kind = 'charge'
    ), 0)
    + COALESCE((
        SELECT SUM(GREATEST(
            r.maximum_atoms::numeric + COALESCE(e.additional_atoms, 0),
            COALESCE(c.charged_atoms, mc.charged_atoms, 0)::numeric
        ))
        FROM root_attempts ra
        JOIN customer_unit_reservations r ON r.attempt_id = ra.attempt_id
        LEFT JOIN customer_unit_reservation_extensions e ON e.attempt_id = r.attempt_id
        LEFT JOIN customer_unit_text_charges c ON c.attempt_id = r.attempt_id
        LEFT JOIN customer_unit_media_charges mc ON mc.attempt_id = r.attempt_id
        WHERE r.organization_id = p_organization
          AND r.project_id = p_project
          AND (p_exclude_attempt IS NULL OR r.attempt_id <> p_exclude_attempt)
          AND NOT EXISTS (
              SELECT 1 FROM customer_unit_resolutions s
              WHERE s.attempt_id = r.attempt_id
          )
          AND NOT niu_text_reservation_expired_or_cancelled(r.attempt_id, r.created_at, clock_timestamp())
    ), 0)
$$;

-- Exclude ANY recorded failure (including response_stream_cancelled) and any
-- uncompleted attempt older than 10 minutes from API key concurrency occupancy.
CREATE OR REPLACE FUNCTION niu_enforce_key_concurrency() RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE
    root UUID;
    maximum BIGINT;
    running BIGINT;
BEGIN
    IF NEW.dispatched_at IS NULL OR (TG_OP = 'UPDATE' AND OLD.dispatched_at IS NOT NULL) THEN
        RETURN NEW;
    END IF;
    SELECT spending_root_id INTO root FROM api_keys WHERE id = NEW.api_key_id;
    IF root IS NULL THEN
        RETURN NEW;
    END IF;
    SELECT max_concurrent_requests INTO maximum FROM key_concurrency_limits
        WHERE spending_root_id = root FOR UPDATE;
    IF NOT FOUND OR maximum IS NULL THEN
        RETURN NEW;
    END IF;
    SELECT count(*) INTO running FROM attempts a JOIN api_keys k ON k.id = a.api_key_id
        WHERE k.spending_root_id = root AND a.id <> NEW.id
          AND a.dispatched_at IS NOT NULL AND a.execution = 'may_have_executed'
          AND a.completed_at IS NULL
          AND a.dispatched_at > clock_timestamp() - INTERVAL '10 minutes'
          AND NOT EXISTS (
              SELECT 1 FROM request_failures rf
              WHERE rf.attempt_id = a.id
          );
    IF running >= maximum THEN
        RAISE EXCEPTION 'API key concurrent request limit reached' USING ERRCODE = 'P0021';
    END IF;
    RETURN NEW;
END;
$$;
