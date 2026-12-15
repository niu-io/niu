-- Runtime pre-dispatch procurement pinning, reservation upper-bound linkage,
-- modality-aware itemized provider payable breakdowns, and invoice reconciliation.

CREATE TABLE provider_attempt_procurement_bindings (
    attempt_id UUID PRIMARY KEY REFERENCES attempts(id) ON DELETE CASCADE,
    provider_id UUID NOT NULL REFERENCES provider_businesses(id),
    vendor_id UUID REFERENCES vendors(id),
    vendor_revision BIGINT,
    account_scope_key TEXT,
    model_alias TEXT NOT NULL,
    offer_id UUID NOT NULL,
    offer_revision_id UUID NOT NULL REFERENCES provider_offer_revisions(id),
    currency TEXT NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    agreement_id UUID REFERENCES procurement_agreements(id),
    agreement_revision BIGINT,
    agreement_basis_kind TEXT,
    agreement_timezone TEXT NOT NULL DEFAULT 'UTC',
    agreement_effective_from TIMESTAMPTZ,
    agreement_effective_until TIMESTAMPTZ,
    agreement_terms_json JSONB NOT NULL DEFAULT '[]'::jsonb,
    modality_rates_json JSONB NOT NULL DEFAULT '{}'::jsonb,
    time_window_band TEXT NOT NULL DEFAULT 'standard',
    prompt_bound BIGINT CHECK (prompt_bound IS NULL OR prompt_bound >= 0),
    completion_bound BIGINT CHECK (completion_bound IS NULL OR completion_bound >= 0),
    reserved_provider_bound_nanos BIGINT CHECK (
        reserved_provider_bound_nanos IS NULL OR reserved_provider_bound_nanos >= 0
    ),
    pinned_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp()
);

CREATE INDEX provider_attempt_procurement_bindings_provider_idx
    ON provider_attempt_procurement_bindings (provider_id, pinned_at DESC);

CREATE INDEX provider_attempt_procurement_bindings_agreement_idx
    ON provider_attempt_procurement_bindings (agreement_id)
    WHERE agreement_id IS NOT NULL;

CREATE TABLE provider_earning_breakdowns (
    attempt_id UUID PRIMARY KEY REFERENCES attempts(id) ON DELETE CASCADE,
    provider_id UUID NOT NULL REFERENCES provider_businesses(id),
    vendor_id UUID REFERENCES vendors(id),
    vendor_revision BIGINT,
    account_scope_key TEXT,
    model_alias TEXT NOT NULL,
    offer_revision_id UUID NOT NULL REFERENCES provider_offer_revisions(id),
    agreement_id UUID REFERENCES procurement_agreements(id),
    agreement_revision BIGINT,
    currency TEXT NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    timezone TEXT NOT NULL DEFAULT 'UTC',
    applied_time_band TEXT NOT NULL DEFAULT 'standard',
    context_minimum_input_tokens BIGINT,
    reserved_bound_nanos BIGINT CHECK (reserved_bound_nanos IS NULL OR reserved_bound_nanos >= 0),
    base_unadjusted_nanos BIGINT CHECK (base_unadjusted_nanos IS NULL OR base_unadjusted_nanos >= 0),
    settled_payable_nanos BIGINT CHECK (settled_payable_nanos IS NULL OR settled_payable_nanos >= 0),
    settlement_certainty TEXT NOT NULL CHECK (
        settlement_certainty IN ('verified', 'pending_reconciliation', 'uncertain')
    ),
    supported_dimensions JSONB NOT NULL DEFAULT '[]'::jsonb,
    unsupported_dimensions JSONB NOT NULL DEFAULT '[]'::jsonb,
    reconciliation_status TEXT NOT NULL DEFAULT 'not_required' CHECK (
        reconciliation_status IN ('not_required', 'pending_reconciliation', 'reconciled', 'disputed')
    ),
    reconciled_amount_nanos BIGINT CHECK (
        reconciled_amount_nanos IS NULL OR reconciled_amount_nanos >= 0
    ),
    variance_nanos BIGINT,
    variance_reason TEXT,
    reconciled_by_kind TEXT CHECK (
        reconciled_by_kind IS NULL OR reconciled_by_kind IN ('installation', 'operator')
    ),
    reconciled_by_id UUID,
    reconciled_at TIMESTAMPTZ,
    computation_tree JSONB NOT NULL DEFAULT '{}'::jsonb,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    -- Uncertain amounts MUST stay NULL (never fabricated as 0 or treated as settled payable).
    CHECK (settlement_certainty <> 'uncertain' OR settled_payable_nanos IS NULL),
    CHECK (settlement_certainty = 'uncertain' OR settled_payable_nanos IS NOT NULL)
);

CREATE INDEX provider_earning_breakdowns_provider_idx
    ON provider_earning_breakdowns (provider_id, created_at DESC);

CREATE INDEX provider_earning_breakdowns_reconcile_idx
    ON provider_earning_breakdowns (provider_id, reconciliation_status, created_at DESC)
    WHERE reconciliation_status IN ('pending_reconciliation', 'disputed');

-- Atomically pin the exact dispatched credential, credential revision, procurement
-- account scope, active deterministic procurement agreement (half-open [from, until)),
-- and pinned modality rate card whenever a commercial offer is bound to an attempt.
CREATE OR REPLACE FUNCTION niu_pin_attempt_procurement_binding()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
DECLARE
    v_vendor_id UUID;
    v_vendor_rev BIGINT;
    v_account_scope TEXT;
    v_model_alias TEXT;
    v_currency TEXT;
    v_ag_id UUID;
    v_ag_rev BIGINT;
    v_ag_basis TEXT;
    v_ag_tz TEXT := 'UTC';
    v_ag_from TIMESTAMPTZ;
    v_ag_until TIMESTAMPTZ;
    v_ag_terms JSONB := '[]'::jsonb;
    v_modality_rates JSONB := '{}'::jsonb;
    v_time_band TEXT := 'standard';
    v_now TIMESTAMPTZ := clock_timestamp();
BEGIN
    SELECT o.model_alias,
           COALESCE(mar.vendor_id, o.vendor_id),
           COALESCE(mar.vendor_revision, v.revision),
           r.currency
    INTO v_model_alias, v_vendor_id, v_vendor_rev, v_currency
    FROM provider_offers o
    JOIN provider_offer_revisions r ON r.id = NEW.revision_id
    LEFT JOIN managed_attempt_routes mar ON mar.attempt_id = NEW.attempt_id
    LEFT JOIN vendors v ON v.id = COALESCE(mar.vendor_id, o.vendor_id)
    WHERE o.id = NEW.offer_id;

    IF v_model_alias IS NULL OR v_currency IS NULL THEN
        RETURN NEW;
    END IF;

    IF v_vendor_id IS NOT NULL THEN
        SELECT meta.account_scope_key
        INTO v_account_scope
        FROM vendor_credential_metadata meta
        WHERE meta.vendor_id = v_vendor_id;

        SELECT COALESCE(vmr.pricing_details, '{}'::jsonb)
        INTO v_modality_rates
        FROM vendor_model_readiness vmr
        WHERE vmr.vendor_id = v_vendor_id
          AND vmr.model_alias = v_model_alias
          AND (v_vendor_rev IS NULL OR vmr.vendor_revision = v_vendor_rev)
        ORDER BY vmr.vendor_revision DESC
        LIMIT 1;

        IF v_modality_rates IS NULL THEN
            v_modality_rates := '{}'::jsonb;
        END IF;
    END IF;

    -- Select the single highest-priority active deterministic procurement agreement
    -- matching THIS dispatched credential/revision or proven procurement account at v_now:
    --   priority 1: exact credential + exact revision
    --   priority 2: exact credential (unpinned revision)
    --   priority 3: proven account_scope_key (never unproven NULL accounts!)
    --   priority 4: explicit model scope under the same provider
    SELECT a.id, a.revision, a.basis_kind, a.timezone,
           a.effective_from, a.effective_until, a.terms_json
    INTO v_ag_id, v_ag_rev, v_ag_basis, v_ag_tz, v_ag_from, v_ag_until, v_ag_terms
    FROM procurement_agreements a
    WHERE a.provider_id = NEW.provider_id
      AND a.status = 'active'
      AND a.parse_status = 'deterministic'
      AND a.currency = v_currency
      AND a.effective_from <= v_now
      AND (a.effective_until IS NULL OR a.effective_until > v_now)
      AND (cardinality(a.model_aliases) = 0 OR v_model_alias = ANY(a.model_aliases))
      AND (
          (a.scope_kind = 'credential' AND v_vendor_id IS NOT NULL AND a.vendor_id = v_vendor_id
              AND (a.vendor_revision IS NULL OR a.vendor_revision = v_vendor_rev))
          OR (a.scope_kind = 'account' AND v_account_scope IS NOT NULL
              AND a.account_scope_key = v_account_scope)
          OR (a.scope_kind = 'model' AND v_model_alias = ANY(a.model_aliases)
              AND (a.vendor_id IS NULL OR a.vendor_id = v_vendor_id)
              AND (a.account_scope_key IS NULL OR a.account_scope_key = v_account_scope))
      )
    ORDER BY
      CASE
          WHEN a.scope_kind = 'credential' AND a.vendor_revision IS NOT NULL THEN 1
          WHEN a.scope_kind = 'credential' THEN 2
          WHEN a.scope_kind = 'account' THEN 3
          ELSE 4
      END ASC,
      a.effective_from DESC,
      a.revision DESC
    LIMIT 1;

    IF v_ag_tz IS NULL THEN
        v_ag_tz := 'UTC';
    END IF;
    IF v_ag_terms IS NULL THEN
        v_ag_terms := '[]'::jsonb;
    END IF;

    IF (v_modality_rates->'source_rules'->>'holiday_calendar_absent_uses_peak_upper_bound')::boolean IS TRUE THEN
        v_time_band := 'holiday_calendar_absent_peak_bound';
    END IF;

    INSERT INTO provider_attempt_procurement_bindings (
        attempt_id, provider_id, vendor_id, vendor_revision, account_scope_key,
        model_alias, offer_id, offer_revision_id, currency,
        agreement_id, agreement_revision, agreement_basis_kind, agreement_timezone,
        agreement_effective_from, agreement_effective_until, agreement_terms_json,
        modality_rates_json, time_window_band, pinned_at
    ) VALUES (
        NEW.attempt_id, NEW.provider_id, v_vendor_id, v_vendor_rev, v_account_scope,
        v_model_alias, NEW.offer_id, NEW.revision_id, v_currency,
        v_ag_id, v_ag_rev, v_ag_basis, v_ag_tz,
        v_ag_from, v_ag_until, v_ag_terms,
        v_modality_rates, v_time_band, v_now
    )
    ON CONFLICT (attempt_id) DO NOTHING;

    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS trg_pin_attempt_procurement_binding ON provider_attempt_offers;
CREATE TRIGGER trg_pin_attempt_procurement_binding
    AFTER INSERT ON provider_attempt_offers
    FOR EACH ROW
    EXECUTE FUNCTION niu_pin_attempt_procurement_binding();

-- Link pre-dispatch token bounds from cost_reservations onto the pinned procurement
-- binding to compute a conservative provider reservation upper bound (taking max rate
-- across base/context tiers and max applicable agreement multiplier ceiling).
CREATE OR REPLACE FUNCTION niu_update_binding_reservation_bound()
RETURNS TRIGGER
LANGUAGE plpgsql
AS $$
DECLARE
    v_prompt_rate BIGINT;
    v_completion_rate BIGINT;
    v_tiers JSONB;
    v_terms JSONB;
    v_max_prompt BIGINT;
    v_max_completion BIGINT;
    v_max_mult_num NUMERIC := 10000;
    v_max_mult_den NUMERIC := 10000;
    v_tier JSONB;
    v_term JSONB;
    v_t_num NUMERIC;
    v_t_den NUMERIC;
    v_bound_num NUMERIC;
    v_bound_nanos BIGINT;
BEGIN
    SELECT r.prompt_rate, r.completion_rate, r.context_tiers, b.agreement_terms_json
    INTO v_prompt_rate, v_completion_rate, v_tiers, v_terms
    FROM provider_attempt_procurement_bindings b
    JOIN provider_offer_revisions r ON r.id = b.offer_revision_id
    WHERE b.attempt_id = NEW.attempt_id;

    IF v_prompt_rate IS NULL THEN
        RETURN NEW;
    END IF;

    v_max_prompt := v_prompt_rate;
    v_max_completion := v_completion_rate;

    IF jsonb_typeof(v_tiers) = 'array' THEN
        FOR v_tier IN SELECT jsonb_array_elements(v_tiers) LOOP
            IF (v_tier->>'prompt_rate') ~ '^[0-9]+$' THEN
                v_max_prompt := GREATEST(v_max_prompt, (v_tier->>'prompt_rate')::bigint);
            END IF;
            IF (v_tier->>'completion_rate') ~ '^[0-9]+$' THEN
                v_max_completion := GREATEST(v_max_completion, (v_tier->>'completion_rate')::bigint);
            END IF;
        END LOOP;
    END IF;

    IF jsonb_typeof(v_terms) = 'array' AND jsonb_array_length(v_terms) > 0 THEN
        -- Use conservative maximum rational multiplier across active agreement terms
        -- (e.g. if input is 80% and image is 100%, reservation ceiling stays 100%;
        -- if global agreement is 80%, ceiling is 80%; if surcharge is 120%, ceiling is 120%).
        v_max_mult_num := 0;
        v_max_mult_den := 10000;
        FOR v_term IN SELECT jsonb_array_elements(v_terms) LOOP
            IF (v_term->>'term_kind') IN ('multiplier', 'dimension_override', 'free_allowance', 'tiered_cap')
               AND (v_term->>'multiplier_num') ~ '^[0-9]+$'
               AND (v_term->>'multiplier_den') ~ '^[1-9][0-9]*$'
            THEN
                v_t_num := (v_term->>'multiplier_num')::numeric;
                v_t_den := (v_term->>'multiplier_den')::numeric;
                IF v_t_num * v_max_mult_den > v_max_mult_num * v_t_den THEN
                    v_max_mult_num := v_t_num;
                    v_max_mult_den := v_t_den;
                END IF;
            ELSIF (v_term->>'term_kind') IN ('dimension_override') THEN
                -- Unlisted dimensions remain at 100%
                IF 10000 * v_max_mult_den > v_max_mult_num * 10000 THEN
                    v_max_mult_num := 10000;
                    v_max_mult_den := 10000;
                END IF;
            END IF;
            -- If any dimension_override exists without covering all dimensions, ceiling is at least 100%.
            IF (v_term->>'term_kind') = 'dimension_override'
               AND 10000 * v_max_mult_den > v_max_mult_num * 10000
            THEN
                v_max_mult_num := 10000;
                v_max_mult_den := 10000;
            END IF;
        END LOOP;
        IF v_max_mult_num = 0 AND NOT EXISTS (
            SELECT 1 FROM jsonb_array_elements(v_terms) elem
            WHERE elem->>'term_kind' = 'free_allowance'
        ) THEN
            v_max_mult_num := 10000;
            v_max_mult_den := 10000;
        END IF;
    END IF;

    v_bound_num := (
        (NEW.prompt_bound::numeric * v_max_prompt::numeric
            + NEW.completion_bound::numeric * v_max_completion::numeric)
        * v_max_mult_num
    );
    IF v_bound_num <= 0 THEN
        v_bound_nanos := 0;
    ELSE
        v_bound_nanos := CEIL(v_bound_num / (1000000::numeric * v_max_mult_den))::bigint;
    END IF;

    UPDATE provider_attempt_procurement_bindings
    SET prompt_bound = NEW.prompt_bound,
        completion_bound = NEW.completion_bound,
        reserved_provider_bound_nanos = v_bound_nanos
    WHERE attempt_id = NEW.attempt_id;

    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS trg_update_binding_reservation_bound ON cost_reservations;
CREATE TRIGGER trg_update_binding_reservation_bound
    AFTER INSERT ON cost_reservations
    FOR EACH ROW
    EXECUTE FUNCTION niu_update_binding_reservation_bound();
