-- Support estimated prompt+output token bounds for standard/multimodal requests
-- and ensure orphaned or failed unbounded attempts never permanently brick TPM keys.

ALTER TABLE key_attempt_token_bounds
    DROP CONSTRAINT IF EXISTS key_attempt_token_bounds_estimator_check;
ALTER TABLE key_attempt_token_bounds
    ADD CONSTRAINT key_attempt_token_bounds_estimator_check
    CHECK (estimator IN (
        'serialized-utf8-plus-output-v1',
        'route-input-limit-plus-output-v1',
        'estimated-prompt-plus-output-v2'
    ));

CREATE OR REPLACE FUNCTION niu_request_failure_releases_tpm_immediately(
    p_kind TEXT,
    p_status SMALLINT,
    p_phase TEXT
) RETURNS BOOLEAN LANGUAGE SQL IMMUTABLE AS $$
    SELECT (p_kind = 'upstream_http_error' AND p_status IN (400, 401, 402, 403, 404, 405, 413, 422, 429, 502, 503, 529))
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
                          AND a.dispatched_at > as_of - interval '10 minutes'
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
