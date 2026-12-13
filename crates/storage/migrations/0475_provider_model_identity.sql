-- Keep route keys, grants and historical settlement references immutable.
-- A managed pool owns the shared retail identity. Operator pools are separate.
ALTER TABLE model_route_pools ADD COLUMN provider_managed boolean NOT NULL DEFAULT false;

CREATE FUNCTION niu_public_model_id(endpoint text, upstream text)
RETURNS text LANGUAGE sql IMMUTABLE STRICT AS $$
    WITH source AS (
        SELECT CASE rtrim(endpoint, '/')
            WHEN 'https://generativelanguage.googleapis.com/v1beta' THEN
                'google/' || regexp_replace(upstream, '^models/', '')
            WHEN 'https://api.openai.com/v1' THEN 'openai/' || upstream
            WHEN 'https://api.anthropic.com/v1' THEN 'anthropic/' || upstream
            WHEN 'https://api.deepseek.com' THEN 'deepseek/' || upstream
            WHEN 'https://api.deepseek.com/v1' THEN 'deepseek/' || upstream
            WHEN 'https://dashscope.aliyuncs.com/compatible-mode/v1' THEN 'qwen/' || upstream
            WHEN 'https://openrouter.ai/api/v1' THEN upstream
            WHEN 'https://api.qnaigc.com/v1' THEN upstream
            WHEN 'https://api.babelark.ai/v1' THEN upstream
            WHEN 'https://fastrouter.wecitytech.com/v1' THEN upstream
        END AS qualified
    )
    SELECT CASE
        WHEN qualified ~ '^(google|openai|anthropic|deepseek|qwen)/[a-z0-9][a-z0-9._-]*$'
          AND length(qualified) <= 200 THEN qualified
    END FROM source
$$;

-- The offer activation and the revision used by admission commit together.
CREATE FUNCTION niu_attach_provider_model() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    model_id text;
    saved model_route_pools%ROWTYPE;
    candidate jsonb;
BEGIN
    SELECT niu_public_model_id(v.api_base, m.upstream_model) INTO model_id
    FROM vendor_models m JOIN vendors v ON v.id=m.vendor_id
    JOIN provider_offer_revisions r ON r.id=NEW.current_revision
    WHERE m.alias=NEW.model_alias AND v.id=NEW.vendor_id AND r.rate_kind='text'
      AND m.public_catalog AND NOT (m.capabilities ? 'video_schema')
      AND NOT EXISTS (SELECT 1 FROM personal_vendor_ownership WHERE vendor_id=v.id);
    IF model_id IS NULL OR model_id=NEW.model_alias THEN RETURN NEW; END IF;

    PERFORM pg_advisory_xact_lock(hashtextextended('niu-route-pool:'||model_id,0));
    SELECT * INTO saved FROM model_route_pools WHERE alias=model_id FOR UPDATE;
    IF EXISTS (SELECT 1 FROM routing_registry_generations g JOIN routing_registry_active a USING(generation)
                   WHERE (g.compiled->'static_models') ? model_id)
        OR (saved.alias IS NOT NULL AND NOT saved.provider_managed)
    THEN RAISE EXCEPTION 'model identity conflict' USING ERRCODE='P0024'; END IF;
    candidate := jsonb_build_array(jsonb_build_object(
        'alias',NEW.model_alias,'priority',0,'weight',1,'enabled',true));
    IF saved.alias IS NULL THEN
        -- An existing developer/model route can already carry retail prices and grants.
        -- Keep it as a concrete candidate only if its provenance matches exactly.
        IF EXISTS (SELECT 1 FROM vendor_models WHERE alias=model_id) THEN
            IF NOT EXISTS (
                SELECT 1 FROM vendor_models m
                JOIN vendors v ON v.id=m.vendor_id
                JOIN provider_offers o ON o.model_alias=m.alias AND o.vendor_id=v.id
                JOIN provider_offer_revisions r ON r.id=o.current_revision
                WHERE m.alias=model_id AND m.public_catalog AND r.rate_kind='text'
                  AND niu_public_model_id(v.api_base,m.upstream_model)=model_id
                  AND NOT (m.capabilities ? 'video_schema')
                  AND NOT EXISTS (SELECT 1 FROM personal_vendor_ownership WHERE vendor_id=v.id)
            ) THEN RAISE EXCEPTION 'model identity conflict' USING ERRCODE='P0024'; END IF;
            candidate := jsonb_build_array(jsonb_build_object(
                'alias',model_id,'priority',0,'weight',1,'enabled',true)) || candidate;
        END IF;
        INSERT INTO model_route_pools(alias,public_catalog,enabled,revision,candidates,provider_managed)
        VALUES(model_id,true,true,1,candidate,true) RETURNING * INTO saved;
    ELSIF saved.candidates @> candidate THEN
        RETURN NEW;
    ELSE
        UPDATE model_route_pools SET candidates=candidates||candidate,revision=revision+1
        WHERE alias=model_id RETURNING * INTO saved;
    END IF;
    INSERT INTO model_route_pool_history(alias,revision,slug,public_catalog,billing_mode,enabled,candidates,rules,default_action)
    VALUES(saved.alias,saved.revision,saved.slug,saved.public_catalog,saved.billing_mode,saved.enabled,
           saved.candidates,saved.rules,saved.default_action);
    RETURN NEW;
END;
$$;

CREATE TRIGGER attach_provider_model AFTER UPDATE OF active ON provider_offers
    FOR EACH ROW WHEN (NEW.active) EXECUTE FUNCTION niu_attach_provider_model();

-- A route referenced by an existing pool cannot silently switch model identity
-- when a credential endpoint or mapping is edited. Recheck on activation.
CREATE FUNCTION niu_guard_provider_model_identity() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM model_route_pools p
        JOIN vendor_models m ON m.alias=NEW.model_alias
        JOIN vendors v ON v.id=m.vendor_id
        WHERE p.provider_managed
          AND p.candidates @> jsonb_build_array(jsonb_build_object('alias',m.alias))
          AND p.alias IS DISTINCT FROM niu_public_model_id(v.api_base,m.upstream_model)
    ) THEN RAISE EXCEPTION 'provider model identity changed' USING ERRCODE='P0024'; END IF;
    RETURN NEW;
END;
$$;
CREATE TRIGGER guard_provider_model_identity BEFORE UPDATE OF active ON provider_offers
    FOR EACH ROW WHEN (NEW.active) EXECUTE FUNCTION niu_guard_provider_model_identity();
