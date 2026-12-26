-- Limit each lookup to peers of the model owner before comparing endpoints.
-- OFFSET 0 keeps PostgreSQL from flattening the lateral lookup into an
-- endpoint join across unrelated providers sharing the same public API.
CREATE OR REPLACE VIEW niu_model_serving_keys AS
    SELECT alias, vendor_id, enabled FROM vendor_models
    UNION ALL
    SELECT m.alias, peer.id, m.enabled
    FROM vendor_models m
    JOIN vendors original ON original.id=m.vendor_id
    JOIN vendor_supplier_ownership owner_key ON owner_key.vendor_id=original.id
    LEFT JOIN personal_vendor_ownership a ON a.vendor_id=original.id
    JOIN LATERAL (
        SELECT sibling.id
        FROM vendor_supplier_ownership pool
        JOIN vendors sibling ON sibling.id=pool.vendor_id
        LEFT JOIN personal_vendor_ownership b ON b.vendor_id=sibling.id
        WHERE pool.provider_id=owner_key.provider_id
          AND pool.vendor_id<>original.id
          AND sibling.adapter=original.adapter
          AND rtrim(sibling.api_base,'/')=rtrim(original.api_base,'/')
          AND a.organization_id IS NOT DISTINCT FROM b.organization_id
          AND a.access_scope IS NOT DISTINCT FROM b.access_scope
        OFFSET 0
    ) peer ON TRUE;
