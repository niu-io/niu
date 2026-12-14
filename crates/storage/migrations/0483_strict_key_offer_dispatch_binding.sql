-- P0 .86 (Z1 233–234 / S1 / R1): Enforce strict 1-to-1 binding between physical dispatch,
-- commercial route ownership, and active authorized provider procurement offers.
--
-- A sibling API key on the same Provider and api_base without its own verified procurement
-- terms, active authorized provider_offers row, and current-revision readiness verification
-- MUST NEVER borrow another key's commercial route or provider_offers row during dispatch or
-- accounting. Each independently authorized commercial key materializes its own vendor_models
-- route + provider_offers row and joins the canonical model_route_pools only after its own
-- readiness verification succeeds.
--
-- Personal / internal own-API-key routes (personal_vendor_ownership IS NOT NULL, zero commercial
-- provider_offers) preserve same-scope multi-key credential pooling.

CREATE OR REPLACE FUNCTION niu_vendor_serves_model(p_vendor_id UUID, p_model_alias TEXT)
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
                  po_primary.organization_id IS NOT NULL
                  AND v.adapter = primary_v.adapter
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

CREATE OR REPLACE FUNCTION niu_model_has_enabled_vendor(p_model_alias TEXT)
RETURNS BOOLEAN LANGUAGE SQL STABLE AS $$
    SELECT EXISTS (
        SELECT 1
        FROM vendor_models m
        JOIN vendors primary_v ON primary_v.id = m.vendor_id
        LEFT JOIN personal_vendor_ownership po_primary ON po_primary.vendor_id = primary_v.id
        WHERE m.alias = p_model_alias
          AND (
              (primary_v.enabled AND octet_length(primary_v.credential_ciphertext) > 0)
              OR (
                  po_primary.organization_id IS NOT NULL
                  AND EXISTS (
                      SELECT 1
                      FROM vendor_supplier_ownership own_primary
                      JOIN vendor_supplier_ownership own_v
                        ON own_v.provider_id = own_primary.provider_id
                      JOIN vendors v ON v.id = own_v.vendor_id
                      LEFT JOIN personal_vendor_ownership po_v ON po_v.vendor_id = v.id
                      WHERE own_primary.vendor_id = primary_v.id
                        AND v.enabled
                        AND octet_length(v.credential_ciphertext) > 0
                        AND v.adapter = primary_v.adapter
                        AND rtrim(v.api_base, '/') = rtrim(primary_v.api_base, '/')
                        AND po_primary.organization_id IS NOT DISTINCT FROM po_v.organization_id
                        AND po_primary.access_scope IS NOT DISTINCT FROM po_v.access_scope
                  )
              )
          )
    )
$$;

CREATE OR REPLACE FUNCTION niu_guard_qualified_supplier_dispatch() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF OLD.execution='not_sent' AND NEW.execution='may_have_executed'
       AND EXISTS (
           SELECT 1 FROM provider_attempt_offers b
           LEFT JOIN provider_offers o ON o.provider_id=b.provider_id AND o.id=b.offer_id
           LEFT JOIN vendor_models m ON m.alias=o.model_alias
           LEFT JOIN vendors v ON v.id=m.vendor_id
           LEFT JOIN managed_attempt_routes mar ON mar.attempt_id=NEW.id
           WHERE b.attempt_id=NEW.id AND (
               o.id IS NULL OR NOT o.active OR m.alias IS NULL OR v.id IS NULL
               OR NOT m.enabled OR NOT niu_model_has_enabled_vendor(m.alias)
               OR m.vendor_id IS DISTINCT FROM o.vendor_id
               OR (mar.attempt_id IS NOT NULL AND mar.vendor_id IS DISTINCT FROM o.vendor_id)
               OR (mar.attempt_id IS NOT NULL AND mar.model_alias IS DISTINCT FROM o.model_alias)
               OR o.current_revision IS DISTINCT FROM b.revision_id
               OR (b.qualification_review_id IS NULL AND b.authorization_id IS NULL)
               OR o.current_qualification_review IS DISTINCT FROM b.qualification_review_id
               OR o.current_authorization IS DISTINCT FROM b.authorization_id
               OR NOT niu_offer_qualification_current(b.provider_id,b.offer_id,b.revision_id)
           )
       ) THEN
        RAISE EXCEPTION 'supplier offer authorization changed before dispatch' USING ERRCODE='P0007';
    END IF;
    RETURN NEW;
END;
$$;
