-- Preserve commercial supplier offer authorizations and qualification reviews
-- when one-time startup Chat capability backfills enable standard
-- OpenAI-compatible flags (`supports_tool_calls`,
-- `supports_streaming_tool_calls`, `supports_structured_output`) without
-- changing `vendor_id`, `upstream_model`, or any other capability field (such
-- as `video_schema` or `provider_assets`).
--
-- Also recover any commercial offers erroneously deactivated inside an earlier
-- `openai_chat_default_capabilities_v1` / `v2` startup transaction on
-- pre-release deployments, strictly verifying transaction-timestamp provenance
-- and current un-revoked authorization or qualification evidence.

CREATE OR REPLACE FUNCTION niu_invalidate_supplier_model_qualification() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE affected RECORD;
BEGIN
    IF current_setting('niu.capability_backfill', true) = 'v2'
       AND OLD.vendor_id IS NOT DISTINCT FROM NEW.vendor_id
       AND OLD.upstream_model IS NOT DISTINCT FROM NEW.upstream_model
       AND (OLD.capabilities - 'supports_tool_calls' - 'supports_streaming_tool_calls' - 'supports_structured_output')
           IS NOT DISTINCT FROM
           (NEW.capabilities - 'supports_tool_calls' - 'supports_streaming_tool_calls' - 'supports_structured_output')
    THEN
        RETURN NEW;
    END IF;
    FOR affected IN
        UPDATE provider_offers
           SET active = FALSE, current_qualification_review = NULL, current_authorization = NULL
         WHERE model_alias = OLD.alias
           AND (current_qualification_review IS NOT NULL OR current_authorization IS NOT NULL)
        RETURNING provider_id, id
    LOOP
        INSERT INTO provider_audit_events(provider_id, action, resource_id)
        VALUES (affected.provider_id, 'model_qualification_invalidated', affected.id);
    END LOOP;
    RETURN NEW;
END;
$$;

DO $$
DECLARE
    active_static_identity TEXT;
    active_compiled JSONB;
    active_offer_revisions JSONB;
    has_active_registry BOOLEAN := FALSE;
    patched_compiled JSONB;
    offer_row RECORD;
    restored_auth UUID;
    restored_review UUID;
    touched_offers BOOLEAN := FALSE;
    new_generation BIGINT;
BEGIN
    PERFORM pg_advisory_xact_lock(716554);
    PERFORM set_config('niu.registry_writer', 'v1', true);

    SELECT g.static_identity, g.compiled, g.offer_revisions
    INTO active_static_identity, active_compiled, active_offer_revisions
    FROM routing_registry_active a
    JOIN routing_registry_generations g ON g.generation = a.generation;

    IF FOUND THEN
        has_active_registry := TRUE;
        patched_compiled := active_compiled;
    END IF;

    FOR offer_row IN
        SELECT DISTINCT ON (o.id)
               o.id,
               o.provider_id,
               o.model_alias,
               o.current_revision
        FROM provider_offers o
        JOIN vendor_models m
          ON m.alias = o.model_alias
         AND m.vendor_id = o.vendor_id
        JOIN registry_capability_backfills b
          ON b.name IN (
              'openai_chat_default_capabilities_v1',
              'openai_chat_default_capabilities_v2'
          )
         AND m.updated_at = b.applied_at
        WHERE NOT o.active
          AND o.current_authorization IS NULL
          AND o.current_qualification_review IS NULL
          AND o.current_revision IS NOT NULL
          AND m.enabled
          AND niu_model_has_enabled_vendor(m.alias)
          AND EXISTS (
              SELECT 1
              FROM provider_audit_events e
              WHERE e.provider_id = o.provider_id
                AND e.resource_id = o.id
                AND e.action = 'model_qualification_invalidated'
                AND e.created_at = b.applied_at
          )
        ORDER BY o.id, b.applied_at DESC
    LOOP
        restored_auth := NULL;
        restored_review := NULL;

        SELECT a.id
        INTO restored_auth
        FROM provider_offer_authorizations a
        WHERE a.provider_id = offer_row.provider_id
          AND a.offer_id = offer_row.id
          AND a.rate_revision = offer_row.current_revision
          AND NOT EXISTS (
              SELECT 1
              FROM provider_offer_authorization_revocations r
              WHERE r.authorization_id = a.id
          )
        ORDER BY a.created_at DESC, a.id DESC
        LIMIT 1;

        IF restored_auth IS NOT NULL THEN
            UPDATE provider_offers
            SET current_authorization = restored_auth
            WHERE id = offer_row.id;
            touched_offers := TRUE;

            IF niu_offer_qualification_current(
                offer_row.provider_id,
                offer_row.id,
                offer_row.current_revision
            ) THEN
                UPDATE provider_offers
                SET active = TRUE
                WHERE id = offer_row.id;

                IF has_active_registry AND patched_compiled->'offers' ? offer_row.model_alias THEN
                    patched_compiled := jsonb_set(
                        patched_compiled,
                        ARRAY['offers', offer_row.model_alias],
                        (patched_compiled->'offers'->offer_row.model_alias)
                            || jsonb_build_object(
                                'active', TRUE,
                                'offer_authorization', restored_auth::text,
                                'offer_review', NULL
                            ),
                        false
                    );
                END IF;
            ELSE
                UPDATE provider_offers
                SET current_authorization = NULL
                WHERE id = offer_row.id;
            END IF;
        ELSE
            SELECT q.id
            INTO restored_review
            FROM provider_offer_qualification_reviews q
            WHERE q.provider_id = offer_row.provider_id
              AND q.offer_id = offer_row.id
              AND q.rate_revision = offer_row.current_revision
              AND q.revoked_at IS NULL
              AND q.valid_until > clock_timestamp()
              AND niu_supplier_qualification_current(offer_row.provider_id)
              AND NOT EXISTS (
                  SELECT 1
                  FROM provider_qualification_revocations r
                  WHERE r.offer_review_id = q.id
              )
            ORDER BY q.reviewed_at DESC, q.id DESC
            LIMIT 1;

            IF restored_review IS NOT NULL THEN
                UPDATE provider_offers
                SET current_qualification_review = restored_review
                WHERE id = offer_row.id;
                touched_offers := TRUE;

                IF niu_offer_qualification_current(
                    offer_row.provider_id,
                    offer_row.id,
                    offer_row.current_revision
                ) THEN
                    UPDATE provider_offers
                    SET active = TRUE
                    WHERE id = offer_row.id;

                    IF has_active_registry AND patched_compiled->'offers' ? offer_row.model_alias THEN
                        patched_compiled := jsonb_set(
                            patched_compiled,
                            ARRAY['offers', offer_row.model_alias],
                            ((patched_compiled->'offers'->offer_row.model_alias) - 'offer_authorization')
                                || jsonb_build_object(
                                    'active', TRUE,
                                    'offer_review', restored_review::text
                                ),
                            false
                        );
                    END IF;
                ELSE
                    UPDATE provider_offers
                    SET current_qualification_review = NULL
                    WHERE id = offer_row.id;
                END IF;
            END IF;
        END IF;
    END LOOP;

    IF has_active_registry AND touched_offers THEN
        INSERT INTO routing_registry_generations (static_identity, compiled, offer_revisions)
        VALUES (
            active_static_identity,
            patched_compiled,
            COALESCE(patched_compiled->'offers', active_offer_revisions, '{}'::JSONB)
        )
        RETURNING generation INTO new_generation;

        UPDATE routing_registry_active
        SET generation = new_generation
        WHERE singleton;

        PERFORM set_config('niu.registry_dirty', '0', true);
    END IF;
END;
$$;
