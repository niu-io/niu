-- Per-model upstream health tracking and descriptive catalog-refresh protection.
--
-- 1. `vendor_model_health` tracks model-scoped upstream refusals (HTTP 403 /
--    regional blocks / HTTP 404 model_not_found) keyed by `(vendor_id, model_alias)`
--    with a bounded backoff (`unhealthy_until`) so broken/blocked models stop
--    advertising `callable: true` and are skipped by routing pools without ever
--    cooling down healthy sibling models on the same API key.
-- 2. Extend `niu_invalidate_supplier_model_qualification()` so descriptive-only
--    `refresh_vendor_catalog` updates (`capabilities->'catalog'` only, under
--    transaction-local `niu.capability_backfill = 'catalog_refresh'`) preserve
--    active commercial supplier offers without requiring re-qualification.

CREATE TABLE vendor_model_health (
    vendor_id UUID NOT NULL REFERENCES vendors(id) ON DELETE CASCADE,
    model_alias TEXT NOT NULL CHECK (char_length(model_alias) BETWEEN 1 AND 200),
    status TEXT NOT NULL CHECK (status IN ('healthy', 'refused', 'not_found', 'region_unavailable')),
    http_status INT CHECK (http_status IS NULL OR http_status BETWEEN 100 AND 599),
    consecutive_failures INT NOT NULL DEFAULT 0 CHECK (consecutive_failures >= 0),
    last_checked_at TIMESTAMPTZ NOT NULL DEFAULT clock_timestamp(),
    unhealthy_until TIMESTAMPTZ,
    PRIMARY KEY (vendor_id, model_alias)
);

CREATE INDEX vendor_model_health_active_unhealthy_idx
    ON vendor_model_health (model_alias, unhealthy_until)
    WHERE unhealthy_until IS NOT NULL;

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
