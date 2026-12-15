-- BV1 (.163): Allow `awaiting_official_reference` in `vendor_model_readiness.pricing_status`
-- so a stored discount/official-list procurement agreement without an available official
-- reference quote persists its durable scheduled retry instead of failing the CHECK constraint.
-- Purely additive; preserves all existing rows and heals upgraded databases cleanly.

ALTER TABLE vendor_model_readiness
    DROP CONSTRAINT IF EXISTS vendor_model_readiness_pricing_status_check;

ALTER TABLE vendor_model_readiness
    ADD CONSTRAINT vendor_model_readiness_pricing_status_check
    CHECK (pricing_status IN (
        'not_started',
        'checking',
        'quoted',
        'contract_applied',
        'owner_funded',
        'existing_offer',
        'no_quote_endpoint',
        'quote_unavailable',
        'terms_required',
        'awaiting_official_reference'
    ));

-- Upgrade heal: rows previously recorded with `awaiting_official_reference_price`
-- under `terms_required` (and zero scheduled retry) transition cleanly to
-- `awaiting_official_reference` with a durable due check.
UPDATE vendor_model_readiness r
SET
    pricing_status = 'awaiting_official_reference',
    pricing_next_check_at = COALESCE(r.pricing_next_check_at, statement_timestamp()),
    next_check_at = COALESCE(r.next_check_at, statement_timestamp()),
    lease_owner = NULL,
    lease_expires_at = NULL,
    updated_at = statement_timestamp()
FROM vendors v
WHERE r.vendor_id = v.id
  AND v.enabled
  AND octet_length(v.credential_ciphertext) > 0
  AND r.credential_version = v.credential_effective_revision
  AND r.stage = 'awaiting_pricing'
  AND r.error_code = 'awaiting_official_reference_price'
  AND r.pricing_status = 'terms_required';

-- Upgrade heal: release any checking_pricing row whose lease expired while blocked
-- by the old CHECK constraint so the readiness reconciler immediately persists
-- `awaiting_official_reference` and increments `pricing_attempt_count`.
UPDATE vendor_model_readiness r
SET
    next_check_at = statement_timestamp(),
    lease_owner = NULL,
    lease_expires_at = NULL,
    updated_at = statement_timestamp()
FROM vendors v
WHERE r.vendor_id = v.id
  AND v.enabled
  AND octet_length(v.credential_ciphertext) > 0
  AND r.credential_version = v.credential_effective_revision
  AND r.stage = 'checking_pricing'
  AND r.pricing_status = 'checking'
  AND (r.lease_expires_at IS NULL OR r.lease_expires_at <= statement_timestamp());
