-- Single authoritative payable ledger across breakdowns, provider_earnings,
-- unpaid payables, settlements, and commercial reports, with append-only
-- reconciliation adjustments and settlement amount snapshots.

CREATE TABLE provider_payable_adjustments (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    attempt_id UUID NOT NULL REFERENCES provider_earnings(attempt_id),
    provider_id UUID NOT NULL REFERENCES provider_businesses(id),
    currency TEXT NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    delta_nanos BIGINT NOT NULL,
    reconciled_amount_nanos BIGINT NOT NULL CHECK (reconciled_amount_nanos >= 0),
    reason TEXT NOT NULL CHECK (length(trim(reason)) BETWEEN 1 AND 500),
    idempotency_key TEXT NOT NULL CHECK (length(trim(idempotency_key)) BETWEEN 1 AND 200),
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('installation', 'operator', 'system')),
    actor_operator_id UUID REFERENCES admin_operators(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (attempt_id, idempotency_key)
);

CREATE INDEX provider_payable_adjustments_provider_idx
    ON provider_payable_adjustments (provider_id, created_at DESC);

CREATE INDEX provider_payable_adjustments_attempt_idx
    ON provider_payable_adjustments (attempt_id);

CREATE TRIGGER immutable_provider_payable_adjustment
    BEFORE UPDATE OR DELETE ON provider_payable_adjustments
    FOR EACH ROW EXECUTE FUNCTION reject_accounting_mutation();

ALTER TABLE provider_settlement_entries
    ADD COLUMN IF NOT EXISTS settled_amount_nanos BIGINT
    CHECK (settled_amount_nanos IS NULL OR settled_amount_nanos >= 0);

-- Unified canonical payable view consumed by provider dashboard, unpaid totals,
-- settlements, consumption, commercial position reports, and route-pool audits.
-- Guarantee: effective_amount_nanos = initial_amount_nanos + adjustment_delta_nanos,
-- and effective_amount_nanos = paid_amount_nanos + unpaid_amount_nanos.
CREATE OR REPLACE VIEW provider_effective_payables AS
SELECT
    e.attempt_id,
    e.provider_id,
    e.revision_id,
    e.currency,
    e.amount_nanos AS initial_amount_nanos,
    COALESCE(adj.total_delta_nanos, 0)::BIGINT AS adjustment_delta_nanos,
    (e.amount_nanos + COALESCE(adj.total_delta_nanos, 0))::BIGINT AS effective_amount_nanos,
    CASE
        WHEN s.attempt_id IS NOT NULL
        THEN COALESCE(s.settled_amount_nanos, e.amount_nanos)::BIGINT
        ELSE 0::BIGINT
    END AS paid_amount_nanos,
    (
        (e.amount_nanos + COALESCE(adj.total_delta_nanos, 0))
        - CASE
            WHEN s.attempt_id IS NOT NULL
            THEN COALESCE(s.settled_amount_nanos, e.amount_nanos)
            ELSE 0
          END
    )::BIGINT AS unpaid_amount_nanos,
    (s.attempt_id IS NOT NULL) AS is_settled,
    s.settlement_id,
    e.prompt_tokens,
    e.completion_tokens,
    e.cached_prompt_tokens,
    e.reasoning_completion_tokens,
    e.cache_write_prompt_tokens,
    e.context_minimum_input_tokens,
    e.billing_meter,
    e.meter_quantity,
    e.media_explanation,
    e.created_at,
    b.settlement_certainty,
    b.reconciliation_status
FROM provider_earnings e
LEFT JOIN (
    SELECT attempt_id, SUM(delta_nanos)::BIGINT AS total_delta_nanos
    FROM provider_payable_adjustments
    GROUP BY attempt_id
) adj ON adj.attempt_id = e.attempt_id
LEFT JOIN provider_settlement_entries s ON s.attempt_id = e.attempt_id
LEFT JOIN provider_earning_breakdowns b ON b.attempt_id = e.attempt_id;
