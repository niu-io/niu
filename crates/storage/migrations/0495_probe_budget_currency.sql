-- Bind the single-use spend authorization to its denomination, independently
-- of subsequent platform configuration and provider price changes.
ALTER TABLE vendor_onboarding_jobs ADD COLUMN probe_budget_currency text NOT NULL DEFAULT 'USD'
  CHECK (probe_budget_currency ~ '^[A-Z]{3}$');
