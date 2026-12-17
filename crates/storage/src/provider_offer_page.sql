, qualified_page AS MATERIALIZED (
    SELECT o.*, niu_offer_qualification_current(o.provider_id,o.id,o.current_revision) AS qualified
    FROM page o
)
SELECT ($2::text IS NULL OR EXISTS(SELECT 1 FROM anchor)),
    jsonb_build_object(
        'data',COALESCE((SELECT jsonb_agg(jsonb_build_object(
            'id',o.id,'model_alias',o.model_alias,'active',o.active,
            'public_model_id',CASE WHEN r.rate_kind='text'
                AND NOT EXISTS (SELECT 1 FROM personal_vendor_ownership WHERE vendor_id=v.id)
                AND NOT (m.capabilities ? 'video_schema') THEN COALESCE(
                    niu_public_model_id(v.api_base,m.upstream_model),
                    (SELECT p.alias
                     FROM model_route_pools p
                     WHERE p.organization_id IS NULL
                       AND p.provider_managed
                       AND p.enabled
                       AND p.candidates @> jsonb_build_array(jsonb_build_object('alias', m.alias, 'enabled', true))
                     ORDER BY p.alias ASC
                     LIMIT 1)
                ) END,
            'qualified',o.qualified,
            'revision',r.id,'rate_kind',r.rate_kind,'currency',r.currency,
            'prompt_rate',r.prompt_rate::text,'completion_rate',r.completion_rate::text,
            'purchase_request_fee_nanos',r.purchase_request_fee_nanos::text,'cached_prompt_rate',r.cached_prompt_rate::text,'reasoning_completion_rate',r.reasoning_completion_rate::text,'cache_write_prompt_rate',r.cache_write_prompt_rate::text,'context_tiers',r.context_tiers,
            'route_ready',m.enabled AND h.healthy AND m.vendor_id=o.vendor_id
                AND o.qualified,
            'route_configured_enabled',m.enabled AND h.has_key AND m.vendor_id=o.vendor_id
                AND o.qualified,
            'upstream_isolated',m.enabled AND h.has_key AND NOT h.healthy,
            'health_issue',CASE WHEN m.enabled AND h.has_key AND NOT h.healthy THEN h.isolation_reason END
        ) ORDER BY o.model_alias) FROM qualified_page o
        JOIN provider_offer_revisions r ON r.id=o.current_revision
        JOIN vendor_models m ON m.alias=o.model_alias
        JOIN vendors v ON v.id=m.vendor_id
        JOIN model_health h ON h.alias=m.alias),'[]'::jsonb),
        'next_after',CASE WHEN (SELECT count(*) FROM windowed)>$3
            THEN (SELECT model_alias FROM page ORDER BY model_alias DESC LIMIT 1) ELSE NULL END
    ) FROM supplier;
