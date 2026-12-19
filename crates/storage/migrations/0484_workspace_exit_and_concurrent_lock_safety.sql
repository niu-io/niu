-- Independent workspace suspension/reactivation and canonical lock-serialized
-- concurrency guards for organization and workspace deactivation.
--
-- Lock order across admission, dispatch, reservation, and lifecycle transitions:
--   customer_unit_configuration -> organizations -> projects -> api_keys -> attempts -> reservations
--
-- Lifecycle transitions acquire:
--   - Organization toggle: organizations FOR UPDATE
--   - Workspace toggle:    organizations FOR SHARE -> projects FOR UPDATE
-- Neither locks attempts, api_keys, or reservation tables, so concurrent toggles
-- serialize cleanly against admission/dispatch/reservation without deadlocks,
-- leaked dispatches, orphaned holds, or sibling workspace disruption.

ALTER TABLE projects
    ADD COLUMN IF NOT EXISTS deactivated_at TIMESTAMPTZ,
    ADD COLUMN IF NOT EXISTS deactivated_reason TEXT;

CREATE TABLE IF NOT EXISTS project_lifecycle_events (
    id UUID PRIMARY KEY,
    organization_id UUID NOT NULL,
    project_id UUID NOT NULL,
    action TEXT NOT NULL CHECK (action IN ('deactivated', 'reactivated')),
    reason TEXT,
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('installation', 'operator')),
    actor_operator_id UUID REFERENCES admin_operators(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    FOREIGN KEY (organization_id, project_id) REFERENCES projects(organization_id, id)
);

CREATE INDEX IF NOT EXISTS project_lifecycle_events_scope_idx
    ON project_lifecycle_events (organization_id, project_id, created_at DESC, id DESC);

-- Prevent accidental deletion of workspaces with financial, reservation, or request history.
CREATE OR REPLACE FUNCTION niu_preserve_project_financial_history()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM attempts WHERE organization_id = OLD.organization_id AND project_id = OLD.id)
       OR EXISTS (SELECT 1 FROM cost_reservations WHERE organization_id = OLD.organization_id AND project_id = OLD.id)
       OR EXISTS (SELECT 1 FROM customer_unit_reservations WHERE organization_id = OLD.organization_id AND project_id = OLD.id)
       OR EXISTS (SELECT 1 FROM customer_attempt_balance_accounts WHERE organization_id = OLD.organization_id AND project_id = OLD.id)
    THEN
        RAISE EXCEPTION 'workspace has financial or request history and cannot be deleted; suspend instead'
            USING ERRCODE = '23001';
    END IF;
    RETURN OLD;
END;
$$;

DROP TRIGGER IF EXISTS preserve_project_financial_history ON projects;
CREATE TRIGGER preserve_project_financial_history
    BEFORE DELETE ON projects
    FOR EACH ROW
    EXECUTE FUNCTION niu_preserve_project_financial_history();

-- Replace the earlier unlocked organization-only trigger with a canonical FOR SHARE
-- guard enforcing both organization and workspace active status across attempt
-- creation, dispatch transition (not_sent -> dispatched), and hold allocation,
-- while never blocking in-flight settlement or release updates.
DROP TRIGGER IF EXISTS block_deactivated_org_dispatch ON attempts;
DROP FUNCTION IF EXISTS niu_block_deactivated_org_dispatch();

CREATE OR REPLACE FUNCTION niu_block_deactivated_scope_dispatch()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    org_deactivated TIMESTAMPTZ;
    proj_deactivated TIMESTAMPTZ;
BEGIN
    SELECT deactivated_at INTO org_deactivated
    FROM organizations
    WHERE id = NEW.organization_id
    FOR SHARE;

    IF NOT FOUND OR org_deactivated IS NOT NULL THEN
        RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'organization is suspended and cannot start new dispatches';
    END IF;

    SELECT deactivated_at INTO proj_deactivated
    FROM projects
    WHERE organization_id = NEW.organization_id
      AND id = NEW.project_id
    FOR SHARE;

    IF NOT FOUND OR proj_deactivated IS NOT NULL THEN
        RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'workspace is suspended and cannot start new dispatches';
    END IF;

    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS block_deactivated_scope_attempt_insert ON attempts;
CREATE TRIGGER block_deactivated_scope_attempt_insert
    BEFORE INSERT ON attempts
    FOR EACH ROW
    EXECUTE FUNCTION niu_block_deactivated_scope_dispatch();

DROP TRIGGER IF EXISTS block_deactivated_scope_attempt_dispatch ON attempts;
CREATE TRIGGER block_deactivated_scope_attempt_dispatch
    BEFORE UPDATE ON attempts
    FOR EACH ROW
    WHEN (OLD.execution = 'not_sent' AND NEW.execution IS DISTINCT FROM 'not_sent' AND NEW.execution IS DISTINCT FROM 'confirmed_not_executed')
    EXECUTE FUNCTION niu_block_deactivated_scope_dispatch();

DROP TRIGGER IF EXISTS block_deactivated_scope_cost_reservation ON cost_reservations;
CREATE TRIGGER block_deactivated_scope_cost_reservation
    BEFORE INSERT ON cost_reservations
    FOR EACH ROW
    EXECUTE FUNCTION niu_block_deactivated_scope_dispatch();

DROP TRIGGER IF EXISTS block_deactivated_scope_unit_reservation ON customer_unit_reservations;
CREATE TRIGGER block_deactivated_scope_unit_reservation
    BEFORE INSERT ON customer_unit_reservations
    FOR EACH ROW
    EXECUTE FUNCTION niu_block_deactivated_scope_dispatch();

CREATE OR REPLACE FUNCTION niu_block_deactivated_scope_balance_reservation()
RETURNS trigger
LANGUAGE plpgsql
AS $$
DECLARE
    v_project_id UUID;
    org_deactivated TIMESTAMPTZ;
    proj_deactivated TIMESTAMPTZ;
BEGIN
    SELECT deactivated_at INTO org_deactivated
    FROM organizations
    WHERE id = NEW.organization_id
    FOR SHARE;

    IF NOT FOUND OR org_deactivated IS NOT NULL THEN
        RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'organization is suspended and cannot allocate holds';
    END IF;

    SELECT project_id INTO v_project_id
    FROM customer_attempt_balance_accounts
    WHERE attempt_id = NEW.attempt_id
      AND organization_id = NEW.organization_id;

    IF v_project_id IS NOT NULL THEN
        SELECT deactivated_at INTO proj_deactivated
        FROM projects
        WHERE organization_id = NEW.organization_id
          AND id = v_project_id
        FOR SHARE;

        IF NOT FOUND OR proj_deactivated IS NOT NULL THEN
            RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'workspace is suspended and cannot allocate holds';
        END IF;
    END IF;

    RETURN NEW;
END;
$$;

DROP TRIGGER IF EXISTS block_deactivated_scope_balance_reservation ON customer_balance_reservations;
CREATE TRIGGER block_deactivated_scope_balance_reservation
    BEFORE INSERT ON customer_balance_reservations
    FOR EACH ROW
    EXECUTE FUNCTION niu_block_deactivated_scope_balance_reservation();

-- Update fast-path admission to check organization and workspace suspension under
-- the canonical FOR SHARE OF c, o, p lock before any writes occur.
CREATE OR REPLACE FUNCTION niu_admit_priced_gateway_fast(
    p_organization_id UUID,
    p_project_id UUID,
    p_key_id UUID,
    p_operation_id UUID,
    p_attempt_id UUID,
    p_model TEXT,
    p_task_id TEXT,
    p_offer_revision TEXT,
    p_dispatch_provider TEXT,
    p_route_generation BIGINT,
    p_vendor_id UUID,
    p_model_alias TEXT,
    p_vendor_revision BIGINT,
    p_model_revision BIGINT,
    p_upstream_model TEXT,
    p_api_base TEXT,
    p_token_bound BIGINT,
    p_token_bound_estimator TEXT,
    p_has_guardrails BOOLEAN,
    p_ws_rev BIGINT,
    p_kp_rev BIGINT,
    p_ka_rev BIGINT,
    p_input_outcome TEXT,
    p_input_elapsed_ms BIGINT,
    p_input_detector_ids UUID[],
    p_price_revision_id UUID,
    p_prompt_bound BIGINT,
    p_completion_bound BIGINT,
    p_usage_reasoning BOOLEAN,
    p_usage_cached BOOLEAN,
    p_usage_cache_write BOOLEAN
) RETURNS TEXT
LANGUAGE plpgsql
VOLATILE
SET lock_timeout = '2s'
SET jit = off
AS $$
DECLARE
    v_billing_mode TEXT;
    v_org_deactivated TIMESTAMPTZ;
    v_proj_deactivated TIMESTAMPTZ;
    v_head_id UUID;
    v_head_model_alias TEXT;
    v_head_currency TEXT;
    v_selected_at BIGINT;
    v_cust_promos INTEGER := 0;
    v_global_promos INTEGER := 0;
    v_promo_id UUID;
    v_promo_org_id UUID;
    v_promotion_scope TEXT;
    v_existing_revision UUID;

    v_tariff_currency TEXT;
    v_prompt_rate BIGINT;
    v_completion_rate BIGINT;
    v_cached_prompt_rate BIGINT;
    v_cache_write_prompt_rate BIGINT;
    v_reasoning_completion_rate BIGINT;
    v_minimum_charge_nanos BIGINT;
    v_request_fee_nanos BIGINT;
    v_context_tiers JSONB;

    v_has_offer BOOLEAN := FALSE;
    v_offer_id UUID;
    v_offer_provider_id UUID;
    v_offer_revision UUID;
    v_offer_active BOOLEAN;
    v_offer_vendor_id UUID;
    v_route_vendor_id UUID;
    v_route_upstream_model TEXT;
    v_route_api_base TEXT;
    v_model_enabled BOOLEAN;
    v_vendor_enabled BOOLEAN;
    v_offer_qualified BOOLEAN;

    v_check_unsupported BOOLEAN;
    v_rows INTEGER;
    v_account_id UUID;
    v_prepaid BOOLEAN;
    v_zero_customer BOOLEAN;

    v_eff_prompt BIGINT;
    v_eff_completion BIGINT;
    v_exact_num NUMERIC;
    v_token_charge_num NUMERIC;
    v_total_num NUMERIC;
    v_maximum BIGINT;

    v_unlimited_credit BOOLEAN;
    v_posted_balance_nanos BIGINT;
    v_credit_limit_nanos BIGINT;
    v_attempt_execution TEXT;
    v_outcome BIGINT;
BEGIN
    IF p_prompt_bound < 0 OR p_completion_bound < 0 THEN
        RAISE EXCEPTION 'negative token bound' USING ERRCODE = 'P0009';
    END IF;

    -- 1. Canonical shared locks (customer_unit_configuration -> organizations -> projects).
    SELECT c.billing_mode, o.deactivated_at, p.deactivated_at
    INTO v_billing_mode, v_org_deactivated, v_proj_deactivated
    FROM customer_unit_configuration c
    JOIN organizations o ON o.id = p_organization_id
    JOIN projects p ON p.organization_id = p_organization_id AND p.id = p_project_id
    WHERE c.singleton
    FOR SHARE OF c, o, p;

    IF NOT FOUND THEN
        RAISE EXCEPTION 'tenant scope missing' USING ERRCODE = 'P0006';
    END IF;

    IF v_org_deactivated IS NOT NULL OR v_proj_deactivated IS NOT NULL THEN
        RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'organization or workspace is suspended';
    END IF;

    IF v_billing_mode = 'credits' THEN
        RETURN 'fallback';
    END IF;

    -- 2. Resolve platform retail text head and pre-materialized tariff revision
    --    BEFORE any writes, so unmaterialized / legacy / tiered / conflicting-promo
    --    requests can return 'fallback' cleanly with zero writes.
    WITH explicit_enrollment AS (
        SELECT e.price_id,
               CASE
                 WHEN e.price_id IS NULL THEN TRUE
                 ELSE EXISTS (
                   SELECT 1 FROM platform_retail_price_heads h
                   WHERE h.id = e.price_id
                     AND (
                       NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton)
                       OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = h.currency)
                     )
                 )
               END AS currency_valid
        FROM retail_text_enrollments e
        WHERE e.organization_id = p_organization_id
          AND e.project_id = p_project_id
          AND e.model_alias = p_model
    ), chosen_head AS (
        SELECT CASE
                 WHEN COALESCE((SELECT currency_valid FROM explicit_enrollment LIMIT 1), FALSE)
                   THEN (SELECT price_id FROM explicit_enrollment LIMIT 1)
                 ELSE (SELECT h.id
                       FROM platform_retail_price_heads h
                       JOIN platform_currency c ON c.singleton AND c.currency = h.currency
                       WHERE h.model_alias = p_model
                         AND h.rate_kind = 'text'
                         AND h.current_revision IS NOT NULL
                       LIMIT 1)
               END AS head_id
    ), locked_head AS MATERIALIZED (
        SELECT h.id, h.model_alias, h.currency, h.current_revision
        FROM chosen_head ch
        JOIN platform_retail_price_heads h ON h.id = ch.head_id
        JOIN platform_retail_standard_revisions s ON s.id = h.current_revision
        FOR SHARE OF h
    ), ts AS MATERIALIZED (
        SELECT floor(extract(epoch FROM clock_timestamp()))::BIGINT AS selected_at
        FROM locked_head
    ), active_promos AS MATERIALIZED (
        SELECT p.id, p.baseline_revision, p.customer_organization_id
        FROM locked_head lh
        CROSS JOIN ts
        JOIN platform_retail_promotions p ON p.head_id = lh.id
        LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id
        WHERE (p.customer_organization_id IS NULL OR p.customer_organization_id = p_organization_id)
          AND p.effective_from <= ts.selected_at
          AND LEAST(p.effective_until, COALESCE(r.effective_until, p.effective_until)) > ts.selected_at
        ORDER BY (p.customer_organization_id IS NOT NULL) DESC
        LIMIT 3
    ), top_promo AS (
        SELECT id, baseline_revision, customer_organization_id
        FROM active_promos
        LIMIT 1
    )
    SELECT lh.id,
           lh.model_alias,
           lh.currency,
           ts.selected_at,
           COALESCE((SELECT count(*)::INTEGER FROM active_promos WHERE customer_organization_id IS NOT NULL), 0),
           COALESCE((SELECT count(*)::INTEGER FROM active_promos WHERE customer_organization_id IS NULL), 0),
           tp.id,
           tp.customer_organization_id,
           m.revision_id
    INTO v_head_id,
         v_head_model_alias,
         v_head_currency,
         v_selected_at,
         v_cust_promos,
         v_global_promos,
         v_promo_id,
         v_promo_org_id,
         v_existing_revision
    FROM chosen_head ch
    LEFT JOIN locked_head lh ON lh.id = ch.head_id
    LEFT JOIN ts ON lh.id IS NOT NULL
    LEFT JOIN top_promo tp ON lh.id IS NOT NULL
    LEFT JOIN customer_tariffs t
      ON lh.id IS NOT NULL
     AND t.organization_id = p_organization_id
     AND t.project_id = p_project_id
     AND t.model_alias = p_model
    LEFT JOIN retail_text_materializations m
      ON t.id IS NOT NULL
     AND m.tariff_id = t.id
     AND m.price_id = lh.id
     AND m.standard_revision = COALESCE(tp.baseline_revision, lh.current_revision)
     AND m.promotion_revision IS NOT DISTINCT FROM tp.id;

    IF v_head_id IS NULL
       OR v_head_model_alias IS DISTINCT FROM p_model
       OR v_cust_promos > 1
       OR v_global_promos > 1
       OR v_existing_revision IS NULL
    THEN
        RETURN 'fallback';
    END IF;

    SELECT r.currency,
           r.prompt_rate,
           r.completion_rate,
           r.cached_prompt_rate,
           r.cache_write_prompt_rate,
           r.reasoning_completion_rate,
           r.minimum_charge_nanos,
           r.request_fee_nanos,
           r.context_tiers
    INTO v_tariff_currency,
         v_prompt_rate,
         v_completion_rate,
         v_cached_prompt_rate,
         v_cache_write_prompt_rate,
         v_reasoning_completion_rate,
         v_minimum_charge_nanos,
         v_request_fee_nanos,
         v_context_tiers
    FROM customer_tariff_revisions r
    WHERE r.id = v_existing_revision;

    IF NOT FOUND OR (v_context_tiers IS NOT NULL AND jsonb_array_length(v_context_tiers) > 0) THEN
        RETURN 'fallback';
    END IF;

    -- 3. Lock and validate provider offer (if present) before any writes.
    SELECT o.id,
           o.provider_id,
           o.current_revision,
           o.active,
           o.vendor_id,
           m.vendor_id,
           m.upstream_model,
           v.api_base,
           m.enabled,
           niu_model_has_enabled_vendor(m.alias),
           niu_offer_qualification_current(o.provider_id, o.id, o.current_revision)
    INTO v_offer_id,
         v_offer_provider_id,
         v_offer_revision,
         v_offer_active,
         v_offer_vendor_id,
         v_route_vendor_id,
         v_route_upstream_model,
         v_route_api_base,
         v_model_enabled,
         v_vendor_enabled,
         v_offer_qualified
    FROM provider_offers o
    JOIN vendor_models m ON m.alias = o.model_alias
    JOIN vendors v ON v.id = m.vendor_id
    WHERE o.model_alias = p_model_alias
    FOR SHARE OF o, m, v;

    IF FOUND THEN
        v_has_offer := TRUE;
        IF NOT (
            v_model_enabled
            AND v_vendor_enabled
            AND v_offer_active
            AND v_offer_qualified
            AND v_offer_revision IS NOT NULL
            AND v_offer_vendor_id = v_route_vendor_id
            AND v_route_upstream_model = p_upstream_model
            AND p_api_base IS NOT NULL
            AND rtrim(v_route_api_base, '/') = rtrim(p_api_base, '/')
        ) THEN
            RAISE EXCEPTION 'provider offer unavailable' USING ERRCODE = 'P0007';
        END IF;
    END IF;

    -- 4. Check unsupported token-category pricing before any writes so fallback
    --    returns exact StoreError::UnsupportedTokenPricing via the Rust path.
    v_check_unsupported := (NOT p_usage_cached) OR (NOT p_usage_cache_write) OR (NOT p_usage_reasoning);
    IF v_check_unsupported THEN
        IF ((NOT p_usage_reasoning) AND v_reasoning_completion_rate IS NOT NULL)
           OR ((NOT p_usage_cached) AND v_cached_prompt_rate IS NOT NULL)
           OR ((NOT p_usage_cache_write) AND v_cache_write_prompt_rate IS NOT NULL)
        THEN
            RETURN 'fallback';
        END IF;
        IF v_has_offer AND EXISTS (
            SELECT 1
            FROM provider_offer_revisions r
            WHERE r.id = v_offer_revision
              AND r.rate_kind = 'text'
              AND (
                  ((NOT p_usage_reasoning) AND r.reasoning_completion_rate IS NOT NULL)
                  OR ((NOT p_usage_cached) AND r.cached_prompt_rate IS NOT NULL)
                  OR ((NOT p_usage_cache_write) AND r.cache_write_prompt_rate IS NOT NULL)
                  OR EXISTS (
                      SELECT 1
                      FROM jsonb_array_elements(r.context_tiers) tier
                      WHERE (tier->>'minimum_input_tokens')::BIGINT <= p_prompt_bound
                        AND (
                            ((NOT p_usage_reasoning) AND tier->>'reasoning_completion_rate' IS NOT NULL)
                            OR ((NOT p_usage_cached) AND tier->>'cached_prompt_rate' IS NOT NULL)
                            OR ((NOT p_usage_cache_write) AND tier->>'cache_write_prompt_rate' IS NOT NULL)
                        )
                  )
              )
        ) THEN
            RETURN 'fallback';
        END IF;
    END IF;

    v_promotion_scope := CASE
        WHEN v_promo_id IS NULL THEN NULL
        WHEN v_promo_org_id IS NOT NULL THEN 'customer'
        ELSE 'global'
    END;

    -- 5. Insert operation, attempt, route/guardrail/token/tariff/offer bindings.
    INSERT INTO operations (id, organization_id, project_id, model_alias, task_id)
    VALUES (p_operation_id, p_organization_id, p_project_id, p_model, p_task_id);

    INSERT INTO attempts (
        id, organization_id, project_id, operation_id,
        resource_id, offer_revision, dispatch_provider, api_key_id
    )
    VALUES (
        p_attempt_id,
        p_organization_id,
        p_project_id,
        p_operation_id,
        p_model,
        p_offer_revision,
        p_dispatch_provider,
        (SELECT k.id FROM api_keys k
         WHERE k.organization_id = p_organization_id
           AND k.project_id = p_project_id
           AND k.id = p_key_id)
    );

    IF p_route_generation IS NOT NULL THEN
        INSERT INTO attempt_route_generations (attempt_id, generation)
        VALUES (p_attempt_id, p_route_generation);
    END IF;

    INSERT INTO managed_attempt_routes (
        attempt_id, vendor_id, model_alias, vendor_revision, model_revision,
        pool_alias, pool_revision, nonexecution_policy
    )
    SELECT p_attempt_id,
           p_vendor_id,
           p_model_alias,
           p_vendor_revision,
           p_model_revision,
           NULL,
           NULL,
           CASE
             WHEN adapter = 'openrouter' AND rtrim(api_base, '/') = 'https://openrouter.ai/api/v1'
               THEN 'openrouter-text-auth-rejection-v1'
             ELSE 'gateway-safe-preexecution-v2'
           END
    FROM vendors
    WHERE id = p_vendor_id AND revision = p_vendor_revision;

    GET DIAGNOSTICS v_rows = ROW_COUNT;
    IF v_rows <> 1 THEN
        RAISE EXCEPTION 'managed route changed' USING ERRCODE = 'P0024';
    END IF;

    IF p_token_bound IS NOT NULL THEN
        INSERT INTO key_attempt_token_bounds (attempt_id, token_bound, estimator)
        VALUES (p_attempt_id, p_token_bound, p_token_bound_estimator);
    END IF;

    IF p_has_guardrails THEN
        INSERT INTO inspected_guardrail_bindings (
            organization_id, project_id, attempt_id, key_id,
            workspace_revision, key_policy_revision, key_assignment_revision,
            input_outcome, input_elapsed_ms, input_detector_decision_ids
        )
        VALUES (
            p_organization_id, p_project_id, p_attempt_id, p_key_id,
            p_ws_rev, p_kp_rev, p_ka_rev,
            p_input_outcome, p_input_elapsed_ms, COALESCE(p_input_detector_ids, ARRAY[]::UUID[])
        );
    END IF;

    INSERT INTO customer_attempt_tariffs (attempt_id, revision_id)
    VALUES (p_attempt_id, v_existing_revision);

    INSERT INTO customer_attempt_balance_accounts (
        attempt_id, organization_id, project_id, account_id, currency
    )
    SELECT p_attempt_id, p_organization_id, p_project_id, c.id, c.currency
    FROM customer_balance_accounts c
    WHERE c.organization_id = p_organization_id AND c.currency = v_tariff_currency
    RETURNING account_id INTO v_account_id;

    INSERT INTO retail_text_operation_prices (
        operation_id, organization_id, project_id, revision_id, selected_at, promotion_scope
    )
    VALUES (
        p_operation_id, p_organization_id, p_project_id, v_existing_revision, v_selected_at, v_promotion_scope
    );

    IF v_has_offer THEN
        INSERT INTO provider_attempt_offers (attempt_id, provider_id, offer_id, revision_id)
        VALUES (p_attempt_id, v_offer_provider_id, v_offer_id, v_offer_revision);
    END IF;

    -- 6. Acquire workspace guardrail advisory xact lock and run post-binding checks.
    PERFORM pg_advisory_xact_lock(
        hashtextextended('niu-guardrails:' || p_organization_id::TEXT || ':' || p_project_id::TEXT, 0)
    );

    IF p_route_generation IS NOT NULL AND EXISTS (
        SELECT 1
        FROM routing_registry_generations g
        WHERE g.generation = p_route_generation
          AND (COALESCE(g.offer_revisions, g.compiled->'offers')->p_model_alias->>'current_revision')
              IS DISTINCT FROM CASE WHEN v_has_offer THEN v_offer_revision::TEXT ELSE NULL END
    ) THEN
        RAISE EXCEPTION 'published offer mismatch' USING ERRCODE = 'P0024';
    END IF;

    v_zero_customer := (
        v_prompt_rate = 0
        AND v_completion_rate = 0
        AND COALESCE(v_cached_prompt_rate, 0) = 0
        AND COALESCE(v_reasoning_completion_rate, 0) = 0
        AND COALESCE(v_cache_write_prompt_rate, 0) = 0
        AND v_minimum_charge_nanos = 0
        AND v_request_fee_nanos = 0
    );
    IF v_zero_customer AND (
        EXISTS (
            SELECT 1 FROM price_revisions p
            WHERE p.id = p_price_revision_id
              AND (p.cash_prompt_rate > 1 OR p.cash_completion_rate > 1
                   OR p.api_prompt_rate > 1 OR p.api_completion_rate > 1)
        ) OR (v_has_offer AND EXISTS (
            SELECT 1 FROM provider_offer_revisions pr
            WHERE pr.id = v_offer_revision
              AND pr.rate_kind = 'text'
              AND (pr.prompt_rate > 1 OR pr.completion_rate > 1
                   OR COALESCE(pr.cached_prompt_rate, 0) > 1
                   OR COALESCE(pr.reasoning_completion_rate, 0) > 1
                   OR COALESCE(pr.cache_write_prompt_rate, 0) > 1)
        ))
    ) THEN
        RAISE EXCEPTION 'zero customer tariff on paid route' USING ERRCODE = 'P0039';
    END IF;

    -- 7. Prepaid customer balance reservation (exact ceiling-division parity with Rust).
    v_prepaid := (v_account_id IS NOT NULL)
        OR EXISTS (SELECT 1 FROM customer_balance_accounts WHERE organization_id = p_organization_id);

    IF v_prepaid THEN
        IF v_account_id IS NULL THEN
            RAISE EXCEPTION 'missing prepaid balance account for tariff currency' USING ERRCODE = 'P0009';
        END IF;

        v_eff_prompt := CASE
            WHEN v_prompt_rate > 0 THEN v_prompt_rate
            ELSE GREATEST(COALESCE(v_cached_prompt_rate, 0), COALESCE(v_cache_write_prompt_rate, 0))
        END;
        v_eff_completion := CASE
            WHEN v_completion_rate > 0 THEN v_completion_rate
            ELSE COALESCE(v_reasoning_completion_rate, 0)
        END;

        IF v_eff_prompt < 0 OR v_eff_completion < 0 OR v_request_fee_nanos < 0 OR v_minimum_charge_nanos < 0 THEN
            RAISE EXCEPTION 'invalid tariff rates' USING ERRCODE = 'P0009';
        END IF;

        v_exact_num := p_prompt_bound::NUMERIC * v_eff_prompt::NUMERIC
                     + p_completion_bound::NUMERIC * v_eff_completion::NUMERIC;
        v_token_charge_num := div(v_exact_num + 999999, 1000000);
        IF v_token_charge_num < 0 OR v_token_charge_num > 9223372036854775807::NUMERIC THEN
            RAISE EXCEPTION 'prepaid charge overflow' USING ERRCODE = 'P0009';
        END IF;
        v_total_num := v_token_charge_num + v_request_fee_nanos::NUMERIC;
        IF v_total_num > 9223372036854775807::NUMERIC THEN
            RAISE EXCEPTION 'prepaid charge overflow' USING ERRCODE = 'P0009';
        END IF;
        v_maximum := GREATEST(v_total_num::BIGINT, v_minimum_charge_nanos);

        IF v_maximum = 0 AND (
            v_eff_prompt > 0 OR v_eff_completion > 0
            OR v_request_fee_nanos > 0 OR v_minimum_charge_nanos > 0
            OR v_prompt_rate > 0 OR v_completion_rate > 0
            OR COALESCE(v_cached_prompt_rate, 0) > 0
            OR COALESCE(v_cache_write_prompt_rate, 0) > 0
            OR COALESCE(v_reasoning_completion_rate, 0) > 0
        ) THEN
            v_maximum := 1;
        END IF;

        IF v_maximum > 0 THEN
            SELECT c.unlimited_credit, c.posted_balance_nanos, c.credit_limit_nanos
            INTO v_unlimited_credit, v_posted_balance_nanos, v_credit_limit_nanos
            FROM customer_balance_accounts c
            WHERE c.id = v_account_id
              AND c.organization_id = p_organization_id
              AND c.currency = v_tariff_currency
            FOR NO KEY UPDATE OF c;

            IF NOT FOUND THEN
                RAISE EXCEPTION 'balance account missing' USING ERRCODE = 'P0006';
            END IF;

            SELECT a.execution
            INTO v_attempt_execution
            FROM attempts a
            WHERE a.id = p_attempt_id
              AND a.organization_id = p_organization_id
              AND a.project_id = p_project_id
            FOR UPDATE OF a;

            IF NOT FOUND OR v_attempt_execution <> 'not_sent' THEN
                RAISE EXCEPTION 'attempt state changed' USING ERRCODE = 'P0006';
            END IF;

            IF NOT (v_unlimited_credit OR (v_posted_balance_nanos + v_credit_limit_nanos - niu_customer_account_outstanding(v_account_id) >= v_maximum)) THEN
                RAISE EXCEPTION 'insufficient customer balance' USING ERRCODE = 'P0008';
            END IF;

            INSERT INTO customer_balance_reservations (
                attempt_id, organization_id, account_id, currency, amount_nanos
            )
            VALUES (
                p_attempt_id, p_organization_id, v_account_id, v_tariff_currency, v_maximum
            );
        END IF;
    END IF;

    -- 8. Audited reservation + dispatch intent transition.
    v_outcome := niu_reserve_and_dispatch_gateway_audited(
        p_organization_id,
        p_project_id,
        p_key_id,
        p_attempt_id,
        p_price_revision_id,
        p_model,
        p_offer_revision,
        p_prompt_bound,
        p_completion_bound,
        TRUE
    );

    IF v_outcome <> 1 THEN
        UPDATE attempts
        SET api_key_id = NULL
        WHERE organization_id = p_organization_id
          AND project_id = p_project_id
          AND id = p_attempt_id
          AND execution = 'not_sent';

        UPDATE customer_balance_reservations
        SET released_at = now()
        WHERE attempt_id = p_attempt_id
          AND released_at IS NULL;

        IF v_outcome = -1 THEN
            RETURN 'guardrail_conflict';
        ELSIF v_outcome = -2 THEN
            RETURN 'rate_disabled';
        ELSIF v_outcome = -3 THEN
            RETURN 'rate_exceeded';
        ELSE
            RAISE EXCEPTION 'unexpected dispatch outcome' USING ERRCODE = 'P0006';
        END IF;
    END IF;

    RETURN 'dispatched';
END;
$$;

-- Update atomic reserve + dispatch to lock organizations -> projects -> api_keys
-- in canonical order and verify active organization and workspace status.
CREATE OR REPLACE FUNCTION niu_reserve_and_dispatch_gateway(
    p_organization_id UUID,
    p_project_id UUID,
    p_key_id UUID,
    p_attempt_id UUID,
    p_price_revision_id UUID,
    p_resource_id TEXT,
    p_offer_revision TEXT,
    p_prompt_bound BIGINT,
    p_completion_bound BIGINT
)
RETURNS VOID
LANGUAGE plpgsql VOLATILE AS $$
DECLARE
    account_eligible BOOLEAN;
    attempt_row RECORD;
    price_row RECORD;
    computed_amount NUMERIC;
    changed BIGINT;
    is_customer_funded BOOLEAN;
BEGIN
    IF p_prompt_bound < 0 OR p_completion_bound < 0 THEN
        RAISE EXCEPTION USING ERRCODE = 'P0009', MESSAGE = 'invalid token bound';
    END IF;

    -- Canonical shared locks: organizations -> projects -> api_keys before guardrails/holds.
    PERFORM k.id
      FROM organizations o
      JOIN projects p ON p.organization_id = o.id AND p.id = p_project_id
      JOIN api_keys k ON k.organization_id = p.organization_id AND k.project_id = p.id AND k.id = p_key_id
     WHERE o.id = p_organization_id
       AND o.deactivated_at IS NULL
       AND p.deactivated_at IS NULL
       AND k.revoked_at IS NULL
       AND k.expires_at > clock_timestamp()
       AND ('*' = ANY(k.allowed_models) OR p_resource_id = ANY(k.allowed_models))
     FOR SHARE OF o, p, k;
    IF NOT FOUND THEN
        RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'key or scope is unauthorized';
    END IF;

    PERFORM pg_advisory_xact_lock(hashtextextended('niu-guardrails:'||p_organization_id::text||':'||p_project_id::text,0));

    SELECT a.health='ready'
           AND a.refresh_owner IS NULL
           AND a.credential_revision=s.credential_revision
      INTO account_eligible
      FROM account_assignments s
      JOIN supplier_accounts a
        ON a.organization_id=s.organization_id
       AND a.project_id=s.project_id
       AND a.id=s.account_id
     WHERE s.organization_id=p_organization_id
       AND s.project_id=p_project_id
       AND s.attempt_id=p_attempt_id
     FOR SHARE OF s, a;
    IF FOUND AND account_eligible IS DISTINCT FROM TRUE THEN
        RAISE EXCEPTION USING ERRCODE = 'P0007', MESSAGE = 'supplier account is unavailable';
    END IF;

    SELECT a.execution, a.resource_id, a.offer_revision, o.model_alias
      INTO attempt_row
      FROM attempts a
      JOIN operations o
        ON o.organization_id=a.organization_id
       AND o.project_id=a.project_id
       AND o.id=a.operation_id
     WHERE a.organization_id=p_organization_id
       AND a.project_id=p_project_id
       AND a.id=p_attempt_id
       AND o.model_alias=p_resource_id
     FOR UPDATE OF a;
    IF NOT FOUND THEN
        RAISE EXCEPTION USING ERRCODE = 'P0006', MESSAGE = 'gateway attempt does not exist';
    END IF;
    IF attempt_row.execution <> 'not_sent'
       OR attempt_row.resource_id <> p_resource_id
       OR attempt_row.offer_revision <> p_offer_revision THEN
        RAISE EXCEPTION USING ERRCODE = 'P0006', MESSAGE = 'gateway attempt conflicts with admission';
    END IF;

    SELECT currency, cash_prompt_rate, cash_completion_rate
      INTO price_row
      FROM price_revisions
     WHERE organization_id=p_organization_id
       AND project_id=p_project_id
       AND id=p_price_revision_id
       AND resource_id=p_resource_id
       AND offer_revision=p_offer_revision;
    IF NOT FOUND THEN
        RAISE EXCEPTION USING ERRCODE = 'P0006', MESSAGE = 'price revision does not match route';
    END IF;

    IF EXISTS (SELECT 1 FROM cost_reservations WHERE attempt_id=p_attempt_id) THEN
        RAISE EXCEPTION USING ERRCODE = 'P0006', MESSAGE = 'gateway attempt already has a reservation';
    END IF;

    computed_amount := ceil((
        price_row.cash_prompt_rate::NUMERIC * p_prompt_bound::NUMERIC
        + price_row.cash_completion_rate::NUMERIC * p_completion_bound::NUMERIC
    ) / 1000000);
    IF computed_amount > 9223372036854775807::NUMERIC THEN
        RAISE EXCEPTION USING ERRCODE = 'P0009', MESSAGE = 'reservation exceeds supported amount';
    END IF;

    is_customer_funded := EXISTS (
        SELECT 1 FROM customer_balance_accounts
         WHERE organization_id=p_organization_id
           AND currency=price_row.currency
    ) OR EXISTS (
        SELECT 1 FROM customer_unit_reservations
         WHERE attempt_id=p_attempt_id
    );

    IF is_customer_funded THEN
        INSERT INTO project_budgets (organization_id, project_id, currency, limit_nanos)
        VALUES (p_organization_id, p_project_id, price_row.currency, 9223372036854775807)
        ON CONFLICT (organization_id, project_id) DO NOTHING;

        UPDATE project_budgets
           SET currency = price_row.currency,
               limit_nanos = 9223372036854775807,
               spent_nanos = 0
         WHERE organization_id = p_organization_id
           AND project_id = p_project_id
           AND currency <> price_row.currency
           AND reserved_nanos = 0;
    END IF;

    UPDATE project_budgets
       SET reserved_nanos=reserved_nanos + computed_amount::BIGINT
     WHERE organization_id=p_organization_id
       AND project_id=p_project_id
       AND currency=price_row.currency
       AND limit_nanos::NUMERIC - spent_nanos::NUMERIC - reserved_nanos::NUMERIC >= computed_amount
       AND EXISTS (
           SELECT 1 FROM api_keys k
            JOIN organizations o ON o.id = k.organization_id
            JOIN projects p ON p.organization_id = k.organization_id AND p.id = k.project_id
            WHERE k.id=p_key_id
              AND k.organization_id=p_organization_id
              AND k.project_id=p_project_id
              AND o.deactivated_at IS NULL
              AND p.deactivated_at IS NULL
              AND k.revoked_at IS NULL
              AND k.expires_at > clock_timestamp()
              AND ('*'=ANY(k.allowed_models) OR p_resource_id=ANY(k.allowed_models))
       );
    GET DIAGNOSTICS changed = ROW_COUNT;
    IF changed <> 1 THEN
        IF NOT EXISTS (
            SELECT 1 FROM api_keys k
             JOIN organizations o ON o.id = k.organization_id
             JOIN projects p ON p.organization_id = k.organization_id AND p.id = k.project_id
             WHERE k.id=p_key_id
               AND k.organization_id=p_organization_id
               AND k.project_id=p_project_id
               AND o.deactivated_at IS NULL
               AND p.deactivated_at IS NULL
               AND k.revoked_at IS NULL
               AND k.expires_at > clock_timestamp()
               AND ('*'=ANY(k.allowed_models) OR p_resource_id=ANY(k.allowed_models))
        ) THEN
            RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'key is unauthorized';
        END IF;
        RAISE EXCEPTION USING ERRCODE = 'P0039', MESSAGE = 'platform procurement is unavailable';
    END IF;

    INSERT INTO cost_reservations
        (attempt_id, organization_id, project_id, price_revision_id,
         reserved_nanos, prompt_bound, completion_bound)
    VALUES
        (p_attempt_id, p_organization_id, p_project_id, p_price_revision_id,
         computed_amount::BIGINT, p_prompt_bound, p_completion_bound);

    UPDATE attempts a
       SET execution='may_have_executed',
           dispatched_at=clock_timestamp(),
           api_key_id=p_key_id
     WHERE a.organization_id=p_organization_id
       AND a.project_id=p_project_id
       AND a.id=p_attempt_id
       AND a.execution='not_sent'
       AND EXISTS (
           SELECT 1 FROM api_keys k
            JOIN organizations o ON o.id = k.organization_id
            JOIN projects p ON p.organization_id = k.organization_id AND p.id = k.project_id
            WHERE k.id=p_key_id
              AND k.organization_id=p_organization_id
              AND k.project_id=p_project_id
              AND o.deactivated_at IS NULL
              AND p.deactivated_at IS NULL
              AND ('*'=ANY(k.allowed_models) OR a.resource_id=ANY(k.allowed_models))
              AND k.revoked_at IS NULL
              AND k.expires_at > clock_timestamp()
       )
       AND NOT EXISTS (
           SELECT 1 FROM account_assignments s
            WHERE s.organization_id=p_organization_id
              AND s.project_id=p_project_id
              AND s.attempt_id=a.id
              AND s.state <> 'held'
       )
       AND EXISTS (
           SELECT 1 FROM cost_reservations r
            WHERE r.organization_id=p_organization_id
              AND r.project_id=p_project_id
              AND r.attempt_id=a.id
              AND r.state='held'
       );
    GET DIAGNOSTICS changed = ROW_COUNT;
    IF changed <> 1 THEN
        IF NOT EXISTS (
            SELECT 1 FROM api_keys k
             JOIN organizations o ON o.id = k.organization_id
             JOIN projects p ON p.organization_id = k.organization_id AND p.id = k.project_id
             WHERE k.id=p_key_id
               AND k.organization_id=p_organization_id
               AND k.project_id=p_project_id
               AND o.deactivated_at IS NULL
               AND p.deactivated_at IS NULL
               AND k.revoked_at IS NULL
               AND k.expires_at > clock_timestamp()
               AND ('*'=ANY(k.allowed_models) OR p_resource_id=ANY(k.allowed_models))
        ) THEN
            RAISE EXCEPTION USING ERRCODE = 'P0005', MESSAGE = 'key is unauthorized';
        END IF;
        RAISE EXCEPTION USING ERRCODE = 'P0006', MESSAGE = 'gateway attempt changed during admission';
    END IF;
END;
$$;
