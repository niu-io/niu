-- Allow provider-managed multi-source pools on custom/local endpoints where
-- `niu_public_model_id` is NULL to pass `guard_provider_model_identity` on
-- subsequent pause/resume re-activations, while still blocking any silent
-- change to a route's upstream model identity.
CREATE OR REPLACE FUNCTION niu_guard_provider_model_identity() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF EXISTS (
        SELECT 1 FROM model_route_pools p
        JOIN vendor_models m ON m.alias = NEW.model_alias
        JOIN vendors v ON v.id = m.vendor_id
        WHERE p.provider_managed
          AND p.candidates @> jsonb_build_array(jsonb_build_object('alias', m.alias))
          AND p.alias IS DISTINCT FROM COALESCE(
              niu_public_model_id(v.api_base, m.upstream_model),
              CASE
                  WHEN position('/' IN m.upstream_model) > 0 THEN m.upstream_model
                  ELSE (CASE lower(v.adapter) WHEN 'gemini' THEN 'google' ELSE lower(v.adapter) END)
                       || '/' || regexp_replace(m.upstream_model, '^models/', '')
              END
          )
    ) THEN
        RAISE EXCEPTION 'provider model identity changed' USING ERRCODE = 'P0024';
    END IF;
    RETURN NEW;
END;
$$;
