-- Preserve an existing text verification when a descriptive refresh first
-- declares exactly the text transport already in use. Store both lists so
-- the explicit input restriction takes effect. Never backfill lost evidence.
CREATE OR REPLACE FUNCTION niu_preserve_catalog_evidence() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    display_fields CONSTANT text[] := ARRAY[
        'name', 'name_pinned', 'description', 'created', 'input_price', 'output_price'
    ];
    edit_fields CONSTANT text[] := ARRAY[
        'revision', 'updated_at', 'capabilities', 'evidence_from_revision', 'evidence_from_updated_at'
    ];
    text_fields CONSTANT text[] := ARRAY['input_modalities', 'output_modalities'];
    old_catalog JSONB;
    new_catalog JSONB;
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
        old_catalog := COALESCE(OLD.capabilities->'catalog', '{}'::jsonb) - display_fields;
        new_catalog := COALESCE(NEW.capabilities->'catalog', '{}'::jsonb) - display_fields;
        IF old_catalog = new_catalog OR (
            (old_catalog - text_fields) = (new_catalog - text_fields)
            AND new_catalog->'input_modalities' = '["text"]'::jsonb
            AND new_catalog->'output_modalities' = '["text"]'::jsonb
            AND COALESCE(old_catalog->'input_modalities', '[]'::jsonb) IN ('[]'::jsonb, '["text"]'::jsonb)
            AND COALESCE(old_catalog->'output_modalities', '[]'::jsonb) IN ('[]'::jsonb, '["text"]'::jsonb)
            AND COALESCE(OLD.capabilities->>'supports_embeddings','false') = 'false'
            AND OLD.capabilities->>'video_schema' IS NULL
            AND NULLIF(current_setting('niu.text_catalog_aliases', true), '')::jsonb ? OLD.alias
        )
        THEN
            NEW.evidence_from_revision := COALESCE(OLD.evidence_from_revision, OLD.revision);
            NEW.evidence_from_updated_at := COALESCE(OLD.evidence_from_updated_at, OLD.updated_at);
        END IF;
    END IF;
    RETURN NEW;
END;
$$;
