-- Read-only counterpart of niu_offer_qualification_current for the scoped
-- inventory. A direct text authorization needs a current, eligible credential,
-- even when every eligible credential is temporarily isolated. The actual
-- dispatch gate still checks the live database at send time.
, offer_state AS MATERIALIZED (
    SELECT o.id, o.model_alias, o.vendor_id, o.active,
           CASE WHEN r.rate_kind = 'text' AND o.current_qualification_review IS NULL
                THEN h.has_eligible_key AND m.enabled
                     AND m.vendor_id = o.vendor_id
                     AND own.provider_id IS NOT NULL AND personal.vendor_id IS NULL
                     AND a.id IS NOT NULL AND revoked.authorization_id IS NULL
                ELSE niu_offer_qualification_current(o.provider_id, o.id, o.current_revision)
           END AS qualified
    FROM model_health h
    JOIN provider_offers o ON o.model_alias = h.alias
    JOIN vendor_models m ON m.alias = h.alias
    LEFT JOIN provider_offer_revisions r ON r.id = o.current_revision AND r.offer_id = o.id
    LEFT JOIN vendor_supplier_ownership own ON own.vendor_id = o.vendor_id AND own.provider_id = o.provider_id
    LEFT JOIN personal_vendor_ownership personal ON personal.vendor_id = o.vendor_id
    LEFT JOIN provider_offer_authorizations a ON a.id = o.current_authorization
        AND a.offer_id = o.id AND a.provider_id = o.provider_id AND a.rate_revision = o.current_revision
    LEFT JOIN provider_offer_authorization_revocations revoked ON revoked.authorization_id = a.id
)
