-- All policy mutations, including deletion and cascades, invalidate replicas.
CREATE TABLE filter_runtime_revision (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    revision bigint NOT NULL DEFAULT 1
);
INSERT INTO filter_runtime_revision DEFAULT VALUES;
CREATE FUNCTION niu_advance_filter_revision() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE filter_runtime_revision SET revision = revision + 1 WHERE singleton;
    RETURN NULL;
END;
$$;
CREATE TRIGGER invalidate_filter_snapshot AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE
    ON platform_basic_guardrail_mode FOR EACH STATEMENT EXECUTE FUNCTION niu_advance_filter_revision();
CREATE TRIGGER invalidate_filter_snapshot AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE
    ON workspace_basic_guardrail_modes FOR EACH STATEMENT EXECUTE FUNCTION niu_advance_filter_revision();
CREATE TRIGGER invalidate_filter_snapshot AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE
    ON external_filters FOR EACH STATEMENT EXECUTE FUNCTION niu_advance_filter_revision();
CREATE TRIGGER invalidate_filter_snapshot AFTER INSERT OR UPDATE OR DELETE OR TRUNCATE
    ON workspace_external_filter_bindings FOR EACH STATEMENT EXECUTE FUNCTION niu_advance_filter_revision();
