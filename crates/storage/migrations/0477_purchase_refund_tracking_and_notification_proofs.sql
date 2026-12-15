-- Durable payment notification signature proofs, cryptographic external refund
-- verification proofs, immutable external refund reconciliation events, and
-- verified-failure unfreeze releases for Credits purchase reversals.
--
-- Core invariants enforced at the database layer:
-- 1. Reversing unoccupied Credits lot ranges freezes/reverses local entitlement
--    only; it never executes or confirms an external payment-processor transfer.
-- 2. Simulated purchases and zero-cash-backing lots (`refund_backing_nanos = 0`)
--    are permanently terminal (`simulated_credits_withdrawn`) and can never
--    accept external cash refund receipts or promise cash refunds.
-- 3. `confirmed_external_refund` is terminal and requires a verified non-simulated
--    `payment_refund_verification_proofs` row matching merchant, original
--    transaction, unique external refund id, currency, and exact refund amount
--    (`actor_kind = 'system'`). Payment-success webhook events are explicitly
--    forbidden as refund proof.
-- 4. Terminal states (`simulated_credits_withdrawn`, `confirmed_external_refund`,
--    `external_refund_failed_unfrozen`) can never transition to another state.
-- 5. Manual operators may only submit an external voucher reference for pending
--    verification (`receipt_submitted_pending_verification`), and only while
--    awaiting external refund or after a verified failure—never re-submitting
--    while a previous refund state is unknown/pending.
-- 6. Definite verified external refund failures (`external_refund_failed`)
--    preserve failure evidence and may be explicitly unfrozen per original
--    intent via `customer_unit_purchase_reversal_releases`, restoring the exact
--    original cash-backed lot ranges.

-- Ensure mock:* channels are always classified as simulated payments with zero
-- cash backing (alongside stripe:NiuMockPayments and Stripe cs_test_* sessions).
CREATE OR REPLACE FUNCTION niu_simulated_payment(channel text, reference text)
RETURNS boolean LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
    SELECT starts_with(channel, 'mock:')
        OR channel = 'stripe:NiuMockPayments'
        OR (starts_with(channel, 'stripe:') AND starts_with(COALESCE(reference, ''), 'cs_test_'));
$$;

CREATE TABLE payment_notification_proofs (
    id UUID PRIMARY KEY,
    order_id UUID NOT NULL REFERENCES customer_topup_orders(id),
    gateway TEXT NOT NULL CHECK (gateway IN ('stripe', 'epay', 'zhifux', 'mock')),
    merchant TEXT NOT NULL CHECK (char_length(btrim(merchant)) BETWEEN 1 AND 200),
    event_id TEXT NOT NULL CHECK (char_length(btrim(event_id)) BETWEEN 1 AND 255),
    event_type TEXT NOT NULL CHECK (char_length(btrim(event_type)) BETWEEN 1 AND 128),
    signature_sha256 BYTEA NOT NULL CHECK (octet_length(signature_sha256) = 32),
    payload_sha256 BYTEA NOT NULL CHECK (octet_length(payload_sha256) = 32),
    livemode BOOLEAN NOT NULL,
    simulated BOOLEAN NOT NULL,
    verified_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (gateway, merchant, event_id)
);

CREATE INDEX payment_notification_proofs_order
    ON payment_notification_proofs(order_id, verified_at DESC);

CREATE TRIGGER immutable_payment_notification_proof
    BEFORE UPDATE OR DELETE ON payment_notification_proofs
    FOR EACH ROW EXECUTE FUNCTION reject_accounting_mutation();

-- Independent immutable binding from a verified paid order to the upstream
-- payment channel's real payment transaction identifier (e.g., Stripe `pi_...`),
-- captured strictly from the verified original payment event/query—never from
-- caller-writable refund metadata. Orders without this binding stay pending and
-- cannot be auto-confirmed by a refund notification.
CREATE TABLE payment_order_external_transactions (
    order_id UUID PRIMARY KEY REFERENCES customer_topup_orders(id),
    gateway TEXT NOT NULL CHECK (gateway IN ('stripe', 'epay', 'zhifux')),
    merchant TEXT NOT NULL CHECK (char_length(btrim(merchant)) BETWEEN 1 AND 200),
    provider_payment_intent TEXT NOT NULL CHECK (
        char_length(provider_payment_intent) BETWEEN 1 AND 255
        AND provider_payment_intent = btrim(provider_payment_intent)
        AND provider_payment_intent !~ '[[:cntrl:]]'
    ),
    provider_charge_id TEXT CHECK (
        provider_charge_id IS NULL
        OR (
            char_length(provider_charge_id) BETWEEN 1 AND 255
            AND provider_charge_id = btrim(provider_charge_id)
            AND provider_charge_id !~ '[[:cntrl:]]'
        )
    ),
    verified_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (gateway, merchant, provider_payment_intent)
);

CREATE TRIGGER immutable_payment_order_external_transaction
    BEFORE UPDATE OR DELETE ON payment_order_external_transactions
    FOR EACH ROW EXECUTE FUNCTION reject_accounting_mutation();

CREATE TABLE payment_refund_verification_proofs (
    id UUID PRIMARY KEY,
    reversal_id UUID NOT NULL REFERENCES customer_unit_purchase_reversals(id),
    order_id UUID NOT NULL REFERENCES customer_topup_orders(id),
    gateway TEXT NOT NULL CHECK (gateway IN ('stripe', 'epay', 'zhifux')),
    merchant TEXT NOT NULL CHECK (char_length(btrim(merchant)) BETWEEN 1 AND 200),
    original_transaction_ref TEXT NOT NULL CHECK (char_length(btrim(original_transaction_ref)) BETWEEN 1 AND 255),
    external_refund_id TEXT NOT NULL CHECK (
        char_length(external_refund_id) BETWEEN 1 AND 200
        AND external_refund_id = btrim(external_refund_id)
        AND external_refund_id !~ '[[:cntrl:]]'
    ),
    event_id TEXT NOT NULL CHECK (char_length(btrim(event_id)) BETWEEN 1 AND 255),
    event_type TEXT NOT NULL CHECK (
        char_length(btrim(event_type)) BETWEEN 1 AND 128
        AND event_type NOT IN (
            'checkout.session.completed',
            'checkout.session.async_payment_succeeded',
            'payment_intent.succeeded',
            'charge.succeeded'
        )
    ),
    currency TEXT NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    amount_nanos BIGINT NOT NULL CHECK (amount_nanos > 0 AND amount_nanos % 10000000 = 0),
    outcome TEXT NOT NULL CHECK (outcome IN ('succeeded', 'failed')),
    failure_reason TEXT CHECK (
        failure_reason IS NULL
        OR (
            char_length(failure_reason) BETWEEN 1 AND 500
            AND failure_reason = btrim(failure_reason)
            AND failure_reason !~ '[[:cntrl:]]'
        )
    ),
    signature_sha256 BYTEA NOT NULL CHECK (octet_length(signature_sha256) = 32),
    payload_sha256 BYTEA NOT NULL CHECK (octet_length(payload_sha256) = 32),
    livemode BOOLEAN NOT NULL,
    simulated BOOLEAN NOT NULL CHECK (simulated = FALSE),
    verified_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (gateway, merchant, external_refund_id),
    UNIQUE (gateway, merchant, event_id),
    CHECK ((outcome = 'failed') = (failure_reason IS NOT NULL))
);

CREATE INDEX payment_refund_verification_proofs_reversal
    ON payment_refund_verification_proofs(reversal_id, verified_at DESC);

CREATE FUNCTION validate_payment_refund_verification_proof() RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE
    rev customer_unit_purchase_reversals;
    ord customer_topup_orders;
    txn payment_order_external_transactions;
BEGIN
    SELECT * INTO STRICT rev FROM customer_unit_purchase_reversals WHERE id = NEW.reversal_id;
    SELECT * INTO STRICT ord FROM customer_topup_orders WHERE id = NEW.order_id;
    SELECT * INTO txn
    FROM payment_order_external_transactions
    WHERE order_id = NEW.order_id;
    IF NOT FOUND
       OR rev.order_id <> NEW.order_id
       OR rev.provenance <> 'purchased'
       OR rev.refund_backing_nanos <= 0
       OR rev.payment_currency <> NEW.currency
       OR rev.refund_payment_nanos <> NEW.amount_nanos
       OR ord.merchant <> NEW.merchant
       OR txn.gateway <> NEW.gateway
       OR txn.merchant <> NEW.merchant
       OR (
           txn.provider_payment_intent <> NEW.original_transaction_ref
           AND (txn.provider_charge_id IS NULL OR txn.provider_charge_id <> NEW.original_transaction_ref)
       ) THEN
        RAISE EXCEPTION 'Refund verification proof must match verified original payment transaction binding, merchant, cash-backed order, currency, and exact refund amount'
            USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER validate_payment_refund_verification_proof
    BEFORE INSERT ON payment_refund_verification_proofs
    FOR EACH ROW EXECUTE FUNCTION validate_payment_refund_verification_proof();

CREATE TRIGGER immutable_payment_refund_verification_proof
    BEFORE UPDATE OR DELETE ON payment_refund_verification_proofs
    FOR EACH ROW EXECUTE FUNCTION reject_accounting_mutation();

CREATE TABLE customer_unit_purchase_reversal_releases (
    reversal_id UUID PRIMARY KEY REFERENCES customer_unit_purchase_reversals(id),
    organization_id UUID NOT NULL REFERENCES customer_unit_accounts(organization_id),
    order_id UUID NOT NULL REFERENCES customer_unit_topups(order_id),
    failure_proof_id UUID NOT NULL REFERENCES payment_refund_verification_proofs(id),
    reason TEXT NOT NULL CHECK (
        char_length(reason) BETWEEN 1 AND 500
        AND reason = btrim(reason)
        AND reason !~ '[[:cntrl:]]'
    ),
    idempotency_key UUID NOT NULL,
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('installation', 'operator')),
    actor_operator_id UUID REFERENCES admin_operators(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (organization_id, idempotency_key),
    CHECK ((actor_kind = 'operator') = (actor_operator_id IS NOT NULL))
);

CREATE TRIGGER immutable_customer_unit_purchase_reversal_release
    BEFORE UPDATE OR DELETE ON customer_unit_purchase_reversal_releases
    FOR EACH ROW EXECUTE FUNCTION reject_accounting_mutation();

CREATE TABLE customer_unit_purchase_refund_events (
    id UUID PRIMARY KEY,
    reversal_id UUID NOT NULL REFERENCES customer_unit_purchase_reversals(id),
    organization_id UUID NOT NULL REFERENCES customer_unit_accounts(organization_id),
    order_id UUID NOT NULL REFERENCES customer_unit_topups(order_id),
    sequence BIGINT NOT NULL CHECK (sequence >= 1),
    status TEXT NOT NULL CHECK (
        status IN (
            'simulated_credits_withdrawn',
            'awaiting_external_refund',
            'receipt_submitted_pending_verification',
            'confirmed_external_refund',
            'external_refund_failed',
            'external_refund_failed_unfrozen'
        )
    ),
    external_channel TEXT CHECK (
        external_channel IS NULL
        OR (
            char_length(external_channel) BETWEEN 1 AND 80
            AND external_channel = btrim(external_channel)
            AND external_channel !~ '[[:cntrl:]]'
        )
    ),
    external_reference TEXT CHECK (
        external_reference IS NULL
        OR (
            char_length(external_reference) BETWEEN 1 AND 200
            AND external_reference = btrim(external_reference)
            AND external_reference !~ '[[:cntrl:]]'
        )
    ),
    note TEXT CHECK (
        note IS NULL
        OR (
            char_length(note) BETWEEN 1 AND 500
            AND note = btrim(note)
            AND note !~ '[[:cntrl:]]'
        )
    ),
    verification_proof_id UUID REFERENCES payment_refund_verification_proofs(id),
    idempotency_key UUID NOT NULL,
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('installation', 'operator', 'system')),
    actor_operator_id UUID REFERENCES admin_operators(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    UNIQUE (reversal_id, sequence),
    UNIQUE (reversal_id, idempotency_key),
    CHECK ((actor_kind = 'operator') = (actor_operator_id IS NOT NULL)),
    CHECK (
        status NOT IN ('receipt_submitted_pending_verification', 'confirmed_external_refund')
        OR external_reference IS NOT NULL
    ),
    CHECK (
        status NOT IN ('confirmed_external_refund', 'external_refund_failed')
        OR (verification_proof_id IS NOT NULL AND actor_kind = 'system')
    )
);

CREATE INDEX customer_unit_purchase_refund_events_reference
    ON customer_unit_purchase_refund_events(COALESCE(external_channel, ''), external_reference)
    WHERE external_reference IS NOT NULL;

CREATE INDEX customer_unit_purchase_refund_events_order
    ON customer_unit_purchase_refund_events(organization_id, order_id, created_at DESC);

CREATE FUNCTION validate_customer_unit_purchase_reversal_release() RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE
    rev customer_unit_purchase_reversals;
    proof payment_refund_verification_proofs;
    latest_status TEXT;
BEGIN
    SELECT * INTO STRICT rev FROM customer_unit_purchase_reversals WHERE id = NEW.reversal_id;
    SELECT * INTO STRICT proof FROM payment_refund_verification_proofs WHERE id = NEW.failure_proof_id;
    SELECT e.status INTO latest_status
    FROM customer_unit_purchase_refund_events e
    WHERE e.reversal_id = NEW.reversal_id
    ORDER BY e.sequence DESC
    LIMIT 1;
    IF rev.organization_id <> NEW.organization_id
       OR rev.order_id <> NEW.order_id
       OR rev.provenance <> 'purchased'
       OR rev.refund_backing_nanos <= 0
       OR proof.reversal_id <> NEW.reversal_id
       OR proof.outcome <> 'failed'
       OR latest_status IS DISTINCT FROM 'external_refund_failed' THEN
        RAISE EXCEPTION 'Only a cash-backed reversal in verified external_refund_failed state may be unfrozen'
            USING ERRCODE = '23514';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER validate_customer_unit_purchase_reversal_release
    BEFORE INSERT ON customer_unit_purchase_reversal_releases
    FOR EACH ROW EXECUTE FUNCTION validate_customer_unit_purchase_reversal_release();

CREATE FUNCTION validate_customer_unit_purchase_refund_event() RETURNS TRIGGER LANGUAGE plpgsql AS $$
DECLARE
    rev customer_unit_purchase_reversals;
    proof payment_refund_verification_proofs;
    prev_seq BIGINT;
    prev_status TEXT;
BEGIN
    SELECT * INTO STRICT rev FROM customer_unit_purchase_reversals WHERE id = NEW.reversal_id;
    IF rev.organization_id <> NEW.organization_id OR rev.order_id <> NEW.order_id THEN
        RAISE EXCEPTION 'Refund event must match reversal organization and order'
            USING ERRCODE = '23514';
    END IF;

    SELECT e.sequence, e.status INTO prev_seq, prev_status
    FROM customer_unit_purchase_refund_events e
    WHERE e.reversal_id = NEW.reversal_id
    ORDER BY e.sequence DESC
    LIMIT 1;

    IF prev_seq IS NULL THEN
        IF NEW.sequence <> 1 THEN
            RAISE EXCEPTION 'Initial refund event must use sequence 1'
                USING ERRCODE = '23514';
        END IF;
    ELSE
        IF NEW.sequence <> prev_seq + 1 THEN
            RAISE EXCEPTION 'Refund event sequence must advance by exactly 1'
                USING ERRCODE = '23514';
        END IF;
        IF prev_status IN (
            'simulated_credits_withdrawn',
            'confirmed_external_refund',
            'external_refund_failed_unfrozen'
        ) THEN
            RAISE EXCEPTION 'Terminal refund state cannot transition'
                USING ERRCODE = '23514';
        END IF;
    END IF;

    IF rev.provenance = 'simulated' OR rev.refund_backing_nanos <= 0 THEN
        IF NEW.status <> 'simulated_credits_withdrawn' OR NEW.sequence <> 1 THEN
            RAISE EXCEPTION 'Simulated or zero-cash-backing purchase reversals cannot record external cash refund transitions'
                USING ERRCODE = '23514';
        END IF;
    ELSE
        IF NEW.status = 'simulated_credits_withdrawn' THEN
            RAISE EXCEPTION 'Cash-backed purchase reversals cannot use simulated withdrawal status'
                USING ERRCODE = '23514';
        END IF;
        IF prev_seq IS NULL AND NEW.status <> 'awaiting_external_refund' THEN
            RAISE EXCEPTION 'Initial cash-backed refund event must start at awaiting_external_refund'
                USING ERRCODE = '23514';
        END IF;
        IF NEW.status = 'awaiting_external_refund' AND prev_seq IS NOT NULL THEN
            RAISE EXCEPTION 'Cannot transition back to awaiting_external_refund'
                USING ERRCODE = '23514';
        END IF;
        IF NEW.status = 'receipt_submitted_pending_verification'
           AND prev_status NOT IN ('awaiting_external_refund', 'external_refund_failed') THEN
            RAISE EXCEPTION 'Refund receipt can only be submitted while awaiting external refund or after verified failure'
                USING ERRCODE = '23514';
        END IF;
        IF NEW.status = 'confirmed_external_refund' THEN
            IF NEW.verification_proof_id IS NULL OR NEW.actor_kind <> 'system' THEN
                RAISE EXCEPTION 'Confirmed external refund requires system-verified channel proof'
                    USING ERRCODE = '23514';
            END IF;
            SELECT * INTO STRICT proof
            FROM payment_refund_verification_proofs
            WHERE id = NEW.verification_proof_id;
            IF proof.reversal_id <> NEW.reversal_id
               OR proof.outcome <> 'succeeded'
               OR proof.simulated
               OR NEW.external_reference IS DISTINCT FROM proof.external_refund_id THEN
                RAISE EXCEPTION 'Confirmed external refund proof mismatch'
                    USING ERRCODE = '23514';
            END IF;
        END IF;
        IF NEW.status = 'external_refund_failed' THEN
            IF NEW.verification_proof_id IS NULL OR NEW.actor_kind <> 'system' THEN
                RAISE EXCEPTION 'External refund failure requires verified channel failure proof'
                    USING ERRCODE = '23514';
            END IF;
            SELECT * INTO STRICT proof
            FROM payment_refund_verification_proofs
            WHERE id = NEW.verification_proof_id;
            IF proof.reversal_id <> NEW.reversal_id OR proof.outcome <> 'failed' THEN
                RAISE EXCEPTION 'External refund failure proof mismatch'
                    USING ERRCODE = '23514';
            END IF;
        END IF;
        IF NEW.status = 'external_refund_failed_unfrozen' THEN
            IF prev_status IS DISTINCT FROM 'external_refund_failed'
               OR NOT EXISTS (
                   SELECT 1 FROM customer_unit_purchase_reversal_releases rel
                   WHERE rel.reversal_id = NEW.reversal_id
               ) THEN
                RAISE EXCEPTION 'Unfreezing requires verified external_refund_failed status and a release record'
                    USING ERRCODE = '23514';
            END IF;
        END IF;
    END IF;

    IF NEW.external_reference IS NOT NULL
       AND NEW.status IN ('receipt_submitted_pending_verification', 'confirmed_external_refund')
       AND EXISTS (
           SELECT 1
           FROM customer_unit_purchase_refund_events other
           WHERE other.reversal_id <> NEW.reversal_id
             AND COALESCE(other.external_channel, '') = COALESCE(NEW.external_channel, '')
             AND other.external_reference = NEW.external_reference
             AND other.status IN ('receipt_submitted_pending_verification', 'confirmed_external_refund')
       ) THEN
        RAISE EXCEPTION 'External refund reference is already assigned to another reversal'
            USING ERRCODE = '23505';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER validate_customer_unit_purchase_refund_event
    BEFORE INSERT ON customer_unit_purchase_refund_events
    FOR EACH ROW EXECUTE FUNCTION validate_customer_unit_purchase_refund_event();

CREATE TRIGGER immutable_customer_unit_purchase_refund_event
    BEFORE UPDATE OR DELETE ON customer_unit_purchase_refund_events
    FOR EACH ROW EXECUTE FUNCTION reject_accounting_mutation();

-- Exclude explicitly unfrozen (verified external_refund_failed) reversals from
-- occupied ranges so exact original cash-backed lot intervals return cleanly.
CREATE OR REPLACE VIEW customer_unit_occupied_ranges AS
SELECT r.organization_id, r.attempt_id, r.lot_id, int8range(r.first_atom, r.end_atom, '[)') AS atoms
FROM customer_unit_reserved_ranges r
WHERE NOT EXISTS (SELECT 1 FROM customer_unit_resolutions c WHERE c.attempt_id = r.attempt_id)
UNION ALL
SELECT c.organization_id, c.attempt_id, c.lot_id, remaining.atoms
FROM customer_unit_consumed_ranges c
CROSS JOIN LATERAL unnest(
    int8multirange(int8range(c.first_atom, c.end_atom, '[)')) - COALESCE((
        SELECT range_agg(int8range(
            c.first_atom + GREATEST(0, r.first_atom - c.charge_offset),
            c.first_atom + LEAST(c.end_atom - c.first_atom, r.end_atom - c.charge_offset),
            '[)'
        ))
        FROM customer_unit_restorations r
        WHERE r.attempt_id = c.attempt_id
          AND r.first_atom < c.charge_offset + (c.end_atom - c.first_atom)
          AND r.end_atom > c.charge_offset
    ), '{}'::int8multirange)
) AS remaining(atoms)
UNION ALL
SELECT p.organization_id, NULL::uuid AS attempt_id, p.lot_id, int8range(p.first_atom, p.end_atom, '[)') AS atoms
FROM customer_unit_purchase_reversal_ranges p
WHERE NOT EXISTS (
    SELECT 1 FROM customer_unit_purchase_reversal_releases rel
    WHERE rel.reversal_id = p.reversal_id
);

-- Keep mode-change preview consistent with unfrozen reversals.
CREATE OR REPLACE FUNCTION niu_customer_unit_mode_preview(TEXT) RETURNS JSONB LANGUAGE SQL VOLATILE AS $preview$
WITH configuration AS MATERIALIZED (
    SELECT c.*, (SELECT max(revision) FROM customer_unit_definitions) AS definition_revision,
        (SELECT currency FROM platform_currency WHERE singleton) AS payment_currency
    FROM customer_unit_configuration c WHERE singleton
), consumed AS (
    SELECT lot_id, sum(end_atom - first_atom) AS atoms
    FROM customer_unit_consumed_ranges GROUP BY lot_id
), restored AS (
    SELECT c.lot_id, sum(LEAST(r.end_atom, c.charge_offset + c.end_atom - c.first_atom)
        - GREATEST(r.first_atom, c.charge_offset)) AS atoms
    FROM customer_unit_consumed_ranges c JOIN customer_unit_restorations r
        ON r.attempt_id = c.attempt_id AND r.first_atom < c.charge_offset + c.end_atom - c.first_atom
        AND r.end_atom > c.charge_offset GROUP BY c.lot_id
), reversed AS (
    SELECT p.lot_id, sum(p.end_atom - p.first_atom) AS atoms
    FROM customer_unit_purchase_reversal_ranges p
    WHERE NOT EXISTS (
        SELECT 1 FROM customer_unit_purchase_reversal_releases rel
        WHERE rel.reversal_id = p.reversal_id
    )
    GROUP BY p.lot_id
), facts(category, organization_id) AS MATERIALIZED (
    SELECT 'monetary_balance', organization_id FROM customer_balance_accounts WHERE posted_balance_nanos <> 0
    UNION ALL SELECT 'monetary_credit_facility', organization_id FROM customer_balance_accounts WHERE credit_limit_nanos > 0 OR unlimited_credit
    UNION ALL SELECT 'monetary_reservation', organization_id FROM customer_balance_reservations WHERE released_at IS NULL
    UNION ALL SELECT 'unposted_monetary_charge', c.organization_id FROM (
        SELECT attempt_id, organization_id, amount_nanos FROM customer_charges
        UNION ALL SELECT attempt_id, organization_id, amount_nanos FROM customer_media_charges
    ) c WHERE c.amount_nanos > 0 AND NOT EXISTS (
        SELECT 1 FROM customer_balance_entries e WHERE e.attempt_id = c.attempt_id AND e.kind = 'charge')
    UNION ALL SELECT 'pending_checkout', o.organization_id FROM customer_topup_orders o
        WHERE NOT EXISTS(SELECT 1 FROM customer_topup_settlements s WHERE s.order_id = o.id)
          AND NOT EXISTS(SELECT 1 FROM customer_topup_closures c WHERE c.order_id = o.id)
    UNION ALL SELECT 'unapplied_monetary_grant', p.organization_id FROM prepared_customer_balance_grants p
        WHERE NOT EXISTS(SELECT 1 FROM customer_balance_grants g
            WHERE g.organization_id = p.organization_id AND g.idempotency_key = p.idempotency_key)
    UNION ALL SELECT 'remaining_credits', l.organization_id FROM customer_unit_lots l
        LEFT JOIN consumed c ON c.lot_id = l.id
        LEFT JOIN restored r ON r.lot_id = l.id
        LEFT JOIN reversed rev ON rev.lot_id = l.id
        WHERE (l.expires_at IS NULL OR l.expires_at > statement_timestamp())
          AND l.credit_atoms - COALESCE(rev.atoms, 0) - COALESCE(c.atoms, 0) + COALESCE(r.atoms, 0) > 0
    UNION ALL SELECT 'credits_reservation', r.organization_id FROM customer_unit_reservations r
        WHERE NOT EXISTS(SELECT 1 FROM customer_unit_resolutions s WHERE s.attempt_id = r.attempt_id)
    UNION ALL SELECT 'unresolved_credits_charge', r.organization_id FROM (
        SELECT attempt_id FROM customer_unit_text_charges
        UNION ALL SELECT attempt_id FROM customer_unit_media_charges
    ) c JOIN customer_unit_reservations r USING(attempt_id)
        WHERE NOT EXISTS(SELECT 1 FROM customer_unit_resolutions s WHERE s.attempt_id = c.attempt_id)
    UNION ALL SELECT 'unsettled_customer_request', a.organization_id FROM attempts a
        WHERE (EXISTS(SELECT 1 FROM customer_attempt_tariffs t WHERE t.attempt_id = a.id)
            OR EXISTS(SELECT 1 FROM customer_media_attempt_pricing t WHERE t.attempt_id = a.id)
            OR EXISTS(SELECT 1 FROM customer_unit_attempt_tariffs t WHERE t.attempt_id = a.id)
            OR EXISTS(SELECT 1 FROM customer_unit_media_attempt_tariffs t WHERE t.attempt_id = a.id))
          AND (a.execution = 'may_have_executed' OR (a.execution = 'confirmed_completed'
            AND NOT EXISTS(SELECT 1 FROM customer_charges c WHERE c.attempt_id = a.id)
            AND NOT EXISTS(SELECT 1 FROM customer_media_charges c WHERE c.attempt_id = a.id)
            AND NOT EXISTS(SELECT 1 FROM customer_unit_resolutions c WHERE c.attempt_id = a.id AND c.kind = 'charge')))
    UNION ALL SELECT 'missing_unit_definition', NULL::uuid FROM configuration
        WHERE $1 = 'credits' AND definition_revision IS NULL
    UNION ALL SELECT 'missing_payment_currency', NULL::uuid FROM configuration
        WHERE $1 = 'credits' AND payment_currency IS NULL
    UNION ALL SELECT 'missing_purchase_rule', NULL::uuid FROM configuration c
        WHERE $1 = 'credits' AND c.payment_currency IS NOT NULL AND NOT EXISTS(SELECT 1 FROM customer_unit_purchase_rules r
            WHERE r.definition_revision = c.definition_revision AND r.payment_currency = c.payment_currency)
), categories AS (
    SELECT category, count(*) AS records, count(DISTINCT organization_id) AS organizations
    FROM facts GROUP BY category
), accounts AS (
    SELECT f.category, f.organization_id, o.name, count(*) AS records,
        row_number() OVER(PARTITION BY f.category ORDER BY o.name, f.organization_id) AS ordinal
    FROM facts f JOIN organizations o ON o.id = f.organization_id
    GROUP BY f.category, f.organization_id, o.name
)
SELECT jsonb_build_object(
    'revision', c.revision::text, 'billing_mode', c.billing_mode, 'target_mode', $1::text,
    'change_required', c.billing_mode <> $1, 'blockers_empty', NOT EXISTS(SELECT 1 FROM facts),
    'observed_at', to_char(statement_timestamp() AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'),
    'blockers', COALESCE((SELECT jsonb_agg(jsonb_build_object(
        'category', g.category, 'record_count', g.records::text, 'organization_count', g.organizations::text,
        'accounts_truncated', g.organizations > 100,
        'accounts', COALESCE((SELECT jsonb_agg(jsonb_build_object(
            'organization_id', a.organization_id, 'name', a.name, 'record_count', a.records::text
        ) ORDER BY a.ordinal) FROM accounts a WHERE a.category = g.category AND a.ordinal <= 100), '[]'::jsonb)
    ) ORDER BY g.category) FROM categories g), '[]'::jsonb),
    'preserved_configuration', jsonb_build_object(
        'monetary_workspace_limits', (SELECT count(*)::text FROM customer_workspace_spending_limits),
        'monetary_key_limits', (SELECT count(*)::text FROM customer_key_spending_limits WHERE limit_nanos IS NOT NULL),
        'monetary_text_tariffs', (SELECT count(*)::text FROM customer_tariffs WHERE current_revision IS NOT NULL),
        'monetary_retail_prices', (SELECT count(*)::text FROM platform_retail_price_heads WHERE current_revision IS NOT NULL),
        'monetary_media_rate_history', (SELECT count(*)::text FROM customer_media_rate_cards),
        'credits_text_tariffs', (SELECT count(DISTINCT model_alias)::text FROM customer_unit_text_tariffs)
    )
) FROM configuration c
$preview$;

-- Backfill sequence = 1 for all existing reversals so revision numbering matches
-- frontend reads consistently across upgraded and fresh databases.
INSERT INTO customer_unit_purchase_refund_events (
    id,
    reversal_id,
    organization_id,
    order_id,
    sequence,
    status,
    note,
    idempotency_key,
    actor_kind,
    actor_operator_id,
    created_at
)
SELECT
    r.id,
    r.id,
    r.organization_id,
    r.order_id,
    1,
    CASE
        WHEN r.provenance = 'simulated' OR r.refund_backing_nanos <= 0 THEN 'simulated_credits_withdrawn'
        ELSE 'awaiting_external_refund'
    END,
    CASE
        WHEN r.provenance = 'simulated' OR r.refund_backing_nanos <= 0 THEN 'Simulated or zero-cash-backing credits withdrawn; no external cash transfer'
        ELSE 'Credits reversed locally; external payment channel refund not yet verified'
    END,
    r.idempotency_key,
    r.actor_kind,
    r.actor_operator_id,
    r.created_at
FROM customer_unit_purchase_reversals r
WHERE NOT EXISTS (
    SELECT 1
    FROM customer_unit_purchase_refund_events e
    WHERE e.reversal_id = r.id
);
