-- A models-list lookup confirms reachability only. Require an actual
-- dispatch or a verified inference probe on the current serving key.
-- A contiguous run of display-only edits shares evidence. The registry
-- still receives the latest revision, including for stale-edit checks.
SELECT DISTINCT vm.alias, vm.revision
FROM unnest($1::text[]) scope(alias)
JOIN vendor_models vm ON vm.alias = scope.alias AND vm.enabled
JOIN niu_model_serving_keys k ON k.alias = vm.alias AND k.enabled
JOIN vendors v ON v.id = k.vendor_id AND v.enabled AND octet_length(v.credential_ciphertext) > 0
LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id
LEFT JOIN vendor_model_readiness probe
    ON probe.vendor_id = v.id AND probe.vendor_revision = v.revision
   AND probe.model_alias = vm.alias AND probe.upstream_model = vm.upstream_model
   AND probe.probe_status = 'verified'
   AND (COALESCE(vm.evidence_from_revision, vm.revision) = 1
        OR probe.probe_verified_at >= COALESCE(vm.evidence_from_updated_at, vm.updated_at))
LEFT JOIN vendor_model_health h
    ON h.vendor_id = v.id AND h.vendor_revision = v.revision
   AND h.model_alias = vm.alias
   AND h.model_revision BETWEEN COALESCE(vm.evidence_from_revision, vm.revision) AND vm.revision
   AND h.upstream_model = vm.upstream_model AND h.status = 'healthy'
   AND h.recovery_evidence_job_id IS NOT NULL
LEFT JOIN LATERAL (
    SELECT a.dispatched_at, (f.attempt_id IS NULL) AS delivered
    FROM managed_attempt_routes m
    JOIN attempts a ON a.id = m.attempt_id
    LEFT JOIN request_failures f ON f.attempt_id = a.id
    WHERE m.vendor_id = v.id AND m.vendor_revision = v.revision
      AND m.model_alias = vm.alias
      AND m.model_revision BETWEEN COALESCE(vm.evidence_from_revision, vm.revision) AND vm.revision
      AND a.dispatched_at IS NOT NULL
      AND ((a.execution = 'confirmed_completed' AND f.attempt_id IS NULL)
           OR f.kind IN ('upstream_region_unavailable', 'upstream_account_restricted',
                         'upstream_timeout', 'upstream_connection_error',
                         'upstream_transport_error', 'upstream_invalid_response')
           OR f.upstream_http_status IN (401, 403, 404) OR f.upstream_http_status >= 500)
    ORDER BY m.created_at DESC, m.attempt_id DESC
    LIMIT 1
) last_call ON TRUE
WHERE meta.paused_at IS NULL AND meta.retired_at IS NULL
  AND NOT (v.id = ANY($2::uuid[]))
  AND NOT niu_vendor_cooldown_isolated(v.id)
  AND NOT niu_vendor_model_health_isolated(v.id, vm.alias)
  AND (last_call.delivered OR GREATEST(probe.probe_verified_at, h.recovered_at)
       > COALESCE(last_call.dispatched_at, '-infinity'::timestamptz))
