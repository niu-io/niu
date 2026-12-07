-- Project only audited operation metadata. Never select configuration payloads,
-- credentials, purchase prices, or customer request content.
-- Bound each indexed source before the final merge; sixteen bounded pages are sorted.
WITH search_filter AS (
 SELECT lower($6::text) AS needle, $7::text[] AS labels
), events AS (
 (SELECT * FROM (
 SELECT 'procurement_configuration'::text AS source, e.id::text AS event_id,
   'configuration'::text AS category, e.action, e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator'
        WHEN e.actor_kind='operator' THEN COALESCE(a.name,'Unknown actor') ELSE 'Unknown actor' END AS actor_label,
   e.target_label, NULL::bigint AS revision, NULL::text AS before_role, NULL::text AS after_role, e.created_at
 FROM procurement_configuration_events e LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)
 UNION ALL
 (SELECT * FROM (
 SELECT 'operator'::text AS source, e.id::text AS event_id,
   CASE WHEN e.action LIKE 'session_%' OR e.action LIKE 'password_%' THEN 'authentication' ELSE 'access' END AS category,
   e.action, e.actor_kind, COALESCE(a.name, CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE 'Unknown actor' END) AS actor_label,
   t.name AS target_label, NULL::bigint AS revision, e.before_role, e.after_role, e.created_at
 FROM operator_audit_events e
 LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 JOIN admin_operators t ON t.id=e.target_operator_id
 WHERE ($1::text IS NULL
   OR ($1='authentication' AND (e.action LIKE 'session_%' OR e.action LIKE 'password_%'))
   OR ($1='access' AND NOT (e.action LIKE 'session_%' OR e.action LIKE 'password_%')))
 AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)
 UNION ALL
 (SELECT * FROM (
 SELECT 'vendor', e.id::text, 'configuration', e.action, e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator (recorded)' ELSE 'Unknown actor' END,
   concat_ws(' / ', COALESCE(e.vendor_name,
       CASE WHEN v.updated_at <= e.created_at THEN v.name END, e.vendor_id::text), e.model_alias),
   e.revision, NULL::text, NULL::text, e.created_at FROM vendor_audit_events e JOIN vendors v ON v.id=e.vendor_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)
 UNION ALL
 (SELECT * FROM (
 SELECT 'supplier', e.id::text, 'supplier', e.action,
   CASE WHEN e.actor_kind='installation' THEN 'installation' WHEN e.actor_operator_id IS NOT NULL THEN 'operator' ELSE 'unknown' END,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE COALESCE(a.name,'Unknown actor') END,
   COALESCE(e.provider_label,p.name) || CASE WHEN e.affected_member_label IS NOT NULL THEN ' / ' || e.affected_member_label ELSE '' END,
   NULL::bigint, e.before_role, e.after_role, e.created_at
 FROM provider_audit_events e JOIN provider_businesses p ON p.id=e.provider_id
 LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='supplier') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)
 UNION ALL
 (SELECT * FROM (
 SELECT 'branding', e.revision::text, 'configuration', 'branding_updated',
   CASE WHEN e.actor_kind='installation' THEN 'installation' WHEN e.actor_operator_id IS NOT NULL THEN 'operator' ELSE 'unknown' END,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE COALESCE(a.name,'Unknown actor') END,
   'Platform branding', e.revision, NULL::text, NULL::text, e.created_at
 FROM branding_configuration_events e LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)
 UNION ALL
 (SELECT * FROM (
 SELECT 'payment_gateway', e.id::text, 'configuration', 'payment_gateway_updated',
   CASE WHEN e.actor_operator_id IS NULL THEN 'unknown' ELSE 'operator' END,
   COALESCE(a.name,'Unknown actor'), 'Payment gateway / ' || e.gateway, e.revision, NULL::text, NULL::text, e.created_at
 FROM payment_gateway_configuration_events e LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)
 UNION ALL
 (SELECT * FROM (
 SELECT 'platform_access', e.id::text, 'access',
   CASE
     WHEN e.granted AND e.role_level='root_admin' THEN 'root_admin_granted'
     WHEN NOT e.granted AND e.role_level='root_admin' THEN 'root_admin_revoked'
     WHEN e.granted THEN 'platform_access_granted'
     ELSE 'platform_access_revoked'
   END,
   e.actor_kind,
   CASE
     WHEN e.actor_kind='installation' THEN 'Installation administrator'
     WHEN e.actor_kind='root_admin' THEN COALESCE(actor.name,'Root administrator')
     ELSE 'Database administrator'
   END,
   a.name, NULL::bigint, NULL::text, e.role_level, e.created_at
 FROM platform_admin_events e
 JOIN admin_operators a ON a.id=e.operator_id
 LEFT JOIN admin_operators actor ON actor.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='access') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)
 UNION ALL
 (SELECT * FROM (
 SELECT 'retail_price', e.id::text, 'configuration', e.action, e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE COALESCE(a.name,'Unknown actor') END,
   h.model_alias || ' / ' || h.currency
     || CASE WHEN h.rate_kind='media' THEN ' / ' || (h.dimensions->>'channel') || ' / ' || (h.dimensions->>'resolution')
        || CASE WHEN (h.dimensions->>'reference_video')::boolean THEN ' / With reference video' ELSE ' / Without reference video' END || ' / ' || h.meter ELSE ' / Text' END
     || CASE WHEN e.action='standard_published' THEN '' WHEN promotion.customer_organization_id IS NULL THEN ' / Global promotion'
        ELSE ' / Customer promotion / ' || COALESCE(customer.name,'Unknown customer') END,
   e.version, NULL::text, NULL::text, e.created_at
 FROM platform_retail_price_changes e JOIN platform_retail_price_heads h ON h.id=e.head_id
 LEFT JOIN platform_retail_promotion_retirements retirement ON retirement.id=e.id
 LEFT JOIN platform_retail_promotions promotion ON promotion.id=COALESCE(retirement.promotion_id,e.id)
 LEFT JOIN organizations customer ON customer.id=promotion.customer_organization_id
 LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)

 UNION ALL
 (SELECT * FROM (
 SELECT 'retail_text_enrollment', e.id::text, 'configuration', 'text_retail_enrollment_updated', e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE COALESCE(a.name,'Unknown actor') END,
   o.name || ' / ' || p.name || ' / ' || (e.intent->>'model_alias'), e.version, NULL::text, NULL::text, e.created_at
 FROM retail_text_enrollment_changes e JOIN organizations o ON o.id=e.organization_id JOIN projects p ON p.id=e.project_id AND p.organization_id=e.organization_id LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)

 UNION ALL
 (SELECT * FROM (
 SELECT 'retail_media_enrollment', e.id::text, 'configuration', 'media_retail_enrollment_updated', e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE COALESCE(a.name,'Unknown actor') END,
   o.name || ' / ' || p.name || ' / ' || (e.intent->'dimensions'->>'model') || ' / ' || (e.intent->'dimensions'->>'resolution') || ' / ' || (e.intent->'dimensions'->>'channel') || CASE WHEN (e.intent->'dimensions'->>'reference_video')::boolean THEN ' / With reference video' ELSE ' / Without reference video' END || ' / ' || (e.intent->>'meter'), e.version, NULL::text, NULL::text, e.created_at
 FROM retail_media_enrollment_changes e JOIN organizations o ON o.id=e.organization_id JOIN projects p ON p.id=e.project_id AND p.organization_id=e.organization_id LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)

 UNION ALL
 (SELECT * FROM (
 SELECT 'balance_grant', e.id::text, 'configuration', 'noncash_balance_granted', e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE COALESCE(a.name,'Unknown actor') END,
   o.name || ' / ' || e.currency, NULL::bigint, NULL::text, NULL::text, e.created_at
 FROM customer_balance_grants e JOIN organizations o ON o.id=e.organization_id LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)

 UNION ALL
 (SELECT * FROM (
 SELECT 'gift_correction', e.id::text, 'configuration', 'unused_noncash_gift_corrected', e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE COALESCE(a.name,'Unknown actor') END,
   o.name || ' / ' || e.currency, NULL::bigint, NULL::text, NULL::text, e.created_at
 FROM customer_balance_grant_corrections e JOIN organizations o ON o.id=e.organization_id LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)

 UNION ALL
 (SELECT * FROM (
 SELECT 'media_liability', e.id::text, 'supplier', 'media_liability_' || e.action, e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE COALESCE(a.name,'Unknown actor') END,
   b.name || ' / ' || (h.identity->>'model_alias') || ' / ' || (h.identity->'dimensions'->>'resolution') || ' / ' || (h.identity->'dimensions'->>'channel') || CASE WHEN (h.identity->'dimensions'->>'reference_video')::boolean THEN ' / With reference video' ELSE ' / Without reference video' END || ' / ' || (h.identity->>'meter'), e.version, NULL::text, NULL::text, e.created_at
 FROM media_liability_qualification_changes e JOIN media_liability_qualification_heads h ON h.id=e.head_id JOIN provider_businesses b ON b.id=h.supplier_id LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='supplier') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)

 UNION ALL
 (SELECT * FROM (
 SELECT 'credit_policy', e.id::text, 'configuration', 'credit_policy_approved', e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE COALESCE(a.name,'Unknown actor') END,
   o.name || ' / ' || p.currency, e.revision, NULL::text, NULL::text, e.created_at
 FROM customer_credit_policy_events e
 JOIN customer_balance_policy_revisions p ON p.account_id=e.account_id AND p.revision=e.revision
 JOIN organizations o ON o.id=p.organization_id
 LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)

 UNION ALL
 (SELECT * FROM (
 SELECT 'grant_preparation', e.id::text, 'configuration', 'noncash_grant_prepared', e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' ELSE COALESCE(a.name,'Unknown actor') END,
   o.name || ' / ' || e.currency, NULL::bigint, NULL::text, NULL::text, e.created_at
 FROM prepared_customer_balance_grants e JOIN organizations o ON o.id=e.organization_id LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)

 UNION ALL
 (SELECT * FROM (
 SELECT 'registration_policy', e.revision::text, 'configuration',
   CASE WHEN e.mode='approval_required' THEN 'registration_preview_enabled' ELSE 'registration_disabled' END,
   e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' WHEN e.actor_kind='operator' THEN COALESCE(a.name,'Unknown actor') ELSE 'Unknown actor' END,
   'Account registration policy', e.revision, NULL::text, NULL::text, e.created_at
 FROM platform_registration_policy_events e LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='configuration') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)

 UNION ALL
 (SELECT * FROM (
 SELECT 'registration_review', e.id::text, 'access', e.action, e.actor_kind,
   CASE WHEN e.actor_kind='installation' THEN 'Installation administrator' WHEN e.actor_kind='operator' THEN COALESCE(a.name,'Unknown actor') ELSE 'Unknown actor' END,
   e.target_label, e.revision, NULL::text, NULL::text, e.created_at
 FROM account_registration_review_events e LEFT JOIN admin_operators a ON a.id=e.actor_operator_id
 WHERE ($1::text IS NULL OR $1='access') AND ($2::text IS NULL OR e.created_at<=$2::text::timestamptz)
 ) projection(source,event_id,category,action,actor_kind,actor_label,target_label,revision,before_role,after_role,created_at) WHERE ($1::text IS NULL OR category=$1)
 AND ($2::text IS NULL OR (created_at,source,event_id)<($2::text::timestamptz,$3::text,$4::text))
 AND EXISTS (SELECT 1 FROM search_filter f WHERE f.needle IS NULL
   OR strpos(lower(concat_ws(' ',replace(action,'_',' '),actor_label,target_label,category)),f.needle)>0
   OR ARRAY['action:'||action,'actor:'||actor_kind,'source:'||source,'category:'||category] && f.labels)
 ORDER BY created_at DESC,event_id DESC LIMIT $5)

)
