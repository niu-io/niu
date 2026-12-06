-- Run only while holding the parent operation lock. Only failures that
-- `save_request_failure` proved pre-execution (`confirmed_not_executed`, with
-- holds already released) can satisfy this predicate; post-connect request
-- timeouts, mid-stream disconnects, and uncertain commits never qualify.
SELECT EXISTS (
    SELECT 1
    FROM attempts a
    JOIN gateway_retry_attempts chain ON chain.attempt_id=a.id
    JOIN request_failures f ON f.attempt_id=a.id
    JOIN managed_attempt_routes m ON m.attempt_id=a.id
    JOIN operation_funding_sources funding ON funding.operation_id=a.operation_id
    WHERE a.id=$1 AND a.operation_id=$2 AND chain.ordinal=1
        AND a.execution='confirmed_not_executed'
        AND a.usage_confidence='unknown'
        AND (
            (f.kind='upstream_http_error' AND f.upstream_http_status IN (401, 403, 404, 429, 502, 503, 504, 529))
            OR f.kind IN (
                'upstream_connection_error',
                'upstream_region_unavailable',
                'upstream_account_restricted'
            )
            OR (f.kind='upstream_timeout' AND f.transport_phase='connection')
        )
        AND m.vendor_id<>$3
        AND (
            (m.pool_alias IS NOT NULL AND m.pool_alias=$4)
            OR (
                m.pool_alias IS NULL
                AND $4::text IS NULL
                AND m.model_alias=$5
                AND niu_vendor_serves_model($3, m.model_alias)
            )
        )
        AND NOT EXISTS (
            SELECT 1 FROM gateway_retry_attempts successor
            WHERE successor.operation_id=a.operation_id AND successor.ordinal=2
        )
        AND NOT EXISTS (
            SELECT 1 FROM customer_balance_reservations r
            WHERE r.attempt_id=a.id AND r.released_at IS NULL
        )
        AND NOT EXISTS (
            SELECT 1 FROM cost_reservations r
            WHERE r.attempt_id=a.id AND r.state='held'
        )
        AND NOT EXISTS (
            SELECT 1 FROM customer_charges c WHERE c.attempt_id=a.id
        )
        AND NOT EXISTS (
            SELECT 1 FROM media_recovery_routes media WHERE media.attempt_id=a.id
        )
)
