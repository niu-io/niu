-- Enforce exact half-open [effective_from, effective_until) runtime validity for
-- both active and scheduled procurement agreements, and enforce strict account and
-- credential-revision isolation across credential, account, and model scopes.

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

    -- Select the single highest-priority deterministic procurement agreement
    -- (active or scheduled) effective at exact instant v_now under half-open
    -- [effective_from, effective_until), strictly isolated to THIS credential,
    -- revision, or proven procurement account:
    --   priority 1: exact credential + exact revision
    --   priority 2: exact credential (unpinned revision)
    --   priority 3: proven account_scope_key (never unproven NULL accounts)
    --   priority 4: explicit model scope constrained by credential/revision/account
    SELECT a.id, a.revision, a.basis_kind, a.timezone,
           a.effective_from, a.effective_until, a.terms_json
    INTO v_ag_id, v_ag_rev, v_ag_basis, v_ag_tz, v_ag_from, v_ag_until, v_ag_terms
    FROM procurement_agreements a
    WHERE a.provider_id = NEW.provider_id
      AND a.status IN ('active', 'scheduled')
      AND a.parse_status = 'deterministic'
      AND a.currency = v_currency
      AND a.effective_from <= v_now
      AND (a.effective_until IS NULL OR a.effective_until > v_now)
      AND (cardinality(a.model_aliases) = 0 OR v_model_alias = ANY(a.model_aliases))
      AND (
          (a.scope_kind = 'credential'
              AND v_vendor_id IS NOT NULL
              AND a.vendor_id = v_vendor_id
              AND (a.vendor_revision IS NULL OR a.vendor_revision = v_vendor_rev))
          OR (a.scope_kind = 'account'
              AND v_account_scope IS NOT NULL
              AND a.account_scope_key IS NOT NULL
              AND a.account_scope_key = v_account_scope)
          OR (a.scope_kind = 'model'
              AND v_model_alias = ANY(a.model_aliases)
              AND (a.vendor_id IS NULL OR (v_vendor_id IS NOT NULL AND a.vendor_id = v_vendor_id))
              AND (a.vendor_revision IS NULL OR a.vendor_revision = v_vendor_rev)
              AND (a.account_scope_key IS NULL OR (v_account_scope IS NOT NULL AND a.account_scope_key = v_account_scope)))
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

CREATE INDEX IF NOT EXISTS procurement_agreements_live_window_idx
    ON procurement_agreements (provider_id, currency, effective_from, effective_until)
    WHERE status IN ('active', 'scheduled') AND parse_status = 'deterministic';
