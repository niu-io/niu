-- 1. Separate continuous API-key secret identity (`credential_secret_revision`)
--    from operational pause/resume revisions (`vendors.revision`) so pausing a
--    credential without rotating its secret preserves procurement agreement
--    continuity while true key rotations remain strictly isolated.
-- 2. Support partial / split external provider settlements allocated FIFO
--    across unpaid earnings without over-allocation (`effective = paid + unpaid`).

-- A. Credential secret identity revision on `vendor_credential_metadata`.
ALTER TABLE vendor_credential_metadata
    ADD COLUMN IF NOT EXISTS credential_secret_revision BIGINT NOT NULL DEFAULT 1
    CHECK (credential_secret_revision >= 1);

UPDATE vendor_credential_metadata m
SET credential_secret_revision = COALESCE(
    (
        SELECT MAX(e.revision)
        FROM vendor_audit_events e
        WHERE e.vendor_id = m.vendor_id
          AND e.action IN ('vendor_rotated', 'vendor_created', 'vendor_seeded')
    ),
    1
);

-- B. Allow multiple split/partial settlements to allocate against one earning
--    without exceeding its effective payable amount.
ALTER TABLE provider_settlement_entries
    DROP CONSTRAINT IF EXISTS provider_settlement_entries_attempt_id_key;

CREATE INDEX IF NOT EXISTS provider_settlement_entries_attempt_idx
    ON provider_settlement_entries (attempt_id);

CREATE OR REPLACE FUNCTION guard_provider_settlement_entry_allocation()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE
    effective_payable BIGINT;
    prior_settled BIGINT;
    entry_amount BIGINT;
BEGIN
    SELECT
        e.amount_nanos + COALESCE((
            SELECT SUM(a.delta_nanos)::BIGINT
            FROM provider_payable_adjustments a
            WHERE a.attempt_id = e.attempt_id
        ), 0)
    INTO effective_payable
    FROM provider_earnings e
    WHERE e.attempt_id = NEW.attempt_id AND e.provider_id = NEW.provider_id
    FOR SHARE;

    IF effective_payable IS NULL THEN
        RAISE EXCEPTION 'provider earning missing for settlement allocation' USING ERRCODE = '23503';
    END IF;

    entry_amount := COALESCE(NEW.settled_amount_nanos, effective_payable);
    IF entry_amount < 0 THEN
        RAISE EXCEPTION 'settlement allocation must be nonnegative' USING ERRCODE = '23514';
    END IF;

    SELECT COALESCE(SUM(COALESCE(s.settled_amount_nanos, e.amount_nanos)), 0)::BIGINT
    INTO prior_settled
    FROM provider_settlement_entries s
    JOIN provider_earnings e ON e.attempt_id = s.attempt_id
    WHERE s.attempt_id = NEW.attempt_id;

    IF prior_settled + entry_amount > effective_payable THEN
        RAISE EXCEPTION 'provider settlement allocation exceeds unpaid payable'
            USING ERRCODE = '23514', CONSTRAINT = 'provider_settlement_over_allocation';
    END IF;

    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS guard_provider_settlement_allocation ON provider_settlement_entries;
CREATE TRIGGER guard_provider_settlement_allocation
    BEFORE INSERT ON provider_settlement_entries
    FOR EACH ROW EXECUTE FUNCTION guard_provider_settlement_entry_allocation();

CREATE OR REPLACE VIEW provider_effective_payables AS
SELECT
    e.attempt_id,
    e.provider_id,
    e.revision_id,
    e.currency,
    e.amount_nanos AS initial_amount_nanos,
    COALESCE(adj.total_delta_nanos, 0)::BIGINT AS adjustment_delta_nanos,
    (e.amount_nanos + COALESCE(adj.total_delta_nanos, 0))::BIGINT AS effective_amount_nanos,
    COALESCE(settled.total_paid_nanos, 0)::BIGINT AS paid_amount_nanos,
    (
        (e.amount_nanos + COALESCE(adj.total_delta_nanos, 0))
        - COALESCE(settled.total_paid_nanos, 0)
    )::BIGINT AS unpaid_amount_nanos,
    (
        COALESCE(settled.entry_count, 0) > 0
        AND ((e.amount_nanos + COALESCE(adj.total_delta_nanos, 0)) - COALESCE(settled.total_paid_nanos, 0)) <= 0
    ) AS is_settled,
    settled.latest_settlement_id AS settlement_id,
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
LEFT JOIN (
    SELECT
        se.attempt_id,
        COUNT(*)::BIGINT AS entry_count,
        SUM(COALESCE(se.settled_amount_nanos, pe.amount_nanos))::BIGINT AS total_paid_nanos,
        (ARRAY_AGG(se.settlement_id ORDER BY ps.created_at DESC, se.settlement_id DESC))[1] AS latest_settlement_id
    FROM provider_settlement_entries se
    JOIN provider_settlements ps ON ps.id = se.settlement_id
    JOIN provider_earnings pe ON pe.attempt_id = se.attempt_id
    GROUP BY se.attempt_id
) settled ON settled.attempt_id = e.attempt_id
LEFT JOIN provider_earning_breakdowns b ON b.attempt_id = e.attempt_id;
