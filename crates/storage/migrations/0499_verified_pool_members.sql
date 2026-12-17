-- Matching endpoints describe candidates for discovery. Only a verified
-- sibling can receive customer traffic or be counted as a failover source.
-- The owner still uses the existing route and offer qualification gates.
CREATE OR REPLACE FUNCTION niu_vendor_matches_model_pool(p_vendor_id UUID, p_model_alias TEXT)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1
        FROM vendor_models m
        JOIN vendors primary_v ON primary_v.id = m.vendor_id
        JOIN vendors v ON v.id = p_vendor_id
        LEFT JOIN personal_vendor_ownership po_primary ON po_primary.vendor_id = primary_v.id
        LEFT JOIN personal_vendor_ownership po_v ON po_v.vendor_id = v.id
        WHERE m.alias = p_model_alias
          AND (
              v.id = primary_v.id
              OR (
                  v.adapter = primary_v.adapter
                  AND rtrim(v.api_base, '/') = rtrim(primary_v.api_base, '/')
                  AND EXISTS (
                      SELECT 1
                      FROM vendor_supplier_ownership own_primary
                      JOIN vendor_supplier_ownership own_v
                        ON own_v.provider_id = own_primary.provider_id
                      WHERE own_primary.vendor_id = primary_v.id
                        AND own_v.vendor_id = v.id
                  )
                  AND po_primary.organization_id IS NOT DISTINCT FROM po_v.organization_id
                  AND po_primary.access_scope IS NOT DISTINCT FROM po_v.access_scope
              )
          )
    )
$$;

CREATE OR REPLACE VIEW niu_model_serving_keys AS
    SELECT alias, vendor_id, enabled FROM vendor_models
    UNION ALL
    SELECT m.alias, peer.id, m.enabled
    FROM vendor_models m
    JOIN vendors original ON original.id=m.vendor_id
    JOIN vendor_supplier_ownership owner_key ON owner_key.vendor_id=original.id
    LEFT JOIN personal_vendor_ownership a ON a.vendor_id=original.id
    JOIN LATERAL (
        SELECT sibling.id, sibling.revision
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
    ) peer ON TRUE
    JOIN vendor_model_readiness r ON r.vendor_id=peer.id AND r.vendor_revision=peer.revision
       AND r.model_alias=m.alias AND r.upstream_model=m.upstream_model
       AND r.probe_status='verified'
       AND r.pricing_status IN ('verified_official','verified_contract','verified_free');

CREATE OR REPLACE FUNCTION niu_vendor_serves_model(p_vendor_id UUID, p_model_alias TEXT)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM niu_model_serving_keys
        WHERE alias=p_model_alias AND vendor_id=p_vendor_id
    )
$$;

CREATE OR REPLACE FUNCTION niu_model_has_enabled_vendor(p_model_alias TEXT)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1 FROM niu_model_serving_keys k
        JOIN vendors v ON v.id=k.vendor_id
        LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id=v.id
        WHERE k.alias=p_model_alias AND v.enabled AND octet_length(v.credential_ciphertext)>0
          AND meta.paused_at IS NULL AND meta.retired_at IS NULL
    )
$$;
