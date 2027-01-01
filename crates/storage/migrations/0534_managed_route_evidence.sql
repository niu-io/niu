-- Bound live catalog lookups to the current credential and mapping.
CREATE INDEX managed_attempt_routes_evidence
    ON managed_attempt_routes (model_alias, vendor_id, vendor_revision, model_revision,
                               created_at DESC, attempt_id DESC);
