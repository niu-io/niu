-- Traverse held procurement reservations before checking eligibility. Active
-- in-flight attempts advance traversal; nonexecuted, settled, cancelled, and
-- expired (>10m) text reservations are recovered.
WITH candidates AS MATERIALIZED (
    SELECT r.attempt_id, r.created_at
    FROM cost_reservations r
    WHERE r.state='held'
      AND ($1::uuid IS NULL OR r.attempt_id>$1)
    ORDER BY r.attempt_id
    LIMIT $2
)
SELECT a.id,a.organization_id,a.project_id,
    (a.execution='confirmed_not_executed'
     OR (a.execution='confirmed_completed'
         AND a.usage_confidence='provider_reported')
     OR niu_text_reservation_expired_or_cancelled(a.id, r.created_at, clock_timestamp())) AS needs_recovery
FROM candidates r
JOIN attempts a ON a.id=r.attempt_id
ORDER BY a.id
