-- Forward migration:
-- 1. Restores all existing `niu_invalidate_supplier_model_qualification` guard
--    exceptions (`v2`, `catalog_refresh`, `openrouter_multi_protocol_v3`) alongside
--    `niu.protocol_qualification = 'v1'`, without modifying migration 0489's
--    checksum and without resurrecting historically deactivated offers.
-- 2. Allows `vendor_model_protocols_qualified` in `vendor_audit_events`.
-- 3. Allows `protocol_qualification` in `vendor_onboarding_jobs` so live native
--    protocol probes share the exact same idempotency, budget-cap, and
--    `platform_probe_expenses` ledger as onboarding probes.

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
    IF current_setting('niu.capability_backfill', true) = 'catalog_refresh'
       AND OLD.vendor_id IS NOT DISTINCT FROM NEW.vendor_id
       AND OLD.upstream_model IS NOT DISTINCT FROM NEW.upstream_model
       AND (OLD.capabilities - 'catalog') IS NOT DISTINCT FROM (NEW.capabilities - 'catalog')
    THEN
        RETURN NEW;
    END IF;
    IF current_setting('niu.capability_backfill', true) = 'openrouter_multi_protocol_v3'
       AND OLD.vendor_id IS NOT DISTINCT FROM NEW.vendor_id
       AND OLD.upstream_model IS NOT DISTINCT FROM NEW.upstream_model
       AND (
           OLD.capabilities
           - 'supports_tool_calls'
           - 'supports_streaming_tool_calls'
           - 'supports_structured_output'
           - 'supports_responses'
           - 'supports_messages'
           - 'supports_messages_streaming'
           - 'supports_messages_tools'
           - 'supports_messages_streaming_tools'
       ) IS NOT DISTINCT FROM (
           NEW.capabilities
           - 'supports_tool_calls'
           - 'supports_streaming_tool_calls'
           - 'supports_structured_output'
           - 'supports_responses'
           - 'supports_messages'
           - 'supports_messages_streaming'
           - 'supports_messages_tools'
           - 'supports_messages_streaming_tools'
       )
    THEN
        RETURN NEW;
    END IF;
    IF current_setting('niu.protocol_qualification', true) = 'v1'
       AND OLD.vendor_id IS NOT DISTINCT FROM NEW.vendor_id
       AND OLD.upstream_model IS NOT DISTINCT FROM NEW.upstream_model
       AND (
           OLD.capabilities
               - 'supports_responses'
               - 'supports_messages'
               - 'supports_messages_streaming'
               - 'supports_messages_tools'
               - 'supports_messages_streaming_tools'
       ) IS NOT DISTINCT FROM (
           NEW.capabilities
               - 'supports_responses'
               - 'supports_messages'
               - 'supports_messages_streaming'
               - 'supports_messages_tools'
               - 'supports_messages_streaming_tools'
       )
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

ALTER TABLE vendor_audit_events DROP CONSTRAINT IF EXISTS vendor_audit_events_action_check;
ALTER TABLE vendor_audit_events ADD CONSTRAINT vendor_audit_events_action_check
    CHECK (action = ANY (ARRAY[
        'vendor_created', 'vendor_updated', 'vendor_seeded', 'vendor_retired',
        'vendor_paused', 'vendor_resumed', 'vendor_rotated',
        'vendor_model_created', 'vendor_model_updated', 'vendor_model_seeded',
        'vendor_model_protocols_qualified',
        'supplier_associated', 'personal_owner_assigned'
    ]));

DO $$
DECLARE
    rec RECORD;
BEGIN
    FOR rec IN
        SELECT conname
        FROM pg_constraint
        WHERE conrelid = 'vendor_onboarding_jobs'::regclass
          AND contype = 'c'
          AND pg_get_constraintdef(oid) LIKE '%job_kind%'
          AND pg_get_constraintdef(oid) LIKE '%refresh_pricing%'
    LOOP
        EXECUTE format('ALTER TABLE vendor_onboarding_jobs DROP CONSTRAINT %I', rec.conname);
    END LOOP;
END $$;

ALTER TABLE vendor_onboarding_jobs ADD CONSTRAINT vendor_onboarding_jobs_job_kind_check
    CHECK (job_kind IN ('connect', 'rotate_candidate', 'reverify', 'refresh_pricing', 'protocol_qualification'));
