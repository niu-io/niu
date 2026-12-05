-- Publish existing commercial retail-priced models to the public catalog so
-- `/catalog/v1/models` exposes configured commercial supply rather than empty
-- lists. Personal-scoped (`access_scope = 'personal'`) models remain private.
--
-- Follow the rolling-upgrade-safe publication protocol: never empty
-- `routing_registry_active`; instead serialize under the publication advisory
-- lock and atomically publish a new immutable generation when any active route
-- changes.

DO $$
DECLARE
    updated_model_aliases TEXT[];
    active_static_identity TEXT;
    active_compiled JSONB;
    active_offer_revisions JSONB;
    patched_compiled JSONB;
    model_alias TEXT;
    new_generation BIGINT;
BEGIN
    PERFORM pg_advisory_xact_lock(716554);
    PERFORM set_config('niu.registry_writer', 'v1', true);

    WITH updated_models AS (
        UPDATE vendor_models m
        SET public_catalog = TRUE
        WHERE NOT m.public_catalog
          AND m.enabled
          AND NOT EXISTS (
              SELECT 1 FROM personal_vendor_ownership o
              WHERE o.vendor_id = m.vendor_id AND o.access_scope = 'personal'
          )
          AND (
              EXISTS (
                  SELECT 1 FROM platform_retail_price_heads h
                  WHERE h.model_alias = m.alias
                    AND h.current_revision IS NOT NULL
              )
              OR EXISTS (
                  SELECT 1 FROM customer_unit_text_tariffs ut
                  WHERE ut.model_alias = m.alias
              )
              OR EXISTS (
                  SELECT 1 FROM customer_unit_media_tariffs um
                  WHERE um.model_alias = m.alias
              )
          )
        RETURNING m.alias
    )
    SELECT COALESCE(array_agg(DISTINCT alias), ARRAY[]::TEXT[])
    INTO updated_model_aliases
    FROM updated_models;

    SELECT g.static_identity, g.compiled, g.offer_revisions
    INTO active_static_identity, active_compiled, active_offer_revisions
    FROM routing_registry_active a
    JOIN routing_registry_generations g ON g.generation = a.generation;

    IF FOUND AND COALESCE(array_length(updated_model_aliases, 1), 0) > 0 THEN
        patched_compiled := active_compiled;

        FOREACH model_alias IN ARRAY updated_model_aliases LOOP
            IF patched_compiled->'routes' ? model_alias THEN
                patched_compiled := jsonb_set(
                    patched_compiled,
                    ARRAY['routes', model_alias, 'metadata', 'model', 'public_catalog'],
                    'true'::JSONB,
                    false
                );
                patched_compiled := jsonb_set(
                    patched_compiled,
                    ARRAY['routes', model_alias, 'model', 'public_catalog'],
                    'true'::JSONB,
                    false
                );
            END IF;
        END LOOP;

        INSERT INTO routing_registry_generations (static_identity, compiled, offer_revisions)
        VALUES (
            active_static_identity,
            patched_compiled,
            COALESCE(active_offer_revisions, patched_compiled->'offers', '{}'::JSONB)
        )
        RETURNING generation INTO new_generation;

        UPDATE routing_registry_active
        SET generation = new_generation
        WHERE singleton;
    END IF;

    PERFORM set_config('niu.registry_dirty', '0', true);
END;
$$;
