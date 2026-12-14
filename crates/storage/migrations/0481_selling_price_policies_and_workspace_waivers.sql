-- Unified authorized commercial selling policies (R1 / .66 / .59) and verified
-- canonical model identity for multi-source provider_managed pools (S1 / .68).
-- Purely additive on top of 0480 so all existing 0480 installations upgrade cleanly.

CREATE TABLE IF NOT EXISTS commercial_selling_policies (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    scope_type TEXT NOT NULL
        CHECK (scope_type IN ('platform_standard', 'workspace')),
    organization_id UUID REFERENCES organizations(id) ON DELETE CASCADE,
    project_id UUID REFERENCES projects(id) ON DELETE CASCADE,
    provider_id UUID REFERENCES provider_businesses(id) ON DELETE CASCADE,
    account_scope_key TEXT
        CHECK (account_scope_key IS NULL OR char_length(btrim(account_scope_key)) BETWEEN 1 AND 200),
    model_scope_key TEXT NOT NULL
        CHECK (char_length(btrim(model_scope_key)) BETWEEN 1 AND 200),
    model_scope JSONB NOT NULL,
    rule_kind TEXT NOT NULL
        CHECK (rule_kind IN (
            'workspace_waiver',
            'pass_through_verified_upstream',
            'verified_publisher_list',
            'fixed_rate'
        )),
    currency TEXT NOT NULL CHECK (char_length(currency) = 3),
    fixed_prompt_rate BIGINT CHECK (fixed_prompt_rate IS NULL OR fixed_prompt_rate >= 0),
    fixed_completion_rate BIGINT CHECK (fixed_completion_rate IS NULL OR fixed_completion_rate >= 0),
    allow_overwrite_existing BOOLEAN NOT NULL DEFAULT FALSE,
    status TEXT NOT NULL DEFAULT 'active'
        CHECK (status IN ('active', 'superseded', 'revoked', 'dismissed')),
    version BIGINT NOT NULL DEFAULT 1 CHECK (version >= 1),
    effective_from TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp(),
    effective_until TIMESTAMPTZ,
    statement_summary TEXT NOT NULL DEFAULT '',
    idempotency_key TEXT,
    authorized_by_actor TEXT NOT NULL DEFAULT 'installation',
    authorized_at TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT statement_timestamp(),
    CONSTRAINT commercial_selling_policies_scope_target_check
        CHECK (
            (scope_type = 'platform_standard' AND organization_id IS NULL AND project_id IS NULL AND rule_kind <> 'workspace_waiver')
            OR (scope_type = 'workspace' AND organization_id IS NOT NULL AND project_id IS NOT NULL)
        ),
    CONSTRAINT commercial_selling_policies_fixed_rate_check
        CHECK (
            rule_kind <> 'fixed_rate'
            OR (fixed_prompt_rate IS NOT NULL AND fixed_completion_rate IS NOT NULL)
        ),
    CONSTRAINT commercial_selling_policies_effective_window_check
        CHECK (effective_until IS NULL OR effective_until > effective_from)
);

CREATE UNIQUE INDEX IF NOT EXISTS idx_commercial_selling_policies_idempotency
    ON commercial_selling_policies (
        scope_type,
        COALESCE(organization_id, '00000000-0000-0000-0000-000000000000'::uuid),
        COALESCE(project_id, '00000000-0000-0000-0000-000000000000'::uuid),
        idempotency_key
    )
    WHERE idempotency_key IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_commercial_selling_policies_active_lookup
    ON commercial_selling_policies (status, scope_type, provider_id, effective_from DESC)
    WHERE status = 'active';

-- S1 (.68): Explicit verified canonical identity and runtime version/protocol
-- signature on concrete vendor_models routes so internal collision-free route
-- aliases (e.g. `provider/model`) never pollute public model identity, while
-- incompatible versions/revisions sharing a display name stay isolated.
ALTER TABLE vendor_models
    ADD COLUMN IF NOT EXISTS canonical_model_id TEXT
        CHECK (canonical_model_id IS NULL OR char_length(btrim(canonical_model_id)) BETWEEN 1 AND 200),
    ADD COLUMN IF NOT EXISTS verified_identity_signature TEXT
        CHECK (verified_identity_signature IS NULL OR char_length(btrim(verified_identity_signature)) BETWEEN 1 AND 300);

CREATE INDEX IF NOT EXISTS idx_vendor_models_canonical_model_id
    ON vendor_models (canonical_model_id)
    WHERE canonical_model_id IS NOT NULL;

-- Note: Do NOT UPDATE vendor_models inside SQL migrations because vendor_models is
-- protected by niu_require_registry_writer() + niu_require_registry_publication()
-- once routing_registry_active is populated (.72). Existing pre-0481 routes are
-- transparently resolved via COALESCE(..., vm.canonical_model_id, vmr.canonical_model_id, ...)
-- and promoted atomically through begin_route_write() / commit_route_write() on reconciliation.

-- Extend 0475's provider_managed pool triggers to honor explicit verified
-- `vendor_models.canonical_model_id` (alongside `niu_public_model_id`) while
-- strictly enforcing `verified_identity_signature` compatibility so distinct
-- revisions sharing a name can never silently merge.
CREATE OR REPLACE FUNCTION niu_attach_provider_model() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    model_id text;
    new_sig text;
    saved model_route_pools%ROWTYPE;
    candidate jsonb;
BEGIN
    SELECT COALESCE(niu_public_model_id(v.api_base, m.upstream_model), m.canonical_model_id),
           m.verified_identity_signature
      INTO model_id, new_sig
    FROM vendor_models m
    JOIN vendors v ON v.id = m.vendor_id
    JOIN provider_offer_revisions r ON r.id = NEW.current_revision
    WHERE m.alias = NEW.model_alias
      AND v.id = NEW.vendor_id
      AND r.rate_kind = 'text'
      AND m.public_catalog
      AND NOT (m.capabilities ? 'video_schema')
      AND NOT EXISTS (SELECT 1 FROM personal_vendor_ownership WHERE vendor_id = v.id);

    IF model_id IS NULL OR model_id = NEW.model_alias THEN
        RETURN NEW;
    END IF;

    PERFORM pg_advisory_xact_lock(hashtextextended('niu-route-pool:' || model_id, 0));
    SELECT * INTO saved FROM model_route_pools WHERE alias = model_id FOR UPDATE;
    IF EXISTS (
        SELECT 1 FROM routing_registry_generations g
        JOIN routing_registry_active a USING (generation)
        WHERE (g.compiled->'static_models') ? model_id
    ) OR (saved.alias IS NOT NULL AND NOT saved.provider_managed) THEN
        RAISE EXCEPTION 'model identity conflict' USING ERRCODE = 'P0024';
    END IF;

    -- Reject incompatible observed runtime identity signatures inside the same pool.
    IF new_sig IS NOT NULL AND saved.alias IS NOT NULL THEN
        IF EXISTS (
            SELECT 1
            FROM jsonb_array_elements(saved.candidates) AS elem
            JOIN vendor_models existing_m ON existing_m.alias = elem->>'alias'
            WHERE existing_m.alias <> NEW.model_alias
              AND existing_m.verified_identity_signature IS NOT NULL
              AND existing_m.verified_identity_signature <> new_sig
        ) THEN
            RAISE EXCEPTION 'model identity signature conflict' USING ERRCODE = 'P0024';
        END IF;
    END IF;

    candidate := jsonb_build_array(jsonb_build_object(
        'alias', NEW.model_alias, 'priority', 0, 'weight', 1, 'enabled', true
    ));
    IF saved.alias IS NULL THEN
        IF EXISTS (SELECT 1 FROM vendor_models WHERE alias = model_id) THEN
            IF NOT EXISTS (
                SELECT 1
                FROM vendor_models m
                JOIN vendors v ON v.id = m.vendor_id
                JOIN provider_offers o ON o.model_alias = m.alias AND o.vendor_id = v.id
                JOIN provider_offer_revisions r ON r.id = o.current_revision
                WHERE m.alias = model_id
                  AND m.public_catalog
                  AND r.rate_kind = 'text'
                  AND COALESCE(niu_public_model_id(v.api_base, m.upstream_model), m.canonical_model_id, m.alias) = model_id
                  AND (new_sig IS NULL OR m.verified_identity_signature IS NULL OR m.verified_identity_signature = new_sig)
                  AND NOT (m.capabilities ? 'video_schema')
                  AND NOT EXISTS (SELECT 1 FROM personal_vendor_ownership WHERE vendor_id = v.id)
            ) THEN
                RAISE EXCEPTION 'model identity conflict' USING ERRCODE = 'P0024';
            END IF;
            candidate := jsonb_build_array(jsonb_build_object(
                'alias', model_id, 'priority', 0, 'weight', 1, 'enabled', true
            )) || candidate;
        END IF;
        INSERT INTO model_route_pools(alias, public_catalog, enabled, revision, candidates, provider_managed)
        VALUES(model_id, true, true, 1, candidate, true)
        RETURNING * INTO saved;
    ELSIF saved.candidates @> candidate THEN
        RETURN NEW;
    ELSE
        UPDATE model_route_pools
        SET candidates = candidates || candidate,
            revision = revision + 1
        WHERE alias = model_id
        RETURNING * INTO saved;
    END IF;
    INSERT INTO model_route_pool_history(alias, revision, slug, public_catalog, billing_mode, enabled, candidates, rules, default_action)
    VALUES(saved.alias, saved.revision, saved.slug, saved.public_catalog, saved.billing_mode, saved.enabled,
           saved.candidates, saved.rules, saved.default_action);
    RETURN NEW;
END;
$$;

CREATE OR REPLACE FUNCTION niu_guard_provider_model_identity() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (
        SELECT 1
        FROM model_route_pools p
        JOIN vendor_models m ON m.alias = NEW.model_alias
        JOIN vendors v ON v.id = m.vendor_id
        WHERE p.provider_managed
          AND p.candidates @> jsonb_build_array(jsonb_build_object('alias', m.alias))
          AND p.alias IS DISTINCT FROM COALESCE(niu_public_model_id(v.api_base, m.upstream_model), m.canonical_model_id, m.alias)
    ) THEN
        RAISE EXCEPTION 'provider model identity changed' USING ERRCODE = 'P0024';
    END IF;
    RETURN NEW;
END;
$$;
