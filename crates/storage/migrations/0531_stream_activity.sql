-- An active text stream extends its existing hold. This is neither usage
-- evidence nor a new reservation. Short requests never write this table.
CREATE TABLE text_stream_activity (
    attempt_id uuid PRIMARY KEY REFERENCES attempts(id) ON DELETE CASCADE,
    last_seen timestamptz NOT NULL
);

CREATE INDEX text_stream_activity_expiry ON text_stream_activity(last_seen);

CREATE FUNCTION niu_text_active(id uuid, dispatched timestamptz, as_of timestamptz)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT dispatched > as_of - interval '10 minutes'
        OR EXISTS (SELECT FROM text_stream_activity s
                   WHERE s.attempt_id = id AND s.last_seen > as_of - interval '10 minutes')
$$;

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
                  (SELECT s.last_seen FROM text_stream_activity s WHERE s.attempt_id = a.id),
                  COALESCE(p_reservation_created_at, a.dispatched_at, a.created_at),
                  COALESCE(rf.recorded_at, p_reservation_created_at, a.dispatched_at, a.created_at)
              ) <= p_as_of - INTERVAL '10 minutes'
          )
    );
$$;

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
          AND niu_text_active(a.id, a.dispatched_at, clock_timestamp())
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

CREATE OR REPLACE FUNCTION niu_request_failure_releases_tpm_immediately(
    p_kind TEXT,
    p_status SMALLINT,
    p_phase TEXT
) RETURNS BOOLEAN LANGUAGE SQL IMMUTABLE AS $$
    SELECT (p_kind = 'upstream_http_error' AND p_status IN (400, 401, 402, 403, 404, 405, 413, 422, 429, 451))
        OR p_kind IN ('upstream_region_unavailable', 'upstream_account_restricted')
        OR (p_kind = 'upstream_connection_error' AND COALESCE(p_phase, 'connection') = 'connection')
        OR (p_kind = 'upstream_timeout' AND p_phase = 'connection');
$$;

CREATE OR REPLACE FUNCTION niu_key_token_budget(root UUID, excluded UUID, as_of TIMESTAMPTZ)
RETURNS TABLE(known_tokens NUMERIC, reserved_tokens NUMERIC, unbounded_requests BIGINT)
LANGUAGE SQL STABLE AS $$
    SELECT
        COALESCE((
            SELECT sum(a.prompt_tokens::numeric + a.completion_tokens::numeric)
            FROM api_keys k
            JOIN attempts a ON a.api_key_id = k.id
            WHERE k.spending_root_id = root
              AND (excluded IS NULL OR a.id <> excluded)
              AND a.dispatched_at IS NOT NULL
              AND a.execution = 'confirmed_completed'
              AND a.usage_confidence = 'provider_reported'
              AND a.prompt_tokens IS NOT NULL
              AND a.completion_tokens IS NOT NULL
              AND a.completed_at > as_of - interval '60 seconds'
        ), 0) AS known_tokens,
        pending.total AS reserved_tokens,
        pending.unbounded AS unbounded_requests
    FROM (
        SELECT
            COALESCE(sum(b.token_bound::numeric), 0) AS total,
            count(*) FILTER (
                WHERE b.token_bound IS NULL
                  AND rf.attempt_id IS NULL
                  AND COALESCE(a.completed_at, a.dispatched_at) > as_of - interval '60 seconds'
            ) AS unbounded
        FROM api_keys k
        JOIN attempts a ON a.api_key_id = k.id
        LEFT JOIN key_attempt_token_bounds b ON b.attempt_id = a.id
        LEFT JOIN request_failures rf ON rf.attempt_id = a.id
        LEFT JOIN request_timings rt ON rt.attempt_id = a.id
        WHERE k.spending_root_id = root
          AND (excluded IS NULL OR a.id <> excluded)
          AND a.dispatched_at IS NOT NULL
          AND a.execution <> 'confirmed_not_executed'
          AND NOT (
              a.execution = 'confirmed_completed'
              AND a.usage_confidence = 'provider_reported'
              AND a.prompt_tokens IS NOT NULL
              AND a.completion_tokens IS NOT NULL
          )
          AND NOT (
              rf.attempt_id IS NOT NULL
              AND niu_request_failure_releases_tpm_immediately(rf.kind, rf.upstream_http_status, rf.transport_phase)
          )
          AND (
              (
                  b.token_bound IS NOT NULL
                  AND (
                      (
                          COALESCE(
                              a.completed_at,
                              rf.recorded_at,
                              CASE
                                  WHEN rf.attempt_id IS NOT NULL THEN
                                      a.dispatched_at + (COALESCE(rt.total_ms, 0) * interval '1 millisecond')
                              END
                          ) IS NULL
                          AND niu_text_active(a.id, a.dispatched_at, as_of)
                      )
                      OR COALESCE(
                          a.completed_at,
                          rf.recorded_at,
                          CASE
                              WHEN rf.attempt_id IS NOT NULL THEN
                                  a.dispatched_at + (COALESCE(rt.total_ms, 0) * interval '1 millisecond')
                          END
                      ) > as_of - interval '60 seconds'
                  )
              )
              OR (
                  b.token_bound IS NULL
                  AND rf.attempt_id IS NULL
                  AND COALESCE(a.completed_at, a.dispatched_at) > as_of - interval '60 seconds'
              )
          )
    ) pending;
$$;
