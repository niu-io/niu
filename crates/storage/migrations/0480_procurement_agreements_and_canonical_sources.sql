-- Account- and revision-scoped deterministic procurement agreements,
-- structured multi-term schedules (active + future + caps + monthly minimums +
-- quarterly rebates), optimistic concurrency, and half-open [from, until) validity.

CREATE TABLE procurement_agreements (
    id UUID PRIMARY KEY,
    provider_id UUID NOT NULL REFERENCES provider_businesses(id) ON DELETE CASCADE,
    vendor_id UUID REFERENCES vendors(id) ON DELETE CASCADE,
    vendor_revision BIGINT,
    account_scope_key TEXT,
    scope_kind TEXT NOT NULL CHECK (scope_kind IN ('account', 'credential', 'model')),
    model_aliases TEXT[] NOT NULL DEFAULT ARRAY[]::text[],
    basis_kind TEXT NOT NULL CHECK (basis_kind IN ('official_list', 'channel_advertised', 'custom_net')),
    currency TEXT NOT NULL CHECK (currency ~ '^[A-Z]{3}$'),
    timezone TEXT NOT NULL DEFAULT 'UTC',
    effective_from TIMESTAMPTZ NOT NULL,
    effective_until TIMESTAMPTZ,
    status TEXT NOT NULL CHECK (status IN ('draft', 'active', 'scheduled', 'superseded', 'cancelled')),
    pricing_wait_status TEXT NOT NULL DEFAULT 'resolved' CHECK (
        pricing_wait_status IN ('resolved', 'awaiting_official_reference', 'missing_agreement')
    ),
    revision BIGINT NOT NULL DEFAULT 1 CHECK (revision >= 1),
    raw_expression TEXT,
    parse_status TEXT NOT NULL DEFAULT 'deterministic' CHECK (
        parse_status IN ('deterministic', 'draft_ambiguous', 'draft_unsupported')
    ),
    parse_gaps JSONB NOT NULL DEFAULT '[]'::jsonb,
    terms_json JSONB NOT NULL DEFAULT '[]'::jsonb,
    computation_tree JSONB NOT NULL DEFAULT '{}'::jsonb,
    idempotency_key UUID NOT NULL UNIQUE,
    created_by_kind TEXT NOT NULL CHECK (created_by_kind IN ('installation', 'operator')),
    created_by_id UUID,
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    cancelled_at TIMESTAMPTZ,
    CHECK (effective_until IS NULL OR effective_until > effective_from),
    CHECK (status = 'draft' OR parse_status = 'deterministic'),
    CHECK (scope_kind <> 'credential' OR vendor_id IS NOT NULL)
);

CREATE INDEX procurement_agreements_provider_status_idx
    ON procurement_agreements (provider_id, status, effective_from DESC);

CREATE INDEX procurement_agreements_vendor_idx
    ON procurement_agreements (vendor_id, vendor_revision, status)
    WHERE vendor_id IS NOT NULL;

CREATE INDEX procurement_agreements_account_scope_idx
    ON procurement_agreements (provider_id, account_scope_key, status)
    WHERE account_scope_key IS NOT NULL;

CREATE TABLE procurement_agreement_terms (
    id UUID PRIMARY KEY,
    agreement_id UUID NOT NULL REFERENCES procurement_agreements(id) ON DELETE CASCADE,
    term_order INT NOT NULL CHECK (term_order >= 0),
    term_kind TEXT NOT NULL CHECK (
        term_kind IN (
            'multiplier',
            'dimension_override',
            'tiered_cap',
            'monthly_minimum',
            'quarterly_rebate',
            'free_allowance',
            'fixed_fee',
            'surcharge_threshold'
        )
    ),
    applies_to_dimension TEXT,
    multiplier_num BIGINT CHECK (multiplier_num IS NULL OR multiplier_num >= 0),
    multiplier_den BIGINT CHECK (multiplier_den IS NULL OR multiplier_den > 0),
    threshold_nanos BIGINT CHECK (threshold_nanos IS NULL OR threshold_nanos >= 0),
    extra_amount_nanos BIGINT CHECK (extra_amount_nanos IS NULL OR extra_amount_nanos >= 0),
    cap_tokens BIGINT CHECK (cap_tokens IS NULL OR cap_tokens > 0),
    cap_months INT CHECK (cap_months IS NULL OR cap_months > 0),
    minimum_spend_nanos BIGINT CHECK (minimum_spend_nanos IS NULL OR minimum_spend_nanos >= 0),
    account_shared BOOLEAN NOT NULL DEFAULT FALSE,
    effective_from TIMESTAMPTZ NOT NULL,
    effective_until TIMESTAMPTZ,
    metadata JSONB NOT NULL DEFAULT '{}'::jsonb,
    CHECK (effective_until IS NULL OR effective_until > effective_from),
    UNIQUE (agreement_id, term_order)
);

CREATE INDEX procurement_agreement_terms_agreement_idx
    ON procurement_agreement_terms (agreement_id, term_order);
