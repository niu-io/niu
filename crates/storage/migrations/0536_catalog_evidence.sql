-- A mapping revision protects edits and pinned attempts. Only the display
-- fields below may change without disqualifying a serving route. Start from
-- the current revision on upgrade. Never infer continuity from old history.
ALTER TABLE vendor_models
    ADD COLUMN evidence_from_revision BIGINT,
    ADD COLUMN evidence_from_updated_at TIMESTAMPTZ;

CREATE FUNCTION niu_preserve_catalog_evidence() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    display_fields CONSTANT text[] := ARRAY[
        'name', 'name_pinned', 'description', 'created', 'input_price', 'output_price'
    ];
    edit_fields CONSTANT text[] := ARRAY[
        'revision', 'updated_at', 'capabilities', 'evidence_from_revision', 'evidence_from_updated_at'
    ];
BEGIN
    NEW.evidence_from_revision := NULL;
    NEW.evidence_from_updated_at := NULL;
    IF TG_OP = 'UPDATE'
       AND current_setting('niu.capability_backfill', true) = 'catalog_refresh'
       AND NEW.revision = OLD.revision + 1
       AND (to_jsonb(NEW) - edit_fields) = (to_jsonb(OLD) - edit_fields)
       AND (NEW.capabilities - 'catalog') = (OLD.capabilities - 'catalog')
       AND jsonb_typeof(COALESCE(NEW.capabilities->'catalog', '{}'::jsonb)) = 'object'
       AND jsonb_typeof(COALESCE(OLD.capabilities->'catalog', '{}'::jsonb)) = 'object'
    THEN
        IF (COALESCE(NEW.capabilities->'catalog', '{}'::jsonb) - display_fields)
           = (COALESCE(OLD.capabilities->'catalog', '{}'::jsonb) - display_fields)
        THEN
            NEW.evidence_from_revision := COALESCE(OLD.evidence_from_revision, OLD.revision);
            NEW.evidence_from_updated_at := COALESCE(OLD.evidence_from_updated_at, OLD.updated_at);
        END IF;
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER preserve_catalog_evidence
BEFORE INSERT OR UPDATE ON vendor_models
FOR EACH ROW EXECUTE FUNCTION niu_preserve_catalog_evidence();
