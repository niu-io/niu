-- Explicit, auditable retail-publication consent on onboarding/verification jobs
-- and single-active verification job concurrency guard.

ALTER TABLE vendor_onboarding_jobs
    ALTER COLUMN auto_publish_standard_price SET DEFAULT FALSE;

ALTER TABLE vendor_onboarding_jobs
    ADD COLUMN retail_publication_consent BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN retail_publication_policy JSONB NOT NULL DEFAULT '{}'::jsonb;

-- Backfill existing historical rows cleanly before enforcing the consent invariant.
UPDATE vendor_onboarding_jobs
SET retail_publication_consent = TRUE
WHERE auto_publish_standard_price = TRUE AND retail_publication_consent = FALSE;

ALTER TABLE vendor_onboarding_jobs
    ADD CONSTRAINT vendor_onboarding_jobs_retail_consent_check
    CHECK (NOT auto_publish_standard_price OR retail_publication_consent);

-- Prevent overlapping queued/running onboarding or re-verification jobs on the same credential.
CREATE UNIQUE INDEX vendor_onboarding_jobs_active_verify_uidx
    ON vendor_onboarding_jobs (vendor_id)
    WHERE job_kind IN ('connect', 'reverify')
      AND status IN ('queued', 'running');
