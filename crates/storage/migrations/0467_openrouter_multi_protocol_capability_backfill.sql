-- Preserve commercial supplier offer authorizations and qualification reviews
-- when one-time startup capability backfills enable standard OpenRouter
-- multi-protocol flags (`supports_responses`, `supports_messages`,
-- `supports_messages_streaming`, `supports_messages_tools`,
-- `supports_messages_streaming_tools`) in addition to standard Chat flags
-- without changing `vendor_id`, `upstream_model`, or any other capability
-- field (such as `video_schema` or `provider_assets`).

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
