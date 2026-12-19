-- Callers supply model_scope(alias). Expand only the requested models' serving
-- pools. A configured key may be paused or retired, but cannot serve traffic.
, key_state AS MATERIALIZED (
    SELECT k.alias, k.enabled,
           meta.paused_at IS NULL AND meta.retired_at IS NULL AS eligible,
           CASE WHEN c.vendor_id IS NOT NULL THEN niu_vendor_cooldown_isolated(v.id)
                ELSE false END AS cooling,
           CASE WHEN h.status <> 'healthy' AND niu_vendor_model_health_isolated(v.id, k.alias)
                THEN CASE h.status WHEN 'region_unavailable' THEN 1
                                   WHEN 'refused' THEN 2
                                   WHEN 'not_found' THEN 3
                                   WHEN 'rate_limited' THEN 4 ELSE 5 END
           END AS issue
    FROM model_scope s
    JOIN niu_model_serving_keys k ON k.alias=s.alias
    JOIN vendors v ON v.id=k.vendor_id AND v.enabled AND octet_length(v.credential_ciphertext)>0
    LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id=v.id
    LEFT JOIN vendor_cooldowns c ON c.vendor_id=v.id
    LEFT JOIN vendor_model_health h ON h.vendor_id=v.id AND h.model_alias=k.alias
), model_health AS MATERIALIZED (
    SELECT s.alias, count(k.alias)>0 AS has_key,
           coalesce(bool_or(k.eligible),false) AS has_eligible_key,
           coalesce(bool_or(k.enabled AND k.eligible AND NOT k.cooling AND k.issue IS NULL),false) AS healthy,
           CASE min(k.issue) FILTER (WHERE k.eligible)
               WHEN 1 THEN 'upstream_region_unavailable'
               WHEN 2 THEN 'upstream_refused'
               WHEN 3 THEN 'upstream_model_not_found'
               WHEN 4 THEN 'upstream_rate_limited'
               WHEN 5 THEN 'upstream_refused'
               ELSE 'credential_cooling_down'
           END AS isolation_reason
    FROM model_scope s LEFT JOIN key_state k ON k.alias=s.alias
    GROUP BY s.alias
)
