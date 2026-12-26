-- Preserve exact route scope while enumerating only the owner's credential pool.
-- The primary key also serves personal and legacy models without an ownership row.
CREATE VIEW niu_model_serving_keys AS
    SELECT alias, vendor_id, enabled FROM vendor_models
    UNION ALL
    SELECT m.alias, sibling.id, m.enabled
    FROM vendor_models m
    JOIN vendors original ON original.id=m.vendor_id
    JOIN vendor_supplier_ownership owner_key ON owner_key.vendor_id=original.id
    JOIN vendor_supplier_ownership pool ON pool.provider_id=owner_key.provider_id
        AND pool.vendor_id<>original.id
    JOIN vendors sibling ON sibling.id=pool.vendor_id AND sibling.adapter=original.adapter
        AND rtrim(sibling.api_base,'/')=rtrim(original.api_base,'/')
    LEFT JOIN personal_vendor_ownership a ON a.vendor_id=original.id
    LEFT JOIN personal_vendor_ownership b ON b.vendor_id=sibling.id
    WHERE a.organization_id IS NOT DISTINCT FROM b.organization_id
      AND a.access_scope IS NOT DISTINCT FROM b.access_scope;

CREATE INDEX IF NOT EXISTS route_pool_enabled_candidates_gin
    ON model_route_pools USING gin(candidates jsonb_path_ops)
    WHERE organization_id IS NULL AND provider_managed AND enabled;

-- Use a statement snapshot for this read-only lookup.
ALTER FUNCTION niu_offer_qualification_current(UUID,UUID,UUID) STABLE;

CREATE OR REPLACE FUNCTION niu_model_has_healthy_vendor(p_model_alias TEXT)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1
        FROM niu_model_serving_keys m
        JOIN vendors cand ON cand.id=m.vendor_id
        LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = cand.id
        WHERE m.alias = p_model_alias
          AND m.enabled
          AND cand.enabled
          AND octet_length(cand.credential_ciphertext) > 0
          AND meta.paused_at IS NULL
          AND meta.retired_at IS NULL
          AND NOT niu_vendor_cooldown_isolated(cand.id)
          AND NOT niu_vendor_model_health_isolated(cand.id, m.alias)
    )
$$;

-- Returns the primary upstream health isolation issue code when `p_model_alias`
-- has at least one enabled serving key, none of which are currently healthy.
CREATE OR REPLACE FUNCTION niu_model_health_issue(p_model_alias TEXT)
RETURNS TEXT LANGUAGE SQL STABLE AS $$
    SELECT CASE
        WHEN NOT niu_model_has_enabled_vendor(p_model_alias) THEN NULL
        WHEN niu_model_has_healthy_vendor(p_model_alias) THEN NULL
        ELSE COALESCE(
            (
                SELECT CASE mh.status
                    WHEN 'region_unavailable' THEN 'upstream_region_unavailable'
                    WHEN 'not_found' THEN 'upstream_model_not_found'
                    WHEN 'rate_limited' THEN 'upstream_rate_limited'
                    ELSE 'upstream_refused'
                END
                FROM niu_model_serving_keys m
                JOIN vendors cand ON cand.id=m.vendor_id AND cand.enabled AND octet_length(cand.credential_ciphertext) > 0
                LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = cand.id
                JOIN vendor_model_health mh
                  ON mh.vendor_id = cand.id
                 AND mh.model_alias = m.alias
                WHERE m.alias = p_model_alias
                  AND meta.paused_at IS NULL
                  AND meta.retired_at IS NULL
                          AND niu_vendor_model_health_isolated(cand.id, m.alias)
                ORDER BY CASE mh.status
                    WHEN 'region_unavailable' THEN 1
                    WHEN 'refused' THEN 2
                    WHEN 'not_found' THEN 3
                    WHEN 'rate_limited' THEN 4
                    ELSE 5
                END, mh.last_checked_at DESC
                LIMIT 1
            ),
            'credential_cooling_down'
        )
    END
$$;

-- The attempt revision stays pinned. A pause is not a secret rotation.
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
    v_secret_revision BIGINT;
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
        SELECT meta.account_scope_key, meta.credential_secret_revision
        INTO v_account_scope, v_secret_revision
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
              AND (a.vendor_revision IS NULL OR a.vendor_revision = v_vendor_rev
                   OR (a.vendor_id = v_vendor_id AND a.vendor_revision BETWEEN v_secret_revision AND v_vendor_rev)))
          OR (a.scope_kind = 'account'
              AND v_account_scope IS NOT NULL
              AND a.account_scope_key IS NOT NULL
              AND a.account_scope_key = v_account_scope)
          OR (a.scope_kind = 'model'
              AND v_model_alias = ANY(a.model_aliases)
              AND (a.vendor_id IS NULL OR (v_vendor_id IS NOT NULL AND a.vendor_id = v_vendor_id))
              AND (a.vendor_revision IS NULL OR a.vendor_revision = v_vendor_rev
                   OR (a.vendor_id = v_vendor_id AND a.vendor_revision BETWEEN v_secret_revision AND v_vendor_rev))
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
