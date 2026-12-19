, route_counts AS (
    SELECT own.provider_id, count(*) AS models,
           count(*) FILTER (WHERE m.enabled AND h.has_key) AS enabled_model_routes,
           count(*) FILTER (WHERE po.vendor_id IS NOT NULL) AS internal_model_routes
    FROM vendor_models m
    JOIN model_health h ON h.alias=m.alias
    JOIN vendor_supplier_ownership own ON own.vendor_id=m.vendor_id
    LEFT JOIN personal_vendor_ownership po ON po.vendor_id=m.vendor_id
    GROUP BY own.provider_id
), qualified AS MATERIALIZED (
    SELECT o.provider_id,h.healthy,h.has_key
    FROM provider_offers o
    JOIN vendor_models m ON m.alias=o.model_alias AND m.vendor_id=o.vendor_id
    JOIN vendor_supplier_ownership own ON own.vendor_id=m.vendor_id AND own.provider_id=o.provider_id
    JOIN model_health h ON h.alias=m.alias
    WHERE o.active AND m.enabled AND niu_offer_qualification_current(o.provider_id,o.id,o.current_revision)
), offer_counts AS (
    SELECT provider_id,count(*) FILTER (WHERE healthy) AS ready,
           count(*) FILTER (WHERE has_key AND NOT healthy) AS isolated
    FROM qualified GROUP BY provider_id
)
SELECT jsonb_build_object(
    'id',p.id,'slug',p.slug,'name',p.name,'logo_url',p.logo_url,
    'model_access_mode',p.model_access_mode,'default_discount_bps',p.default_discount_bps,
    'api_keys',(SELECT count(*) FROM vendor_supplier_ownership o WHERE o.provider_id=p.id),
    'configured_api_keys',(SELECT count(*) FROM vendors v JOIN vendor_supplier_ownership o ON o.vendor_id=v.id
                           WHERE o.provider_id=p.id AND octet_length(v.credential_ciphertext)>0),
    'models',coalesce(r.models,0),
    'enabled_api_keys',(SELECT count(*) FROM vendors v JOIN vendor_supplier_ownership o ON o.vendor_id=v.id
                        WHERE o.provider_id=p.id AND v.enabled AND octet_length(v.credential_ciphertext)>0),
    'enabled_model_routes',coalesce(r.enabled_model_routes,0),
    'internal_api_keys',(SELECT count(*) FROM vendor_supplier_ownership o JOIN personal_vendor_ownership po
                         ON po.vendor_id=o.vendor_id WHERE o.provider_id=p.id),
    'internal_model_routes',coalesce(r.internal_model_routes,0),
    'offers',(SELECT count(*) FROM provider_offers f WHERE f.provider_id=p.id),
    'ready_offers',coalesce(f.ready,0),'isolated_offers',coalesce(f.isolated,0),
    'members',(SELECT count(*) FROM provider_memberships m JOIN admin_operators a ON a.id=m.operator_id
               WHERE m.provider_id=p.id AND m.active AND a.revoked_at IS NULL)
)
FROM provider_businesses p
LEFT JOIN route_counts r ON r.provider_id=p.id
LEFT JOIN offer_counts f ON f.provider_id=p.id
WHERE p.deleted_at IS NULL ORDER BY p.name,p.id
