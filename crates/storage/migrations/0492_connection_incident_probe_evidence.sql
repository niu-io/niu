-- A verified platform probe has its own ledger, independent of customer attempts.
ALTER TABLE connection_incidents
    ADD COLUMN recovery_probe_job_id UUID,
    ADD CONSTRAINT connection_incident_probe_evidence
        FOREIGN KEY (recovery_probe_job_id, model_alias)
        REFERENCES vendor_onboarding_job_probes (job_id, model_alias),
    DROP CONSTRAINT connection_incidents_check,
    ADD CONSTRAINT connection_incident_resolution_evidence
        CHECK (num_nonnulls(recovery_attempt_id, recovery_probe_job_id)
               = CASE WHEN resolved_at IS NULL THEN 0 ELSE 1 END);
