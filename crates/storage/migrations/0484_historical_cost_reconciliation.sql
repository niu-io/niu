-- Z1 (.86 / 233–234): Durable auditable tracking for historical cross-key supplier offer
-- attribution anomalies. Keeps uncertain supplier costs out of confirmed margin without
-- mutating historical attempts, offers, earnings, or customer charges, and never replays
-- paid requests or re-debits customers.

CREATE TABLE IF NOT EXISTS provider_cost_reconciliations (
    attempt_id UUID PRIMARY KEY REFERENCES attempts(id) ON DELETE RESTRICT,
    provider_id UUID NOT NULL REFERENCES provider_businesses(id) ON DELETE RESTRICT,
    model_alias TEXT NOT NULL,
    canonical_model_id TEXT NOT NULL,
    actual_vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE RESTRICT,
    actual_key_ordinal INTEGER,
    actual_vendor_created_at TIMESTAMPTZ,
    attributed_vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE RESTRICT,
    attributed_key_ordinal INTEGER,
    attributed_vendor_created_at TIMESTAMPTZ,
    offer_id UUID NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending_reconciliation'
        CHECK (status IN ('pending_reconciliation', 'reconciled', 'waived')),
    reason TEXT NOT NULL DEFAULT 'cross_key_offer_attribution',
    customer_charge_nanos BIGINT,
    customer_charge_currency TEXT,
    reconciled_amount_nanos BIGINT,
    detected_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    reconciled_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS provider_cost_reconciliations_by_status
    ON provider_cost_reconciliations (status, provider_id, detected_at DESC);

CREATE INDEX IF NOT EXISTS provider_cost_reconciliations_by_provider
    ON provider_cost_reconciliations (provider_id, status, detected_at DESC);

-- Detect and record ONLY executed or cost/charge-bearing historical cross-key offer
-- attributions atomically on upgrade (e.g., completed attempts routed through Key #2
-- while linked to Key #1's provider_offers prior to 0483).
-- Unexecuted attempts (`not_sent` / `confirmed_not_executed`) with zero supplier cost
-- and zero customer charge keep their audit trail in `attempts`, `managed_attempt_routes`,
-- and `provider_attempt_offers`, and are NEVER flagged as `pending_reconciliation`.
-- Preserves all historical attempts, earnings, and customer charges untouched.
INSERT INTO provider_cost_reconciliations (
    attempt_id,
    provider_id,
    model_alias,
    canonical_model_id,
    actual_vendor_id,
    actual_key_ordinal,
    actual_vendor_created_at,
    attributed_vendor_id,
    attributed_key_ordinal,
    attributed_vendor_created_at,
    offer_id,
    status,
    reason,
    customer_charge_nanos,
    customer_charge_currency
)
SELECT
    mar.attempt_id,
    pao.provider_id,
    mar.model_alias,
    COALESCE(
        vm.canonical_model_id,
        vm_offer.canonical_model_id,
        niu_public_model_id(v_actual.api_base, COALESCE(vm.upstream_model, vm_offer.upstream_model)),
        COALESCE(vm.upstream_model, vm_offer.upstream_model),
        mar.model_alias
    ) AS canonical_model_id,
    mar.vendor_id AS actual_vendor_id,
    v_actual.key_ordinal AS actual_key_ordinal,
    v_actual.created_at AS actual_vendor_created_at,
    po.vendor_id AS attributed_vendor_id,
    v_attr.key_ordinal AS attributed_key_ordinal,
    v_attr.created_at AS attributed_vendor_created_at,
    pao.offer_id,
    'pending_reconciliation',
    'cross_key_offer_attribution',
    cc.amount_nanos,
    cc.currency
FROM managed_attempt_routes mar
JOIN attempts a ON a.id = mar.attempt_id
JOIN provider_attempt_offers pao ON pao.attempt_id = mar.attempt_id
JOIN provider_offers po ON po.id = pao.offer_id AND po.provider_id = pao.provider_id
JOIN vendors v_actual ON v_actual.id = mar.vendor_id
JOIN vendors v_attr ON v_attr.id = po.vendor_id
LEFT JOIN vendor_models vm ON vm.alias = mar.model_alias
LEFT JOIN vendor_models vm_offer ON vm_offer.alias = po.model_alias
LEFT JOIN LATERAL (
    SELECT amount_nanos, currency
    FROM customer_charges
    WHERE attempt_id = mar.attempt_id
    UNION ALL
    SELECT amount_nanos, currency
    FROM customer_media_charges
    WHERE attempt_id = mar.attempt_id
    LIMIT 1
) cc ON TRUE
WHERE mar.vendor_id IS DISTINCT FROM po.vendor_id
  AND (
      a.execution NOT IN ('not_sent', 'confirmed_not_executed')
      OR EXISTS (SELECT 1 FROM provider_earnings pe WHERE pe.attempt_id = mar.attempt_id)
      OR EXISTS (SELECT 1 FROM cost_entries ce WHERE ce.attempt_id = mar.attempt_id)
      OR cc.amount_nanos IS NOT NULL
  )
ON CONFLICT (attempt_id) DO NOTHING;
