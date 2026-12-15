//! Provider earnings are an independent liability ledger, never derived from customer cost.
use crate::{OperatorAuditActor, Store, StoreError, TenantScope, TokenRates};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction};
use uuid::Uuid;

const SETTLEMENT_MAX_TIMESTAMP_MS: i64 = 253_402_300_799_999;

/// Immutable result of recording one external Provider payment. Amounts stay
/// exact decimal strings; remaining values describe the same currency after
/// this settlement. No customer or request identity is included.
#[derive(Debug, Clone, Serialize)]
pub struct ProviderSettlementResult {
    pub id: Uuid,
    pub currency: String,
    pub amount_nanos: String,
    pub entry_count: i64,
    pub remaining_unpaid_nanos: String,
    pub remaining_entry_count: i64,
}

/// Read-only estimate of a period settlement. The caller may use it to confirm
/// the exact amount before recording; the write independently revalidates the
/// same unpaid rows.
#[derive(Debug, Clone, Serialize)]
pub struct ProviderSettlementPreview {
    pub currency: String,
    pub from_ms: Option<i64>,
    pub cutoff_ms: i64,
    pub entry_count: i64,
    pub amount_nanos: String,
    pub remaining_unpaid_nanos: String,
    pub remaining_entry_count: i64,
}

enum ProviderSettlementSelection {
    Attempts(Vec<Uuid>),
    Period {
        currency: String,
        from_ms: Option<i64>,
        cutoff_ms: i64,
    },
}

fn valid_settlement_period(currency: &str, from_ms: Option<i64>, cutoff_ms: i64) -> bool {
    currency.len() == 3
        && currency.bytes().all(|byte| byte.is_ascii_uppercase())
        && (0..=SETTLEMENT_MAX_TIMESTAMP_MS).contains(&cutoff_ms)
        && from_ms.is_none_or(|from| {
            (0..=SETTLEMENT_MAX_TIMESTAMP_MS).contains(&from) && from < cutoff_ms
        })
}

fn settlement_entry_count(len: usize) -> Result<i64, StoreError> {
    i64::try_from(len).map_err(|_| StoreError::ProviderSettlementOverflow)
}

async fn unpaid_provider_totals(
    tx: &mut Transaction<'_, Postgres>,
    provider: Uuid,
    currency: &str,
) -> Result<(String, i64), StoreError> {
    sqlx::query_as(
        "SELECT COALESCE(SUM(e.amount_nanos),0)::text,COUNT(*) \
         FROM provider_earnings e \
         LEFT JOIN provider_settlement_entries s ON s.attempt_id=e.attempt_id \
         WHERE e.provider_id=$1 AND e.currency=$2 AND e.amount_nanos>0 AND s.attempt_id IS NULL \
           AND NOT EXISTS(SELECT 1 FROM provider_cost_reconciliations pcr WHERE pcr.attempt_id=e.attempt_id AND pcr.status='pending_reconciliation')",
    )
    .bind(provider)
    .bind(currency)
    .fetch_one(&mut **tx)
    .await
    .map_err(StoreError::from)
}

async fn unpaid_provider_totals_outside_period(
    tx: &mut Transaction<'_, Postgres>,
    provider: Uuid,
    currency: &str,
    from_ms: Option<i64>,
    cutoff_ms: i64,
) -> Result<(String, i64), StoreError> {
    sqlx::query_as(
        "SELECT COALESCE(SUM(e.amount_nanos),0)::text,COUNT(*) \
         FROM provider_earnings e \
         LEFT JOIN provider_settlement_entries s ON s.attempt_id=e.attempt_id \
         WHERE e.provider_id=$1 AND e.currency=$2 AND e.amount_nanos>0 AND s.attempt_id IS NULL \
           AND NOT EXISTS(SELECT 1 FROM provider_cost_reconciliations pcr WHERE pcr.attempt_id=e.attempt_id AND pcr.status='pending_reconciliation') \
           AND NOT (e.created_at <= to_timestamp($4::bigint / 1000.0) \
                    AND ($3::bigint IS NULL OR e.created_at >= to_timestamp($3::bigint / 1000.0)))",
    )
    .bind(provider)
    .bind(currency)
    .bind(from_ms)
    .bind(cutoff_ms)
    .fetch_one(&mut **tx)
    .await
    .map_err(StoreError::from)
}

#[derive(Serialize, sqlx::FromRow)]
pub struct ProviderMembership {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub role: String,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct SupplierProfile {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub website_url: String,
    pub logo_url: String,
    pub model_access_mode: String,
    pub default_discount_bps: i32,
    pub allowlisted_models: Vec<String>,
    pub blocklisted_models: Vec<String>,
    pub revision: i64,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderBusinessCreate {
    pub name: String,
    pub description: Option<String>,
    pub website_url: Option<String>,
    pub logo_url: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SupplierProfileUpdate {
    pub name: Option<String>,
    pub description: Option<String>,
    pub website_url: Option<String>,
    pub logo_url: Option<String>,
    pub model_access_mode: Option<String>,
    pub default_discount_bps: Option<i32>,
    pub allowlisted_models: Option<Vec<String>>,
    pub blocklisted_models: Option<Vec<String>>,
    pub expected_revision: Option<i64>,
}

fn valid_profile_url(value: &str) -> bool {
    value.is_empty()
        || (value.len() <= 2048
            && !value.chars().any(char::is_control)
            && url::Url::parse(value).is_ok_and(|url| {
                matches!(url.scheme(), "http" | "https")
                    && url.host_str().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
            }))
}

fn valid_profile_fields(
    name: &str,
    description: Option<&str>,
    website: Option<&str>,
    logo: Option<&str>,
) -> bool {
    valid_text(name, 100)
        && description.is_none_or(|value| {
            value.chars().count() <= 2000
                && !value
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
        })
        && website.is_none_or(valid_profile_url)
        && logo.is_none_or(valid_profile_url)
}

/// Optional edits distinguish omission from explicit category clearing.
#[derive(Default)]
pub struct ProviderOfferSchedule<'a> {
    pub cached_prompt_rate: Option<Option<&'a str>>,
    pub reasoning_completion_rate: Option<Option<&'a str>>,
    pub cache_write_prompt_rate: Option<Option<&'a str>>,
    pub context_tiers: Option<&'a [crate::ContextPriceTier]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProviderOfferInput {
    pub model_alias: String,
    pub currency: String,
    // Decimal integer strings avoid losing nanounits in browser JSON numbers.
    pub prompt_rate: String,
    pub completion_rate: String,
    pub expected_revision: Option<Uuid>,
}

fn valid_text(value: &str, max: usize) -> bool {
    !value.trim().is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

fn map_qualification_write_error(error: sqlx::Error) -> StoreError {
    // Qualification writes translate a missing budget (P0008) into a conflict.
    if error
        .as_database_error()
        .and_then(|database_error| database_error.code())
        .is_some_and(|code| code == "P0008")
    {
        StoreError::Conflict
    } else {
        crate::trigger_error::map(error)
    }
}

impl Store {
    /// Explicit offers require an enabled matching route and current qualification before exposure.
    /// Legacy routes without a Provider offer retain their existing behavior.
    pub async fn unavailable_supplier_models(&self) -> Result<Vec<String>, StoreError> {
        Ok(sqlx::query_scalar("SELECT model_alias FROM provider_offers WHERE NOT niu_supplier_model_route_available(model_alias)")
            .fetch_all(&self.pool).await?)
    }
    pub async fn supplier_model_available(&self, alias: &str) -> Result<bool, StoreError> {
        Ok(
            sqlx::query_scalar("SELECT niu_supplier_model_route_available($1)")
                .bind(alias)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Model aliases with an active, currently qualified text Provider offer whose
    /// Active, qualified Provider text offer aliases aligned with the configured
    /// platform currency (when configured) whose underlying route is available
    /// for commercial dispatch.
    pub async fn active_text_provider_offer_aliases(
        &self,
    ) -> Result<std::collections::BTreeSet<String>, StoreError> {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT o.model_alias \
             FROM provider_offers o \
             JOIN provider_offer_revisions r ON r.id = o.current_revision \
             WHERE r.rate_kind = 'text' \
               AND o.active \
               AND niu_supplier_model_route_available(o.model_alias) \
               AND ( \
                 NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                 OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = r.currency) \
               )",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// Active, qualified platform-currency Provider text offer aliases that carry
    /// a real positive procurement rate (> 1 nanounit, ignoring 1-nanounit free-model
    /// placeholders). Used by catalog readiness checks to match admission's
    /// zero-price-on-paid-route safeguard.
    pub async fn active_paid_text_provider_offer_aliases(
        &self,
    ) -> Result<std::collections::BTreeSet<String>, StoreError> {
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT o.model_alias \
             FROM provider_offers o \
             JOIN provider_offer_revisions r ON r.id = o.current_revision \
             WHERE r.rate_kind = 'text' \
               AND o.active \
               AND niu_supplier_model_route_available(o.model_alias) \
               AND ( \
                 NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                 OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = r.currency) \
               ) \
               AND ( \
                 r.prompt_rate > 1 \
                 OR r.completion_rate > 1 \
                 OR COALESCE(r.cached_prompt_rate, 0) > 1 \
                 OR COALESCE(r.reasoning_completion_rate, 0) > 1 \
                 OR COALESCE(r.cache_write_prompt_rate, 0) > 1 \
               )",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    /// Procurement currency and base text rates from an active, qualified Provider offer
    /// aligned with the configured platform currency (when configured).
    pub async fn active_provider_offer_text_pricing(
        &self,
        alias: &str,
    ) -> Result<Option<(String, i64, i64)>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT r.currency, r.prompt_rate, r.completion_rate \
             FROM provider_offers o \
             JOIN provider_offer_revisions r ON r.id = o.current_revision \
             WHERE o.model_alias = $1 \
               AND r.rate_kind = 'text' \
               AND o.active \
               AND niu_supplier_model_route_available(o.model_alias) \
               AND ( \
                 NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                 OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = r.currency) \
               ) \
             ORDER BY o.id \
             LIMIT 1",
        )
        .bind(alias)
        .fetch_optional(&self.pool)
        .await?)
    }
    pub async fn catalog_provider_names(
        &self,
        ids: &[Uuid],
    ) -> Result<std::collections::BTreeMap<Uuid, String>, StoreError> {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "SELECT id, name FROM provider_businesses WHERE id = ANY($1) AND deleted_at IS NULL",
        )
        .bind(ids)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    pub async fn provider_businesses(&self) -> Result<Vec<Value>, StoreError> {
        let query = format!(
            "SELECT jsonb_build_object(\
                'id',p.id,\
                'slug',p.slug,\
                'name',p.name,\
                'logo_url',p.logo_url,\
                'integration_type',COALESCE(pis.integration_type,'custom'),\
                'model_access_mode',p.model_access_mode,\
                'default_discount_bps',p.default_discount_bps,\
                'api_keys',(SELECT COUNT(*) FROM vendor_supplier_ownership o WHERE o.provider_id=p.id),\
                'configured_api_keys',(SELECT COUNT(*) FROM vendors v JOIN vendor_supplier_ownership o ON o.vendor_id=v.id WHERE o.provider_id=p.id AND octet_length(v.credential_ciphertext) > 0),\
                'models',(SELECT COUNT(*) FROM vendor_models vm JOIN vendor_supplier_ownership o ON o.vendor_id=vm.vendor_id WHERE o.provider_id=p.id),\
                'enabled_api_keys',(SELECT COUNT(*) FROM vendors v JOIN vendor_supplier_ownership o ON o.vendor_id=v.id WHERE o.provider_id=p.id AND v.enabled AND octet_length(v.credential_ciphertext) > 0),\
                'enabled_model_routes',(SELECT COUNT(*) FROM vendor_models vm JOIN vendor_supplier_ownership o ON o.vendor_id=vm.vendor_id WHERE o.provider_id=p.id AND vm.enabled AND niu_model_has_enabled_vendor(vm.alias)),\
                'internal_api_keys',(SELECT COUNT(*) FROM vendor_supplier_ownership o JOIN personal_vendor_ownership po ON po.vendor_id=o.vendor_id WHERE o.provider_id=p.id),\
                'internal_model_routes',(SELECT COUNT(*) FROM vendor_models vm JOIN vendor_supplier_ownership o ON o.vendor_id=vm.vendor_id JOIN personal_vendor_ownership po ON po.vendor_id=vm.vendor_id WHERE o.provider_id=p.id),\
                'offers',(SELECT COUNT(*) FROM provider_offers f WHERE f.provider_id=p.id),\
                'ready_offers',(SELECT COUNT(*) FROM provider_offers f JOIN vendor_models vm ON vm.alias=f.model_alias AND vm.vendor_id=f.vendor_id JOIN vendor_supplier_ownership own ON own.vendor_id=vm.vendor_id AND own.provider_id=p.id WHERE f.provider_id=p.id AND f.active AND vm.enabled AND niu_model_has_enabled_vendor(vm.alias) AND niu_offer_qualification_current(p.id,f.id,f.current_revision)),\
                'ready_models',(SELECT COUNT(DISTINCT COALESCE(CASE WHEN NOT EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id=v.id) AND NOT (vm.capabilities ? 'video_schema') THEN COALESCE(niu_public_model_id(v.api_base,vm.upstream_model), vm.canonical_model_id, (SELECT mrp.alias FROM model_route_pools mrp WHERE mrp.provider_managed AND mrp.candidates @> jsonb_build_array(jsonb_build_object('alias', vm.alias)) LIMIT 1)) END, vm.alias)) FROM provider_offers f JOIN provider_offer_revisions fr ON fr.id=f.current_revision JOIN vendor_models vm ON vm.alias=f.model_alias AND vm.vendor_id=f.vendor_id JOIN vendors v ON v.id=vm.vendor_id JOIN vendor_supplier_ownership own ON own.vendor_id=v.id AND own.provider_id=p.id WHERE f.provider_id=p.id AND f.active AND vm.enabled AND niu_model_has_enabled_vendor(vm.alias) AND niu_offer_qualification_current(p.id,f.id,f.current_revision) AND (EXISTS (SELECT 1 FROM platform_retail_price_heads pr WHERE pr.current_revision IS NOT NULL AND (pr.model_alias = COALESCE(niu_public_model_id(v.api_base,vm.upstream_model), vm.canonical_model_id, (SELECT mrp.alias FROM model_route_pools mrp WHERE mrp.provider_managed AND mrp.candidates @> jsonb_build_array(jsonb_build_object('alias', vm.alias)) LIMIT 1), vm.alias) OR pr.model_alias = vm.alias)) OR EXISTS (SELECT 1 FROM customer_tariffs ct JOIN customer_tariff_revisions ctr ON ctr.id=ct.current_revision WHERE (ct.model_alias = COALESCE(niu_public_model_id(v.api_base,vm.upstream_model), vm.canonical_model_id, (SELECT mrp.alias FROM model_route_pools mrp WHERE mrp.provider_managed AND mrp.candidates @> jsonb_build_array(jsonb_build_object('alias', vm.alias)) LIMIT 1), vm.alias) OR ct.model_alias = vm.alias) AND ctr.currency = fr.currency AND ctr.prompt_rate >= fr.prompt_rate AND ctr.completion_rate >= fr.completion_rate)) AND NOT niu_vendor_model_health_unhealthy(v.id, vm.alias) AND NOT niu_vendor_cooldown_active(v.id)),\
                'recovering_models',(SELECT COUNT(DISTINCT COALESCE(niu_public_model_id(v.api_base,vm.upstream_model), vm.canonical_model_id, (SELECT mrp.alias FROM model_route_pools mrp WHERE mrp.provider_managed AND mrp.candidates @> jsonb_build_array(jsonb_build_object('alias', vm.alias)) LIMIT 1), vm.alias)) FROM vendor_models vm JOIN vendors v ON v.id=vm.vendor_id JOIN vendor_supplier_ownership own ON own.vendor_id=v.id AND own.provider_id=p.id WHERE vm.enabled AND v.enabled AND (niu_vendor_model_health_unhealthy(v.id, vm.alias) OR niu_vendor_cooldown_active(v.id)) AND NOT EXISTS (SELECT 1 FROM vendor_models vm2 JOIN vendors v2 ON v2.id=vm2.vendor_id JOIN vendor_supplier_ownership own2 ON own2.vendor_id=v2.id AND own2.provider_id=p.id WHERE vm2.enabled AND v2.enabled AND NOT niu_vendor_model_health_unhealthy(v2.id, vm2.alias) AND NOT niu_vendor_cooldown_active(v2.id) AND COALESCE(niu_public_model_id(v2.api_base,vm2.upstream_model), vm2.canonical_model_id, (SELECT mrp2.alias FROM model_route_pools mrp2 WHERE mrp2.provider_managed AND mrp2.candidates @> jsonb_build_array(jsonb_build_object('alias', vm2.alias)) LIMIT 1), vm2.alias) = COALESCE(niu_public_model_id(v.api_base,vm.upstream_model), vm.canonical_model_id, (SELECT mrp3.alias FROM model_route_pools mrp3 WHERE mrp3.provider_managed AND mrp3.candidates @> jsonb_build_array(jsonb_build_object('alias', vm.alias)) LIMIT 1), vm.alias))),\
                'known_model_names',COALESCE((SELECT jsonb_agg(DISTINCT nm) FROM (
                    SELECT vm.alias AS nm FROM vendor_models vm JOIN vendor_supplier_ownership own ON own.vendor_id=vm.vendor_id WHERE own.provider_id=p.id
                    UNION
                    SELECT vm.upstream_model AS nm FROM vendor_models vm JOIN vendor_supplier_ownership own ON own.vendor_id=vm.vendor_id WHERE own.provider_id=p.id
                    UNION
                    SELECT niu_public_model_id(v.api_base, vm.upstream_model) AS nm FROM vendor_models vm JOIN vendors v ON v.id=vm.vendor_id JOIN vendor_supplier_ownership own ON own.vendor_id=vm.vendor_id WHERE own.provider_id=p.id AND niu_public_model_id(v.api_base, vm.upstream_model) IS NOT NULL
                    UNION
                    SELECT vm.capabilities->'catalog'->>'name' AS nm FROM vendor_models vm JOIN vendor_supplier_ownership own ON own.vendor_id=vm.vendor_id WHERE own.provider_id=p.id AND vm.capabilities->'catalog'->>'name' IS NOT NULL
                    UNION
                    SELECT f.model_alias AS nm FROM provider_offers f WHERE f.provider_id=p.id
                    UNION
                    SELECT rp.alias AS nm FROM model_route_pools rp WHERE EXISTS (
                        SELECT 1 FROM jsonb_array_elements(rp.candidates) c
                        JOIN vendor_models vm ON vm.alias = c->>'alias'
                        JOIN vendor_supplier_ownership own ON own.vendor_id = vm.vendor_id
                        WHERE own.provider_id = p.id
                    )
                    UNION
                    SELECT rp.display_name AS nm FROM model_route_pools rp WHERE rp.display_name IS NOT NULL AND EXISTS (
                        SELECT 1 FROM jsonb_array_elements(rp.candidates) c
                        JOIN vendor_models vm ON vm.alias = c->>'alias'
                        JOIN vendor_supplier_ownership own ON own.vendor_id = vm.vendor_id
                        WHERE own.provider_id = p.id
                    )
                    UNION
                    SELECT r.upstream_model AS nm
                    FROM vendor_model_readiness r
                    JOIN vendors v ON v.id = r.vendor_id
                    JOIN vendor_supplier_ownership own ON own.vendor_id = v.id AND own.provider_id = p.id
                    WHERE r.provider_id = p.id AND r.credential_version = v.credential_effective_revision
                    UNION
                    SELECT r.canonical_model_id AS nm
                    FROM vendor_model_readiness r
                    JOIN vendors v ON v.id = r.vendor_id
                    JOIN vendor_supplier_ownership own ON own.vendor_id = v.id AND own.provider_id = p.id
                    WHERE r.provider_id = p.id AND r.credential_version = v.credential_effective_revision
                    UNION
                    SELECT r.display_name AS nm
                    FROM vendor_model_readiness r
                    JOIN vendors v ON v.id = r.vendor_id
                    JOIN vendor_supplier_ownership own ON own.vendor_id = v.id AND own.provider_id = p.id
                    WHERE r.provider_id = p.id
                      AND r.credential_version = v.credential_effective_revision
                      AND r.display_name IS NOT NULL
                ) sub WHERE nm IS NOT NULL AND btrim(nm) <> ''),'[]'::jsonb),\
                'keys',COALESCE((SELECT jsonb_agg(k ORDER BY k_ord NULLS LAST, k_created, k_id) FROM (SELECT {} AS k, v.key_ordinal AS k_ord, v.created_at AS k_created, v.id AS k_id FROM vendors v JOIN vendor_supplier_ownership o ON o.vendor_id=v.id LEFT JOIN vendor_integration_settings vis ON vis.vendor_id=v.id WHERE o.provider_id=p.id AND octet_length(v.credential_ciphertext) > 0) sub),'[]'::jsonb),\
                'members',(SELECT COUNT(*) FROM provider_memberships m JOIN admin_operators a ON a.id=m.operator_id WHERE m.provider_id=p.id AND m.active AND a.revoked_at IS NULL)\
             ) FROM provider_businesses p LEFT JOIN provider_integration_settings pis ON pis.provider_id=p.id WHERE p.deleted_at IS NULL ORDER BY p.name,p.id",
            crate::vendor_credentials::VENDOR_DETAIL_JSON_SQL
        );
        let mut rows: Vec<Value> = sqlx::query_scalar(&query).fetch_all(&self.pool).await?;
        let discovery_map = self.provider_discovery_summaries().await?;
        let billing_map = self.latest_settled_billing_events_by_provider().await?;
        let terms_map = self.provider_procurement_terms_summaries().await?;
        for row in &mut rows {
            let pid = row
                .get("id")
                .and_then(Value::as_str)
                .and_then(|s| Uuid::parse_str(s).ok());
            let discovery = pid
                .and_then(|id| discovery_map.get(&id).cloned())
                .unwrap_or_else(|| {
                    json!({
                        "status": "unknown",
                        "ready_models": 0,
                        "preparing_models": 0,
                        "awaiting_pricing_models": 0,
                        "checking_pricing_models": 0,
                        "verifying_models": 0,
                        "unavailable_models": 0,
                        "discovered_models": null,
                        "has_confirmed_receipt": false,
                        "credential_status": "none",
                        "last_attempt_at": null,
                        "last_completed_at": null,
                        "next_check_at": null,
                        "error_code": null,
                        "http_status": null,
                        "receipts": [],
                        "discovered_models_detail": [],
                    })
                });
            let latest_billing = pid.and_then(|id| billing_map.get(&id).cloned());
            let procurement_terms = pid
                .and_then(|id| terms_map.get(&id).cloned())
                .unwrap_or_else(|| {
                    json!({
                        "has_active_terms": false,
                        "active_terms": null,
                        "awaiting_pricing_models": 0,
                    })
                });
            if let Some(obj) = row.as_object_mut() {
                obj.insert("discovery".to_owned(), discovery);
                obj.insert(
                    "latest_settled_billing_event".to_owned(),
                    latest_billing.unwrap_or(Value::Null),
                );
                obj.insert("procurement_terms".to_owned(), procurement_terms);
            }
        }
        Ok(rows)
    }

    /// Distinct model IDs, canonical catalog IDs, route aliases, and display names
    /// currently present in this deployment's storage (no upstream calls).
    pub async fn known_deployment_model_names(&self) -> Result<Vec<String>, StoreError> {
        let rows: Vec<String> = sqlx::query_scalar(
            r#"
            SELECT DISTINCT nm FROM (
                SELECT vm.alias AS nm FROM vendor_models vm
                UNION
                SELECT vm.upstream_model AS nm FROM vendor_models vm
                UNION
                SELECT niu_public_model_id(v.api_base, vm.upstream_model) AS nm
                FROM vendor_models vm
                JOIN vendors v ON v.id = vm.vendor_id
                WHERE niu_public_model_id(v.api_base, vm.upstream_model) IS NOT NULL
                UNION
                SELECT vm.capabilities->'catalog'->>'name' AS nm
                FROM vendor_models vm
                WHERE vm.capabilities->'catalog'->>'name' IS NOT NULL
                UNION
                SELECT f.model_alias AS nm FROM provider_offers f
                UNION
                SELECT pr.model_alias AS nm FROM platform_retail_price_heads pr
                UNION
                SELECT rp.alias AS nm FROM model_route_pools rp
                UNION
                SELECT rp.display_name AS nm FROM model_route_pools rp
                WHERE rp.display_name IS NOT NULL
                UNION
                SELECT r.upstream_model AS nm
                FROM vendor_model_readiness r
                JOIN vendors v ON v.id = r.vendor_id
                WHERE r.credential_version = v.credential_effective_revision
                UNION
                SELECT r.canonical_model_id AS nm
                FROM vendor_model_readiness r
                JOIN vendors v ON v.id = r.vendor_id
                WHERE r.credential_version = v.credential_effective_revision
                UNION
                SELECT r.display_name AS nm
                FROM vendor_model_readiness r
                JOIN vendors v ON v.id = r.vendor_id
                WHERE r.credential_version = v.credential_effective_revision
                  AND r.display_name IS NOT NULL
            ) sub
            WHERE nm IS NOT NULL AND btrim(nm) <> ''
            ORDER BY nm
            "#,
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn provider_memberships(
        &self,
        operator: Uuid,
    ) -> Result<Vec<ProviderMembership>, StoreError> {
        Ok(sqlx::query_as("SELECT p.id,p.slug,p.name,m.role FROM provider_businesses p JOIN provider_memberships m ON m.provider_id=p.id JOIN admin_operators a ON a.id=m.operator_id WHERE m.operator_id=$1 AND m.active AND a.revoked_at IS NULL AND p.deleted_at IS NULL ORDER BY p.name,p.id")
            .bind(operator).fetch_all(&self.pool).await?)
    }

    pub async fn provider_member(
        &self,
        provider: Uuid,
        operator: Uuid,
        write: bool,
    ) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM provider_memberships m JOIN admin_operators a ON a.id=m.operator_id WHERE m.provider_id=$1 AND m.operator_id=$2 AND m.active AND a.revoked_at IS NULL AND (NOT $3 OR m.role='manager'))")
            .bind(provider).bind(operator).bind(write).fetch_one(&self.pool).await?)
    }

    pub async fn create_provider_business(&self, name: &str) -> Result<Uuid, StoreError> {
        self.create_provider_business_recorded(
            &ProviderBusinessCreate {
                name: name.into(),
                ..Default::default()
            },
            None,
        )
        .await
    }

    pub async fn create_provider_business_audited(
        &self,
        name: &str,
        actor: OperatorAuditActor,
    ) -> Result<Uuid, StoreError> {
        self.create_provider_business_recorded(
            &ProviderBusinessCreate {
                name: name.into(),
                ..Default::default()
            },
            Some(actor),
        )
        .await
    }

    pub async fn create_provider_business_with_profile_audited(
        &self,
        input: &ProviderBusinessCreate,
        actor: OperatorAuditActor,
    ) -> Result<Uuid, StoreError> {
        self.create_provider_business_recorded(input, Some(actor))
            .await
    }

    async fn create_provider_business_recorded(
        &self,
        input: &ProviderBusinessCreate,
        actor: Option<OperatorAuditActor>,
    ) -> Result<Uuid, StoreError> {
        let description = input.description.as_deref().map(str::trim);
        let website = input.website_url.as_deref().map(str::trim);
        let logo = input.logo_url.as_deref().map(str::trim);
        if !valid_profile_fields(&input.name, description, website, logo) {
            return Err(StoreError::InvalidAccount);
        }
        let id = Uuid::new_v4();
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("INSERT INTO provider_businesses(id,name,slug,description,website_url,logo_url) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(id)
            .bind(input.name.trim())
            .bind(crate::workspace_creation::workspace_slug_from_name(&input.name))
            .bind(description.unwrap_or_default())
            .bind(website.unwrap_or_default())
            .bind(logo.unwrap_or_default())
            .execute(&mut *tx)
            .await?;
        let (actor_kind, actor_id) = actor.map_or(("unknown", None), |value| value.kind_and_id());
        sqlx::query("INSERT INTO provider_audit_events(provider_id,action,resource_id,actor_kind,actor_operator_id) VALUES($1,'provider_created',$1,$2,$3)")
            .bind(id).bind(actor_kind).bind(actor_id).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(id)
    }

    pub async fn supplier_profile(
        &self,
        provider: Uuid,
    ) -> Result<Option<SupplierProfile>, StoreError> {
        Ok(sqlx::query_as("SELECT id,slug,name,description,website_url,logo_url,model_access_mode,default_discount_bps,allowlisted_models,blocklisted_models,profile_revision AS revision FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL")
            .bind(provider).fetch_optional(&self.pool).await?)
    }

    pub async fn update_supplier_profile(
        &self,
        provider: Uuid,
        input: &SupplierProfileUpdate,
    ) -> Result<SupplierProfile, StoreError> {
        self.update_supplier_profile_recorded(provider, input, None)
            .await
    }

    pub async fn update_supplier_profile_audited(
        &self,
        provider: Uuid,
        input: &SupplierProfileUpdate,
        actor: OperatorAuditActor,
    ) -> Result<SupplierProfile, StoreError> {
        self.update_supplier_profile_recorded(provider, input, Some(actor))
            .await
    }

    async fn update_supplier_profile_recorded(
        &self,
        provider: Uuid,
        input: &SupplierProfileUpdate,
        actor: Option<OperatorAuditActor>,
    ) -> Result<SupplierProfile, StoreError> {
        fn normalize_model_list(list: &[String]) -> Result<Vec<String>, StoreError> {
            if list.len() > 2000 {
                return Err(StoreError::InvalidAccount);
            }
            let mut normalized = Vec::with_capacity(list.len());
            for item in list {
                let trimmed = item.trim();
                if trimmed.is_empty()
                    || trimmed.len() > 200
                    || trimmed.chars().any(char::is_control)
                {
                    return Err(StoreError::InvalidAccount);
                }
                normalized.push(trimmed.to_owned());
            }
            normalized.sort();
            normalized.dedup();
            Ok(normalized)
        }
        let name = input.name.as_deref().map(str::trim);
        let description = input.description.as_deref().map(str::trim);
        let website = input.website_url.as_deref().map(str::trim);
        let logo = input.logo_url.as_deref().map(str::trim);
        let access_mode = input.model_access_mode.as_deref().map(str::trim);
        let allowlisted = input
            .allowlisted_models
            .as_deref()
            .map(normalize_model_list)
            .transpose()?;
        let blocklisted = input
            .blocklisted_models
            .as_deref()
            .map(normalize_model_list)
            .transpose()?;
        if !name.is_none_or(|value| valid_text(value, 100))
            || !description.is_none_or(|value| {
                value.chars().count() <= 2000
                    && !value
                        .chars()
                        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            })
            || !website.is_none_or(valid_profile_url)
            || !logo.is_none_or(valid_profile_url)
            || input.expected_revision.is_some_and(|v| v < 1)
            || access_mode.is_some_and(|mode| !matches!(mode, "all" | "allowlist" | "blocklist"))
            || input
                .default_discount_bps
                .is_some_and(|bps| !(10..=100_000).contains(&bps))
        {
            return Err(StoreError::InvalidAccount);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let (existing_slug, existing_name): (String, String) = sqlx::query_as(
            "SELECT slug, name FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
        )
        .bind(provider)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        // BJ1 (416–417): Prevent a custom provider's display nickname from impersonating
        // a verified built-in official brand while preserving official presets themselves.
        if let Some(next_name) = name
            && !is_builtin_provider_slug(&existing_slug)
            && is_reserved_builtin_brand_name(next_name)
        {
            return Err(StoreError::InvalidAccount);
        }
        let audit_label = name.unwrap_or(existing_name.as_str());
        let profile = sqlx::query_as("UPDATE provider_businesses SET name=COALESCE($2,name),description=COALESCE($3,description),website_url=COALESCE($4,website_url),logo_url=COALESCE($5,logo_url),model_access_mode=COALESCE($6,model_access_mode),default_discount_bps=COALESCE($7,default_discount_bps),allowlisted_models=COALESCE($8,allowlisted_models),blocklisted_models=COALESCE($9,blocklisted_models),profile_revision=profile_revision+1 WHERE id=$1 AND deleted_at IS NULL AND ($10::bigint IS NULL OR profile_revision=$10) RETURNING id,slug,name,description,website_url,logo_url,model_access_mode,default_discount_bps,allowlisted_models,blocklisted_models,profile_revision AS revision")
            .bind(provider).bind(name).bind(description).bind(website).bind(logo).bind(access_mode).bind(input.default_discount_bps).bind(allowlisted).bind(blocklisted).bind(input.expected_revision)
            .fetch_optional(&mut *tx).await?.ok_or(StoreError::Conflict)?;
        let (actor_kind, actor_id) = actor.map_or(("unknown", None), |value| value.kind_and_id());
        sqlx::query("INSERT INTO provider_audit_events(provider_id,action,resource_id,actor_kind,actor_operator_id,provider_label) VALUES($1,'supplier_profile_updated',$1,$2,$3,$4)").bind(provider).bind(actor_kind).bind(actor_id).bind(audit_label).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(profile)
    }

    /// Retain audit history; only an unconfigured Provider can leave the directory.
    pub async fn delete_provider_business(&self, provider: Uuid) -> Result<(), StoreError> {
        self.delete_provider_business_recorded(provider, None).await
    }

    pub async fn delete_provider_business_audited(
        &self,
        provider: Uuid,
        actor: OperatorAuditActor,
    ) -> Result<(), StoreError> {
        self.delete_provider_business_recorded(provider, Some(actor))
            .await
    }

    async fn delete_provider_business_recorded(
        &self,
        provider: Uuid,
        actor: Option<OperatorAuditActor>,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "SELECT id FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
        )
        .bind(provider)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        let dependent: bool = sqlx::query_scalar(
            "SELECT EXISTS( \
                 SELECT 1 FROM vendor_supplier_ownership o \
                 JOIN vendors v ON v.id = o.vendor_id \
                 WHERE o.provider_id = $1 \
                   AND (v.enabled OR octet_length(v.credential_ciphertext) > 0) \
             ) \
             OR EXISTS(SELECT 1 FROM provider_offers WHERE provider_id = $1) \
             OR EXISTS(SELECT 1 FROM provider_memberships WHERE provider_id = $1 AND active)",
        )
        .bind(provider)
        .fetch_one(&mut *tx)
        .await?;
        if dependent {
            return Err(StoreError::Conflict);
        }
        sqlx::query("UPDATE provider_businesses SET deleted_at=now() WHERE id=$1")
            .bind(provider)
            .execute(&mut *tx)
            .await?;
        let (actor_kind, actor_id) = actor.map_or(("unknown", None), |value| value.kind_and_id());
        sqlx::query("INSERT INTO provider_audit_events(provider_id,action,resource_id,actor_kind,actor_operator_id) VALUES($1,'supplier_deleted',$1,$2,$3)")
            .bind(provider).bind(actor_kind).bind(actor_id).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    pub async fn payment_gateway_configuration(
        &self,
    ) -> Result<Option<(i64, Vec<u8>)>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT revision,ciphertext FROM payment_gateway_configuration WHERE gateway='epay'",
        )
        .fetch_optional(&self.pool)
        .await?)
    }
    pub async fn save_payment_gateway_configuration(
        &self,
        expected_revision: i64,
        ciphertext: &[u8],
        actor: Option<Uuid>,
        preserves_pending_orders: bool,
    ) -> Result<i64, StoreError> {
        let mut tx = self.begin_tx().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(716553)")
            .execute(&mut *tx)
            .await?;
        let current: Option<i64> = sqlx::query_scalar(
            "SELECT revision FROM payment_gateway_configuration WHERE gateway='epay' FOR UPDATE",
        )
        .fetch_optional(&mut *tx)
        .await?;
        if current.unwrap_or(0) != expected_revision {
            return Err(StoreError::Conflict);
        }
        let pending: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM customer_topup_orders o WHERE aggregator='epay' AND NOT EXISTS(SELECT 1 FROM customer_topup_settlements s WHERE s.order_id=o.id) AND NOT EXISTS(SELECT 1 FROM customer_topup_closures c WHERE c.order_id=o.id))").fetch_one(&mut *tx).await?;
        if pending && !preserves_pending_orders {
            return Err(StoreError::Unresolved);
        }
        let revision = expected_revision
            .checked_add(1)
            .ok_or(StoreError::Conflict)?;
        sqlx::query("INSERT INTO payment_gateway_configuration(gateway,revision,ciphertext) VALUES('epay',$1,$2) ON CONFLICT(gateway) DO UPDATE SET revision=EXCLUDED.revision,ciphertext=EXCLUDED.ciphertext,updated_at=now()").bind(revision).bind(ciphertext).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO payment_gateway_configuration_events(gateway,revision,actor_operator_id) VALUES('epay',$1,$2)").bind(revision).bind(actor).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(revision)
    }

    pub async fn provider_members(&self, provider: Uuid) -> Result<Vec<Value>, StoreError> {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL)",
        )
        .bind(provider)
        .fetch_one(&self.pool)
        .await?;
        if !exists {
            return Err(StoreError::Conflict);
        }
        Ok(sqlx::query_scalar("SELECT jsonb_build_object('operator_id',a.id,'name',a.name,'role',m.role,'active',m.active AND a.revoked_at IS NULL,'revoked',a.revoked_at IS NOT NULL) FROM provider_memberships m JOIN admin_operators a ON a.id=m.operator_id WHERE m.provider_id=$1 ORDER BY a.name,a.id")
            .bind(provider).fetch_all(&self.pool).await?)
    }

    pub async fn set_provider_member(
        &self,
        provider: Uuid,
        operator: Uuid,
        role: &str,
        active: bool,
    ) -> Result<(), StoreError> {
        self.set_provider_member_recorded(provider, operator, role, active, None)
            .await
    }

    pub async fn set_provider_member_audited(
        &self,
        provider: Uuid,
        operator: Uuid,
        role: &str,
        active: bool,
        actor: OperatorAuditActor,
    ) -> Result<(), StoreError> {
        self.set_provider_member_recorded(provider, operator, role, active, Some(actor))
            .await
    }

    async fn set_provider_member_recorded(
        &self,
        provider: Uuid,
        operator: Uuid,
        role: &str,
        active: bool,
        actor: Option<OperatorAuditActor>,
    ) -> Result<(), StoreError> {
        if !matches!(role, "manager" | "viewer") {
            return Err(StoreError::InvalidOperator);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let provider_label: String = sqlx::query_scalar(
            "SELECT name FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
        )
        .bind(provider)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        let affected_member_label: String = sqlx::query_scalar(
            "SELECT name FROM admin_operators WHERE id=$1 AND revoked_at IS NULL FOR SHARE",
        )
        .bind(operator)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        let before_role: Option<String> = sqlx::query_scalar("SELECT role FROM provider_memberships WHERE provider_id=$1 AND operator_id=$2 AND active")
            .bind(provider).bind(operator).fetch_optional(&mut *tx).await?;
        sqlx::query("INSERT INTO provider_memberships(provider_id,operator_id,role,active) VALUES($1,$2,$3,$4) ON CONFLICT(provider_id,operator_id) DO UPDATE SET role=EXCLUDED.role,active=EXCLUDED.active")
            .bind(provider).bind(operator).bind(role).bind(active).execute(&mut *tx).await?;
        let (actor_kind, actor_id) = actor.map_or(("unknown", None), |value| value.kind_and_id());
        sqlx::query(
            "INSERT INTO provider_audit_events(provider_id,action,resource_id,actor_kind,actor_operator_id,provider_label,affected_member_label,before_role,after_role) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)",
        )
        .bind(provider)
        .bind(format!(
            "membership_{}_{}",
            role,
            if active { "granted" } else { "revoked" }
        ))
        .bind(operator)
        .bind(actor_kind)
        .bind(actor_id)
        .bind(provider_label)
        .bind(affected_member_label)
        .bind(before_role)
        .bind(active.then_some(role))
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    pub async fn publish_provider_offer(
        &self,
        provider: Uuid,
        input: &ProviderOfferInput,
    ) -> Result<Uuid, StoreError> {
        self.publish_provider_offer_with_cache(provider, input, None)
            .await
    }

    /// Cached prices require explicit retention or removal on subsequent revisions.
    pub async fn publish_provider_offer_with_cache(
        &self,
        provider: Uuid,
        input: &ProviderOfferInput,
        cached_prompt_rate: Option<Option<&str>>,
    ) -> Result<Uuid, StoreError> {
        self.publish_provider_offer_with_categories(provider, input, cached_prompt_rate, None)
            .await
    }

    /// Category rates require explicit retention or removal on later revisions.
    pub async fn publish_provider_offer_with_categories(
        &self,
        provider: Uuid,
        input: &ProviderOfferInput,
        cached_prompt_rate: Option<Option<&str>>,
        reasoning_completion_rate: Option<Option<&str>>,
    ) -> Result<Uuid, StoreError> {
        self.publish_provider_offer_with_cache_write(
            provider,
            input,
            cached_prompt_rate,
            reasoning_completion_rate,
            None,
        )
        .await
    }

    pub async fn publish_provider_offer_with_cache_write(
        &self,
        provider: Uuid,
        input: &ProviderOfferInput,
        cached_prompt_rate: Option<Option<&str>>,
        reasoning_completion_rate: Option<Option<&str>>,
        cache_write_prompt_rate: Option<Option<&str>>,
    ) -> Result<Uuid, StoreError> {
        self.publish_provider_offer_schedule(
            provider,
            input,
            ProviderOfferSchedule {
                cached_prompt_rate,
                reasoning_completion_rate,
                cache_write_prompt_rate,
                context_tiers: None,
            },
        )
        .await
    }

    /// Publish one complete immutable Provider schedule. Existing tiers require
    /// an explicit replacement (or empty array), just like category rates.
    pub async fn publish_provider_offer_schedule(
        &self,
        provider: Uuid,
        input: &ProviderOfferInput,
        schedule: ProviderOfferSchedule<'_>,
    ) -> Result<Uuid, StoreError> {
        let ProviderOfferSchedule {
            cached_prompt_rate,
            reasoning_completion_rate,
            cache_write_prompt_rate,
            context_tiers,
        } = schedule;
        let mut tiers = context_tiers.unwrap_or_default().to_vec();
        crate::normalize_context_tiers(&mut tiers)?;
        let written = cache_write_prompt_rate
            .flatten()
            .map(crate::pricing::parse_token_rate)
            .transpose()?;
        let reasoning = reasoning_completion_rate
            .flatten()
            .map(crate::pricing::parse_token_rate)
            .transpose()?;
        let cached = cached_prompt_rate
            .flatten()
            .map(crate::pricing::parse_token_rate)
            .transpose()?;
        let prompt = crate::pricing::parse_token_rate(&input.prompt_rate)?;
        let completion = crate::pricing::parse_token_rate(&input.completion_rate)?;
        if input.currency.len() != 3 || !input.currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_route_write().await?;
        sqlx::query(
            "SELECT id FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
        )
        .bind(provider)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        let vendor: Uuid =
            sqlx::query_scalar("SELECT vendor_id FROM vendor_models WHERE alias=$1 FOR SHARE")
                .bind(&input.model_alias)
                .fetch_optional(&mut *tx)
                .await?
                .ok_or(StoreError::Conflict)?;
        // Serialize offer publication against configuration ownership changes.
        sqlx::query("SELECT id FROM vendors WHERE id=$1 FOR SHARE")
            .bind(vendor)
            .fetch_one(&mut *tx)
            .await?;
        let configured_owner: Option<Uuid> = sqlx::query_scalar(
            "SELECT provider_id FROM vendor_supplier_ownership WHERE vendor_id=$1",
        )
        .bind(vendor)
        .fetch_optional(&mut *tx)
        .await?;
        if configured_owner.is_some_and(|owner| owner != provider) {
            return Err(StoreError::Conflict);
        }
        #[derive(sqlx::FromRow)]
        struct CurrentOffer {
            id: Uuid,
            provider_id: Uuid,
            current_revision: Uuid,
            vendor_id: Uuid,
            cached_prompt_rate: Option<i64>,
            reasoning_completion_rate: Option<i64>,
            cache_write_prompt_rate: Option<i64>,
            context_tiers: Value,
        }
        let existing: Option<CurrentOffer> = sqlx::query_as("SELECT o.id,o.provider_id,o.current_revision,o.vendor_id,r.cached_prompt_rate,r.reasoning_completion_rate,r.cache_write_prompt_rate,r.context_tiers FROM provider_offers o JOIN provider_offer_revisions r ON r.id=o.current_revision WHERE o.model_alias=$1 FOR UPDATE OF o").bind(&input.model_alias).fetch_optional(&mut *tx).await?;
        let offer = match existing {
            Some(CurrentOffer {
                id,
                provider_id: owner,
                current_revision: revision,
                vendor_id: bound_vendor,
                cached_prompt_rate: prior_cached,
                reasoning_completion_rate: prior_reasoning,
                cache_write_prompt_rate: prior_written,
                context_tiers: prior_tiers,
            }) => {
                if (context_tiers.is_none()
                    && prior_tiers
                        .as_array()
                        .is_some_and(|tiers| !tiers.is_empty()))
                    || (prior_written.is_some() && cache_write_prompt_rate.is_none())
                    || (prior_reasoning.is_some() && reasoning_completion_rate.is_none())
                    || (prior_cached.is_some() && cached_prompt_rate.is_none())
                    || owner != provider
                    || input.expected_revision != Some(revision)
                    || bound_vendor != vendor
                {
                    return Err(StoreError::Conflict);
                }
                id
            }
            None => {
                if input.expected_revision.is_some() {
                    return Err(StoreError::Conflict);
                }
                let id = Uuid::new_v4();
                sqlx::query("INSERT INTO provider_offers(id,provider_id,model_alias,vendor_id,active) VALUES($1,$2,$3,$4,FALSE)").bind(id).bind(provider).bind(&input.model_alias).bind(vendor).execute(&mut *tx).await?;
                id
            }
        };
        let revision = Uuid::new_v4();
        sqlx::query("INSERT INTO provider_offer_revisions(id,offer_id,currency,prompt_rate,completion_rate,cached_prompt_rate,reasoning_completion_rate,cache_write_prompt_rate,context_tiers) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)").bind(revision).bind(offer).bind(&input.currency).bind(prompt).bind(completion).bind(cached).bind(reasoning).bind(written).bind(sqlx::types::Json(&tiers)).execute(&mut *tx).await?;
        sqlx::query("UPDATE provider_offers SET current_revision=$2,active=FALSE,current_qualification_review=NULL WHERE id=$1")
            .bind(offer)
            .bind(revision)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO provider_audit_events(provider_id,action,resource_id) VALUES($1,'offer_priced',$2)").bind(provider).bind(revision).execute(&mut *tx).await?;
        self.commit_route_write(tx).await?;
        Ok(revision)
    }

    /// Publish a new offer rate revision and atomically authorize and activate it
    /// in a single serialized transaction. Requires an enabled commercial route
    /// with a stored credential owned by the Provider.
    pub async fn publish_and_activate_provider_offer_schedule(
        &self,
        provider: Uuid,
        input: &ProviderOfferInput,
        schedule: ProviderOfferSchedule<'_>,
        actor: OperatorAuditActor,
    ) -> Result<(Uuid, Uuid, Uuid), StoreError> {
        let ProviderOfferSchedule {
            cached_prompt_rate,
            reasoning_completion_rate,
            cache_write_prompt_rate,
            context_tiers,
        } = schedule;
        let mut tiers = context_tiers.unwrap_or_default().to_vec();
        crate::normalize_context_tiers(&mut tiers)?;
        let written = cache_write_prompt_rate
            .flatten()
            .map(crate::pricing::parse_token_rate)
            .transpose()?;
        let reasoning = reasoning_completion_rate
            .flatten()
            .map(crate::pricing::parse_token_rate)
            .transpose()?;
        let cached = cached_prompt_rate
            .flatten()
            .map(crate::pricing::parse_token_rate)
            .transpose()?;
        let prompt = crate::pricing::parse_token_rate(&input.prompt_rate)?;
        let completion = crate::pricing::parse_token_rate(&input.completion_rate)?;
        if input.currency.len() != 3 || !input.currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_route_write().await?;
        let (actor_kind, operator) = actor.kind_and_id();
        if let Some(operator) = operator {
            let authorized = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM admin_operators WHERE id=$1 AND platform_admin AND revoked_at IS NULL FOR SHARE)",
            )
            .bind(operator)
            .fetch_one(&mut *tx)
            .await?;
            if !authorized {
                return Err(StoreError::Unauthorized);
            }
        }
        sqlx::query(
            "SELECT id FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
        )
        .bind(provider)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        let vendor: Uuid = sqlx::query_scalar(
            "SELECT m.vendor_id \
             FROM vendor_models m \
             JOIN vendors v ON v.id=m.vendor_id \
             JOIN vendor_supplier_ownership own ON own.vendor_id=v.id AND own.provider_id=$1 \
             WHERE m.alias=$2 \
               AND m.enabled \
               AND v.enabled \
               AND v.credential_ciphertext IS NOT NULL \
               AND octet_length(v.credential_ciphertext) > 0 \
               AND NOT EXISTS(SELECT 1 FROM personal_vendor_ownership personal WHERE personal.vendor_id=v.id) \
             FOR SHARE OF m, v",
        )
        .bind(provider)
        .bind(&input.model_alias)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        #[derive(sqlx::FromRow)]
        struct CurrentOffer {
            id: Uuid,
            provider_id: Uuid,
            current_revision: Uuid,
            vendor_id: Uuid,
            cached_prompt_rate: Option<i64>,
            reasoning_completion_rate: Option<i64>,
            cache_write_prompt_rate: Option<i64>,
            context_tiers: Value,
        }
        let existing: Option<CurrentOffer> = sqlx::query_as(
            "SELECT o.id,o.provider_id,o.current_revision,o.vendor_id,r.cached_prompt_rate,r.reasoning_completion_rate,r.cache_write_prompt_rate,r.context_tiers \
             FROM provider_offers o \
             JOIN provider_offer_revisions r ON r.id=o.current_revision \
             WHERE o.model_alias=$1 FOR UPDATE OF o",
        )
        .bind(&input.model_alias)
        .fetch_optional(&mut *tx)
        .await?;
        let offer = match existing {
            Some(CurrentOffer {
                id,
                provider_id: owner,
                current_revision: revision,
                vendor_id: bound_vendor,
                cached_prompt_rate: prior_cached,
                reasoning_completion_rate: prior_reasoning,
                cache_write_prompt_rate: prior_written,
                context_tiers: prior_tiers,
            }) => {
                if (context_tiers.is_none()
                    && prior_tiers
                        .as_array()
                        .is_some_and(|tiers| !tiers.is_empty()))
                    || (prior_written.is_some() && cache_write_prompt_rate.is_none())
                    || (prior_reasoning.is_some() && reasoning_completion_rate.is_none())
                    || (prior_cached.is_some() && cached_prompt_rate.is_none())
                    || owner != provider
                    || input.expected_revision != Some(revision)
                    || bound_vendor != vendor
                {
                    return Err(StoreError::Conflict);
                }
                id
            }
            None => {
                if input.expected_revision.is_some() {
                    return Err(StoreError::Conflict);
                }
                let id = Uuid::new_v4();
                sqlx::query(
                    "INSERT INTO provider_offers(id,provider_id,model_alias,vendor_id,active) VALUES($1,$2,$3,$4,FALSE)",
                )
                .bind(id)
                .bind(provider)
                .bind(&input.model_alias)
                .bind(vendor)
                .execute(&mut *tx)
                .await?;
                id
            }
        };
        let revision = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO provider_offer_revisions(id,offer_id,currency,prompt_rate,completion_rate,cached_prompt_rate,reasoning_completion_rate,cache_write_prompt_rate,context_tiers) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)",
        )
        .bind(revision)
        .bind(offer)
        .bind(&input.currency)
        .bind(prompt)
        .bind(completion)
        .bind(cached)
        .bind(reasoning)
        .bind(written)
        .bind(sqlx::types::Json(&tiers))
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE provider_offers SET current_revision=$2,active=FALSE,current_qualification_review=NULL,current_authorization=NULL WHERE id=$1",
        )
        .bind(offer)
        .bind(revision)
        .execute(&mut *tx)
        .await?;
        let media_binding_ok: bool =
            sqlx::query_scalar("SELECT niu_media_offer_binding_current($1,$2,$3)")
                .bind(provider)
                .bind(offer)
                .bind(revision)
                .fetch_one(&mut *tx)
                .await?;
        if !media_binding_ok {
            return Err(StoreError::Conflict);
        }
        let authorization = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO provider_offer_authorizations(id,provider_id,offer_id,rate_revision,actor_kind,actor_operator_id) VALUES($1,$2,$3,$4,$5,$6)",
        )
        .bind(authorization)
        .bind(provider)
        .bind(offer)
        .bind(revision)
        .bind(actor_kind)
        .bind(operator)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO provider_audit_events(provider_id,actor_kind,actor_operator_id,action,resource_id) VALUES($1,$2,$3,'offer_priced',$4)",
        )
        .bind(provider)
        .bind(actor_kind)
        .bind(operator)
        .bind(revision)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO provider_audit_events(provider_id,actor_kind,actor_operator_id,action,resource_id) VALUES($1,$2,$3,'offer_authorized',$4)",
        )
        .bind(provider)
        .bind(actor_kind)
        .bind(operator)
        .bind(authorization)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE provider_offers SET current_qualification_review=NULL,current_authorization=$3 WHERE provider_id=$1 AND id=$2",
        )
        .bind(provider)
        .bind(offer)
        .bind(authorization)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE provider_offers SET active=TRUE WHERE provider_id=$1 AND id=$2")
            .bind(provider)
            .bind(offer)
            .execute(&mut *tx)
            .await?;
        self.commit_route_write(tx).await?;
        Ok((offer, revision, authorization))
    }

    /// Record an authorization without activating it; retained for migration
    /// tests. Product enablement must use the atomic method below.
    pub async fn record_provider_offer_authorization(
        &self,
        provider: Uuid,
        offer: Uuid,
        expected_revision: Uuid,
        actor: OperatorAuditActor,
    ) -> Result<Uuid, StoreError> {
        self.authorize_provider_offer(provider, offer, expected_revision, actor, false)
            .await
    }

    /// Authorize and enable the exact rate revision in one serialized write.
    pub async fn enable_authorized_provider_offer(
        &self,
        provider: Uuid,
        offer: Uuid,
        expected_revision: Uuid,
        actor: OperatorAuditActor,
    ) -> Result<Uuid, StoreError> {
        self.authorize_provider_offer(provider, offer, expected_revision, actor, true)
            .await
    }

    async fn authorize_provider_offer(
        &self,
        provider: Uuid,
        offer: Uuid,
        expected_revision: Uuid,
        actor: OperatorAuditActor,
        enable: bool,
    ) -> Result<Uuid, StoreError> {
        let mut tx = self.begin_route_write().await?;
        let (actor_kind, operator) = actor.kind_and_id();
        if let Some(operator) = operator {
            let authorized = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM admin_operators WHERE id=$1 AND platform_admin AND revoked_at IS NULL FOR SHARE)")
                .bind(operator).fetch_one(&mut *tx).await?;
            if !authorized {
                return Err(StoreError::Unauthorized);
            }
        }
        if enable {
            // A lost response can be retried without creating a second record.
            let current: Option<Uuid> = sqlx::query_scalar("SELECT current_authorization FROM provider_offers WHERE provider_id=$1 AND id=$2 AND current_revision=$3 AND active AND current_authorization IS NOT NULL AND niu_offer_qualification_current(provider_id,id,current_revision) FOR UPDATE")
                .bind(provider).bind(offer).bind(expected_revision)
                .fetch_optional(&mut *tx).await?.flatten();
            if let Some(current) = current {
                self.commit_route_write(tx).await?;
                return Ok(current);
            }
        }
        // The same writer lock serializes this check against route changes and
        // rate publication. A matching credential is configuration, not proof
        // that the upstream accepts requests.
        let ready = sqlx::query_scalar::<_, bool>("SELECT NOT o.active AND o.current_revision=$3 AND m.enabled AND niu_model_has_enabled_vendor(m.alias) AND EXISTS(SELECT 1 FROM vendor_supplier_ownership own WHERE own.vendor_id=v.id AND own.provider_id=$1) AND NOT EXISTS(SELECT 1 FROM personal_vendor_ownership personal WHERE personal.vendor_id=v.id) AND niu_media_offer_binding_current($1,$2,$3) FROM provider_offers o JOIN provider_businesses p ON p.id=o.provider_id JOIN vendor_models m ON m.alias=o.model_alias AND m.vendor_id=o.vendor_id JOIN vendors v ON v.id=o.vendor_id WHERE o.provider_id=$1 AND o.id=$2 AND p.deleted_at IS NULL FOR UPDATE OF o FOR SHARE OF p,m,v")
            .bind(provider).bind(offer).bind(expected_revision)
            .fetch_optional(&mut *tx).await?.unwrap_or(false);
        if !ready {
            return Err(StoreError::Conflict);
        }
        let authorization = Uuid::new_v4();
        sqlx::query("INSERT INTO provider_offer_authorizations(id,provider_id,offer_id,rate_revision,actor_kind,actor_operator_id) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(authorization).bind(provider).bind(offer).bind(expected_revision)
            .bind(actor_kind).bind(operator).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO provider_audit_events(provider_id,actor_kind,actor_operator_id,action,resource_id) VALUES($1,$2,$3,'offer_authorized',$4)")
            .bind(provider).bind(actor_kind).bind(operator).bind(authorization).execute(&mut *tx).await?;
        if enable {
            // The activation trigger reads the current stored pointer, so bind
            // first and activate second within the same transaction.
            sqlx::query("UPDATE provider_offers SET current_qualification_review=NULL,current_authorization=$3 WHERE provider_id=$1 AND id=$2")
                .bind(provider).bind(offer).bind(authorization).execute(&mut *tx).await?;
            sqlx::query("UPDATE provider_offers SET active=TRUE WHERE provider_id=$1 AND id=$2")
                .bind(provider)
                .bind(offer)
                .execute(&mut *tx)
                .await
                .map_err(map_qualification_write_error)?;
            sqlx::query("INSERT INTO provider_audit_events(provider_id,actor_kind,actor_operator_id,action,resource_id) VALUES($1,$2,$3,'offer_resumed',$4)")
                .bind(provider).bind(actor_kind).bind(operator).bind(offer).execute(&mut *tx).await?;
        }
        self.commit_route_write(tx).await?;
        Ok(authorization)
    }

    /// Revoke a recorded authorization without changing legacy qualification.
    /// Repeating the same revocation is safe and does not create another audit.
    pub async fn revoke_provider_offer_authorization(
        &self,
        provider: Uuid,
        offer: Uuid,
        authorization: Uuid,
        actor: OperatorAuditActor,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_route_write().await?;
        let (actor_kind, operator) = actor.kind_and_id();
        if let Some(operator) = operator {
            let authorized = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM admin_operators WHERE id=$1 AND platform_admin AND revoked_at IS NULL FOR SHARE)")
                .bind(operator).fetch_one(&mut *tx).await?;
            if !authorized {
                return Err(StoreError::Unauthorized);
            }
        }
        let exists = sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM provider_offer_authorizations WHERE id=$1 AND provider_id=$2 AND offer_id=$3 FOR SHARE)")
            .bind(authorization).bind(provider).bind(offer).fetch_one(&mut *tx).await?;
        if !exists {
            return Err(StoreError::Conflict);
        }
        let inserted = sqlx::query("INSERT INTO provider_offer_authorization_revocations(id,provider_id,offer_id,authorization_id,actor_kind,actor_operator_id) VALUES($1,$2,$3,$4,$5,$6) ON CONFLICT(authorization_id) DO NOTHING")
            .bind(Uuid::new_v4()).bind(provider).bind(offer).bind(authorization)
            .bind(actor_kind).bind(operator).execute(&mut *tx).await?.rows_affected();
        sqlx::query("UPDATE provider_offers SET active=FALSE,current_authorization=NULL WHERE provider_id=$1 AND id=$2 AND current_authorization=$3")
            .bind(provider).bind(offer).bind(authorization).execute(&mut *tx).await?;
        if inserted != 0 {
            sqlx::query("INSERT INTO provider_audit_events(provider_id,actor_kind,actor_operator_id,action,resource_id) VALUES($1,$2,$3,'offer_authorization_revoked',$4)")
                .bind(provider).bind(actor_kind).bind(operator).bind(authorization).execute(&mut *tx).await?;
        }
        self.commit_route_write(tx).await?;
        Ok(())
    }

    pub async fn set_provider_offer_active(
        &self,
        provider: Uuid,
        offer: Uuid,
        operator: Uuid,
        active: bool,
    ) -> Result<(), StoreError> {
        self.set_provider_offer_active_recorded(
            provider,
            offer,
            OperatorAuditActor::Operator(operator),
            active,
            false,
        )
        .await
    }

    pub async fn set_provider_offer_active_audited(
        &self,
        provider: Uuid,
        offer: Uuid,
        actor: OperatorAuditActor,
        active: bool,
    ) -> Result<(), StoreError> {
        self.set_provider_offer_active_recorded(provider, offer, actor, active, true)
            .await
    }

    async fn set_provider_offer_active_recorded(
        &self,
        provider: Uuid,
        offer: Uuid,
        actor: OperatorAuditActor,
        active: bool,
        administration: bool,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_route_write().await?;
        let (actor_kind, operator) = actor.kind_and_id();
        if let Some(operator) = operator {
            let authorized = if administration {
                sqlx::query("SELECT id FROM admin_operators WHERE id=$1 AND platform_admin AND revoked_at IS NULL FOR SHARE").bind(operator).fetch_optional(&mut *tx).await?.is_some()
            } else {
                sqlx::query("SELECT provider_id FROM provider_memberships WHERE provider_id=$1 AND operator_id=$2 AND active AND role='manager' FOR SHARE").bind(provider).bind(operator).fetch_optional(&mut *tx).await?.is_some()
            };
            if !authorized {
                return Err(StoreError::Unauthorized);
            }
        }
        if active
            && !sqlx::query_scalar::<_, bool>(
                "SELECT niu_offer_qualification_current(provider_id,id,current_revision) FROM provider_offers WHERE provider_id=$1 AND id=$2 FOR SHARE",
            )
            .bind(provider)
            .bind(offer)
            .fetch_optional(&mut *tx)
            .await?
            .unwrap_or(false)
        {
            return Err(StoreError::AccountUnavailable);
        }
        let changed =
            sqlx::query("UPDATE provider_offers SET active=$3 WHERE provider_id=$1 AND id=$2")
                .bind(provider)
                .bind(offer)
                .bind(active)
                .execute(&mut *tx)
                .await
                .map_err(map_qualification_write_error)?
                .rows_affected();
        if changed != 1 {
            return Err(StoreError::Conflict);
        }
        sqlx::query("INSERT INTO provider_audit_events(provider_id,actor_kind,actor_operator_id,action,resource_id) VALUES($1,$2,$3,$4,$5)").bind(provider).bind(actor_kind).bind(operator).bind(if active {"offer_resumed"} else {"offer_paused"}).bind(offer).execute(&mut *tx).await?;
        self.commit_route_write(tx).await?;
        Ok(())
    }

    /// Read an immutable agreed rate by its full Provider/offer/revision identity.
    pub async fn provider_offer_revision(
        &self,
        provider: Uuid,
        offer: Uuid,
        revision: Uuid,
    ) -> Result<Option<Value>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'revision',r.id,'model_alias',o.model_alias,'rate_kind',r.rate_kind,
                'currency',r.currency,'prompt_rate',r.prompt_rate::text,
                'completion_rate',r.completion_rate::text,
                'cached_prompt_rate',r.cached_prompt_rate::text,'reasoning_completion_rate',r.reasoning_completion_rate::text,'cache_write_prompt_rate',r.cache_write_prompt_rate::text,'context_tiers',r.context_tiers,'created_at',r.created_at)
             FROM provider_offer_revisions r
             JOIN provider_offers o ON o.id=r.offer_id
             WHERE o.provider_id=$1 AND o.id=$2 AND r.id=$3",
        )
        .bind(provider)
        .bind(offer)
        .bind(revision)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Snapshot the agreed rate before dispatch. Route changes cannot assign another vendor's work.
    pub async fn bind_provider_offer(
        &self,
        scope: TenantScope,
        attempt: Uuid,
        alias: &str,
        upstream: &str,
        endpoint: Option<&str>,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_tx().await?;
        Self::bind_provider_offer_in_tx(&mut tx, scope, attempt, alias, upstream, endpoint).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    pub(crate) async fn bind_provider_offer_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        attempt: Uuid,
        alias: &str,
        upstream: &str,
        endpoint: Option<&str>,
    ) -> Result<(), StoreError> {
        Self::bind_provider_offer_fast_in_tx(
            tx, scope, attempt, alias, upstream, endpoint, false, true, false,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn bind_provider_offer_fast_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        attempt: Uuid,
        alias: &str,
        upstream: &str,
        endpoint: Option<&str>,
        attempt_just_inserted: bool,
        validate_published: bool,
        require_selling_price: bool,
    ) -> Result<(), StoreError> {
        if attempt_just_inserted {
            let (selling_price_bound, has_offer, inserted): (bool, bool, bool) = sqlx::query_as(
                "WITH sp AS MATERIALIZED (\
                    SELECT (NOT $5::boolean) \
                        OR EXISTS(SELECT 1 FROM customer_attempt_tariffs WHERE attempt_id = $2) \
                        OR EXISTS(SELECT 1 FROM customer_unit_attempt_tariffs WHERE attempt_id = $2) \
                        AS bound\
                 ), locked_offer AS MATERIALIZED (\
                    SELECT o.id, o.provider_id, o.current_revision, o.active, o.vendor_id, \
                           m.vendor_id AS route_vendor, m.upstream_model, v.api_base, \
                           m.enabled AS model_enabled, \
                           niu_model_has_enabled_vendor(m.alias) AS vendor_enabled, \
                           niu_offer_qualification_current(o.provider_id, o.id, o.current_revision) AS qualified \
                    FROM sp \
                    JOIN provider_offers o ON o.model_alias = $1 \
                    JOIN vendor_models m ON m.alias = o.model_alias \
                    JOIN vendors v ON v.id = m.vendor_id \
                    WHERE sp.bound \
                    FOR SHARE OF o, m, v\
                 ), ins AS (\
                    INSERT INTO provider_attempt_offers(attempt_id, provider_id, offer_id, revision_id) \
                    SELECT $2, o.provider_id, o.id, o.current_revision \
                    FROM locked_offer o \
                    WHERE o.model_enabled \
                      AND o.vendor_enabled \
                      AND o.active \
                      AND o.qualified \
                      AND o.current_revision IS NOT NULL \
                      AND o.vendor_id = o.route_vendor \
                      AND o.upstream_model = $3 \
                      AND $4::text IS NOT NULL \
                      AND rtrim(o.api_base, '/') = rtrim($4, '/') \
                    RETURNING 1\
                 ) \
                 SELECT (SELECT bound FROM sp), \
                        EXISTS(SELECT 1 FROM locked_offer), \
                        EXISTS(SELECT 1 FROM ins)",
            )
            .bind(alias)
            .bind(attempt)
            .bind(upstream)
            .bind(endpoint)
            .bind(require_selling_price)
            .fetch_one(&mut **tx)
            .await?;
            if require_selling_price && !selling_price_bound {
                return Err(StoreError::ProcurementUnavailable);
            }
            if has_offer && !inserted {
                return Err(StoreError::AccountUnavailable);
            }
            if validate_published {
                Self::validate_published_offer_binding(tx, attempt, alias).await?;
            }
            return Ok(());
        }
        let offer = sqlx::query("SELECT o.id,o.provider_id,o.current_revision,o.active,o.vendor_id,m.vendor_id AS route_vendor,m.upstream_model,v.api_base,m.enabled AS model_enabled,niu_model_has_enabled_vendor(m.alias) AS vendor_enabled,niu_offer_qualification_current(o.provider_id,o.id,o.current_revision) AS qualified FROM provider_offers o JOIN vendor_models m ON m.alias=o.model_alias JOIN vendors v ON v.id=m.vendor_id WHERE o.model_alias=$1 FOR SHARE OF o,m,v")
            .bind(alias)
            .fetch_optional(&mut **tx)
            .await?;
        if let Some(row) = offer {
            if !row.get::<bool, _>("model_enabled")
                || !row.get::<bool, _>("vendor_enabled")
                || !row.get::<bool, _>("active")
                || !row.get::<bool, _>("qualified")
                || row.get::<Uuid, _>("vendor_id") != row.get::<Uuid, _>("route_vendor")
                || row.get::<String, _>("upstream_model") != upstream
                || endpoint.map(|value| value.trim_end_matches('/'))
                    != Some(row.get::<String, _>("api_base").trim_end_matches('/'))
            {
                return Err(StoreError::AccountUnavailable);
            }
            sqlx::query("SELECT id FROM attempts WHERE id=$1 AND organization_id=$2 AND project_id=$3 AND execution='not_sent' FOR UPDATE")
                .bind(attempt)
                .bind(scope.organization_id)
                .bind(scope.project_id)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or(StoreError::Conflict)?;
            sqlx::query("INSERT INTO provider_attempt_offers(attempt_id,provider_id,offer_id,revision_id) VALUES($1,$2,$3,$4)")
                .bind(attempt)
                .bind(row.get::<Uuid, _>("provider_id"))
                .bind(row.get::<Uuid, _>("id"))
                .bind(row.get::<Uuid, _>("current_revision"))
                .execute(&mut **tx)
                .await?;
        }
        if validate_published {
            Self::validate_published_offer_binding(tx, attempt, alias).await?;
        }
        Ok(())
    }

    /// Idempotent accrual only from confirmed execution and complete trusted usage.
    pub async fn accrue_provider_earning(&self, attempt: Uuid) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        Self::accrue_provider_earning_in_tx(&mut tx, attempt).await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    pub(crate) async fn accrue_provider_earning_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        attempt: Uuid,
    ) -> Result<(), StoreError> {
        let row=sqlx::query("SELECT b.provider_id,b.revision_id,r.currency,r.prompt_rate,r.completion_rate,r.cached_prompt_rate,r.reasoning_completion_rate,r.cache_write_prompt_rate,r.context_tiers,a.prompt_tokens,a.completion_tokens,d.cached_input_tokens,d.reasoning_output_tokens,d.cache_write_input_tokens FROM provider_attempt_offers b JOIN attempts a ON a.id=b.attempt_id LEFT JOIN request_token_categories d ON d.attempt_id=a.id JOIN provider_offer_revisions r ON r.id=b.revision_id WHERE a.id=$1 AND r.rate_kind='text' AND a.execution='confirmed_completed' AND a.usage_confidence='provider_reported'")
            .bind(attempt).fetch_optional(&mut **tx).await?;
        if let Some(row) = row {
            let prompt: i64 = row.get("prompt_tokens");
            let completion: i64 = row.get("completion_tokens");
            let tiers: Vec<crate::ContextPriceTier> =
                serde_json::from_value(row.get("context_tiers"))
                    .map_err(|_| StoreError::InvalidPrice)?;
            let selected = crate::select_context_tier(&tiers, prompt)?;
            let selected_threshold = selected.map(|tier| tier.minimum_input_tokens);
            let rates = selected.map_or(
                TokenRates {
                    prompt: row.get("prompt_rate"),
                    completion: row.get("completion_rate"),
                },
                |tier| tier.ordinary,
            );
            let cached = match selected.map_or_else(
                || row.get::<Option<i64>, _>("cached_prompt_rate"),
                |tier| tier.cached_prompt,
            ) {
                Some(rate) => Some((
                    row.get::<Option<i64>, _>("cached_input_tokens")
                        .ok_or(StoreError::Unresolved)?,
                    rate,
                )),
                None => None,
            };
            let reasoning = match selected.map_or_else(
                || row.get::<Option<i64>, _>("reasoning_completion_rate"),
                |tier| tier.reasoning_completion,
            ) {
                Some(rate) => Some((
                    row.get::<Option<i64>, _>("reasoning_output_tokens")
                        .ok_or(StoreError::Unresolved)?,
                    rate,
                )),
                None => None,
            };
            let written = match selected.map_or_else(
                || row.get::<Option<i64>, _>("cache_write_prompt_rate"),
                |tier| tier.cache_write_prompt,
            ) {
                Some(rate) => Some((
                    row.get::<Option<i64>, _>("cache_write_input_tokens")
                        .ok_or(StoreError::Unresolved)?,
                    rate,
                )),
                None => None,
            };
            let amount =
                rates.charge_with_cache_write(prompt, completion, cached, written, reasoning)?;
            let written_tokens = written.map(|(quantity, _)| quantity);
            let cached_tokens = cached.map(|(quantity, _)| quantity);
            let reasoning_tokens = reasoning.map(|(quantity, _)| quantity);
            sqlx::query("INSERT INTO provider_earnings(attempt_id,provider_id,revision_id,currency,amount_nanos,prompt_tokens,completion_tokens,cached_prompt_tokens,reasoning_completion_tokens,cache_write_prompt_tokens,context_minimum_input_tokens) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) ON CONFLICT(attempt_id) DO NOTHING")
                .bind(attempt).bind(row.get::<Uuid,_>("provider_id")).bind(row.get::<Uuid,_>("revision_id")).bind(row.get::<String,_>("currency")).bind(amount).bind(prompt).bind(completion).bind(cached_tokens).bind(reasoning_tokens).bind(written_tokens).bind(selected_threshold).execute(&mut **tx).await?;
            return Ok(());
        }
        let media: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM supplier_media_attempt_pricing WHERE attempt_id=$1)",
        )
        .bind(attempt)
        .fetch_one(&mut **tx)
        .await?;
        if media {
            return Self::accrue_supplier_media_earning_in_tx(tx, attempt).await;
        }
        Ok(())
    }

    pub async fn recover_provider_earnings(
        &self,
        after: Option<Uuid>,
    ) -> Result<(Option<Uuid>, usize), StoreError> {
        Ok(self
            .recover_financial_stage(
                crate::financial_recovery::FinancialStage::SupplierEarning,
                Some(after),
            )
            .await?
            .unwrap_or((after, 0)))
    }

    /// Record payment of explicit earned entries, serialized per supplier and replay-safe.
    pub async fn record_provider_settlement(
        &self,
        provider: Uuid,
        key: Uuid,
        reference: &str,
        attempts: &[Uuid],
    ) -> Result<Uuid, StoreError> {
        Ok(self
            .record_provider_settlement_selection(
                provider,
                key,
                reference,
                ProviderSettlementSelection::Attempts(attempts.to_vec()),
            )
            .await?
            .id)
    }

    /// Record a payout for every unpaid earning in one currency through an
    /// inclusive cutoff. The server selects and sums the entries atomically;
    /// callers never need to submit request-level identifiers.
    pub async fn record_provider_period_settlement(
        &self,
        provider: Uuid,
        key: Uuid,
        reference: &str,
        currency: &str,
        from_ms: Option<i64>,
        cutoff_ms: i64,
    ) -> Result<ProviderSettlementResult, StoreError> {
        self.record_provider_settlement_selection(
            provider,
            key,
            reference,
            ProviderSettlementSelection::Period {
                currency: currency.to_owned(),
                from_ms,
                cutoff_ms,
            },
        )
        .await
    }

    /// Read-only preview of a period settlement. Returns `None` when the
    /// Provider does not exist or has been deleted.
    pub async fn preview_provider_period_settlement(
        &self,
        provider: Uuid,
        currency: &str,
        from_ms: Option<i64>,
        cutoff_ms: i64,
    ) -> Result<Option<ProviderSettlementPreview>, StoreError> {
        if !valid_settlement_period(currency, from_ms, cutoff_ms) {
            return Err(StoreError::InvalidProviderSettlement);
        }
        let mut tx = self.begin_bounded_financial_snapshot().await?;
        let exists: Option<i32> = sqlx::query_scalar(
            "SELECT 1 FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL",
        )
        .bind(provider)
        .fetch_optional(&mut *tx)
        .await?;
        if exists.is_none() {
            return Ok(None);
        }
        let (entry_count, amount_nanos): (i64, String) = sqlx::query_as(
            "SELECT COUNT(*),COALESCE(SUM(e.amount_nanos),0)::text \
             FROM provider_earnings e \
             WHERE e.provider_id=$1 AND e.currency=$2 AND e.amount_nanos>0 \
               AND e.created_at <= to_timestamp($4::bigint / 1000.0) \
               AND ($3::bigint IS NULL OR e.created_at >= to_timestamp($3::bigint / 1000.0)) \
               AND NOT EXISTS(SELECT 1 FROM provider_settlement_entries s WHERE s.attempt_id=e.attempt_id) \
               AND NOT EXISTS(SELECT 1 FROM provider_cost_reconciliations pcr WHERE pcr.attempt_id=e.attempt_id AND pcr.status='pending_reconciliation')",
        )
        .bind(provider)
        .bind(currency)
        .bind(from_ms)
        .bind(cutoff_ms)
        .fetch_one(&mut *tx)
        .await?;
        let amount = amount_nanos
            .parse::<i64>()
            .map_err(|_| StoreError::ProviderSettlementOverflow)?;
        let (remaining_unpaid_nanos, remaining_entry_count) =
            unpaid_provider_totals_outside_period(&mut tx, provider, currency, from_ms, cutoff_ms)
                .await?;
        crate::commit_tx(tx).await?;
        Ok(Some(ProviderSettlementPreview {
            currency: currency.to_owned(),
            from_ms,
            cutoff_ms,
            entry_count,
            amount_nanos: amount.to_string(),
            remaining_unpaid_nanos,
            remaining_entry_count,
        }))
    }

    async fn record_provider_settlement_selection(
        &self,
        provider: Uuid,
        key: Uuid,
        reference: &str,
        selection: ProviderSettlementSelection,
    ) -> Result<ProviderSettlementResult, StoreError> {
        if !valid_text(reference, 200) {
            return Err(StoreError::InvalidPrice);
        }
        let selection = match selection {
            ProviderSettlementSelection::Attempts(mut attempts) => {
                if attempts.is_empty() || attempts.len() > 1000 {
                    return Err(StoreError::InvalidPrice);
                }
                let submitted = attempts.len();
                attempts.sort();
                attempts.dedup();
                if attempts.len() != submitted {
                    return Err(StoreError::InvalidPrice);
                }
                ProviderSettlementSelection::Attempts(attempts)
            }
            ProviderSettlementSelection::Period {
                currency,
                from_ms,
                cutoff_ms,
            } => {
                if !valid_settlement_period(&currency, from_ms, cutoff_ms) {
                    return Err(StoreError::InvalidProviderSettlement);
                }
                ProviderSettlementSelection::Period {
                    currency,
                    from_ms,
                    cutoff_ms,
                }
            }
        };
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "SELECT id FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL FOR UPDATE",
        )
        .bind(provider)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        if let Some((id, prior_reference, prior_currency, prior_amount, prior_from, prior_cutoff)) =
            sqlx::query_as::<_, (Uuid, String, String, i64, Option<i64>, Option<i64>)>(
                "SELECT id,payment_reference,currency,amount_nanos,period_start_ms,cutoff_ms \
                 FROM provider_settlements WHERE provider_id=$1 AND idempotency_key=$2",
            )
            .bind(provider)
            .bind(key)
            .fetch_optional(&mut *tx)
            .await?
        {
            let entries: Vec<Uuid> = sqlx::query_scalar(
                "SELECT attempt_id FROM provider_settlement_entries WHERE settlement_id=$1 ORDER BY attempt_id",
            )
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
            let matches = match &selection {
                ProviderSettlementSelection::Attempts(sorted) => {
                    prior_reference.as_str() == reference
                        && prior_from.is_none()
                        && prior_cutoff.is_none()
                        && entries.as_slice() == sorted.as_slice()
                }
                ProviderSettlementSelection::Period {
                    currency,
                    from_ms,
                    cutoff_ms,
                } => {
                    prior_reference.as_str() == reference
                        && prior_currency.as_str() == currency.as_str()
                        && prior_from == *from_ms
                        && prior_cutoff == Some(*cutoff_ms)
                }
            };
            if !matches {
                return Err(StoreError::Conflict);
            }
            let (remaining_unpaid_nanos, remaining_entry_count) =
                unpaid_provider_totals(&mut tx, provider, &prior_currency).await?;
            let entry_count = settlement_entry_count(entries.len())?;
            crate::commit_tx(tx).await?;
            return Ok(ProviderSettlementResult {
                id,
                currency: prior_currency,
                amount_nanos: prior_amount.to_string(),
                entry_count,
                remaining_unpaid_nanos,
                remaining_entry_count,
            });
        }
        let expected_attempts = match &selection {
            ProviderSettlementSelection::Attempts(sorted) => Some(sorted.len()),
            ProviderSettlementSelection::Period { .. } => None,
        };
        let rows: Vec<(Uuid, String, i64)> = match &selection {
            ProviderSettlementSelection::Attempts(sorted) => {
                sqlx::query_as(
                    "SELECT e.attempt_id,e.currency,e.amount_nanos FROM provider_earnings e \
                     WHERE e.provider_id=$1 AND e.attempt_id=ANY($2) \
                       AND NOT EXISTS(SELECT 1 FROM provider_settlement_entries s WHERE s.attempt_id=e.attempt_id) \
                       AND NOT EXISTS(SELECT 1 FROM provider_cost_reconciliations pcr WHERE pcr.attempt_id=e.attempt_id AND pcr.status='pending_reconciliation')",
                )
                .bind(provider)
                .bind(sorted)
                .fetch_all(&mut *tx)
                .await?
            }
            ProviderSettlementSelection::Period {
                currency,
                from_ms,
                cutoff_ms,
            } => {
                sqlx::query_as(
                    "SELECT e.attempt_id,e.currency,e.amount_nanos FROM provider_earnings e \
                     WHERE e.provider_id=$1 AND e.currency=$2 AND e.amount_nanos>0 \
                       AND e.created_at <= to_timestamp($4::bigint / 1000.0) \
                       AND ($3::bigint IS NULL OR e.created_at >= to_timestamp($3::bigint / 1000.0)) \
                       AND NOT EXISTS(SELECT 1 FROM provider_settlement_entries s WHERE s.attempt_id=e.attempt_id) \
                       AND NOT EXISTS(SELECT 1 FROM provider_cost_reconciliations pcr WHERE pcr.attempt_id=e.attempt_id AND pcr.status='pending_reconciliation') \
                     ORDER BY e.created_at,e.attempt_id",
                )
                .bind(provider)
                .bind(currency)
                .bind(from_ms)
                .bind(cutoff_ms)
                .fetch_all(&mut *tx)
                .await?
            }
        };
        if expected_attempts.is_some_and(|expected| rows.len() != expected) {
            return Err(StoreError::Conflict);
        }
        if rows.is_empty() {
            return Err(StoreError::NoProviderSettlementEarnings);
        }
        let currency = match &selection {
            ProviderSettlementSelection::Attempts(_) => rows
                .first()
                .map(|row| row.1.clone())
                .ok_or(StoreError::Conflict)?,
            ProviderSettlementSelection::Period { currency, .. } => currency.clone(),
        };
        let mut sorted = Vec::with_capacity(rows.len());
        let mut amount = 0i64;
        for (attempt, row_currency, row_amount) in rows {
            if row_currency != currency {
                return Err(StoreError::InvalidPrice);
            }
            amount = amount
                .checked_add(row_amount)
                .ok_or(StoreError::AggregateOverflow)?;
            sorted.push(attempt);
        }
        if amount <= 0 {
            return Err(StoreError::NoProviderSettlementEarnings);
        }
        let duplicate:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM provider_settlements WHERE provider_id=$1 AND payment_reference=$2)").bind(provider).bind(reference).fetch_one(&mut *tx).await?;
        if duplicate {
            return Err(StoreError::Conflict);
        }
        let (period_start_ms, cutoff_ms) = match &selection {
            ProviderSettlementSelection::Attempts(_) => (None, None),
            ProviderSettlementSelection::Period {
                from_ms, cutoff_ms, ..
            } => (*from_ms, Some(*cutoff_ms)),
        };
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO provider_settlements(id,provider_id,currency,amount_nanos,payment_reference,idempotency_key,period_start_ms,cutoff_ms) VALUES($1,$2,$3,$4,$5,$6,$7,$8)").bind(id).bind(provider).bind(&currency).bind(amount).bind(reference).bind(key).bind(period_start_ms).bind(cutoff_ms).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO provider_settlement_entries(provider_id,settlement_id,attempt_id) SELECT $1,$2,unnest($3::uuid[])").bind(provider).bind(id).bind(&sorted).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO provider_audit_events(provider_id,action,resource_id) VALUES($1,'external_payment_recorded',$2)").bind(provider).bind(id).execute(&mut *tx).await?;
        let (remaining_unpaid_nanos, remaining_entry_count) =
            unpaid_provider_totals(&mut tx, provider, &currency).await?;
        let entry_count = settlement_entry_count(sorted.len())?;
        crate::commit_tx(tx).await?;
        Ok(ProviderSettlementResult {
            id,
            currency,
            amount_nanos: amount.to_string(),
            entry_count,
            remaining_unpaid_nanos,
            remaining_entry_count,
        })
    }

    pub async fn provider_dashboard(&self, provider: Uuid, days: i32) -> Result<Value, StoreError> {
        self.provider_dashboard_with_earnings(provider, days, true)
            .await
    }

    pub async fn provider_member_dashboard(
        &self,
        provider: Uuid,
        days: i32,
    ) -> Result<Value, StoreError> {
        self.provider_dashboard_with_earnings(provider, days, false)
            .await
    }

    async fn provider_dashboard_with_earnings(
        &self,
        provider: Uuid,
        days: i32,
        include_earnings: bool,
    ) -> Result<Value, StoreError> {
        if ![7, 30, 90].contains(&days) {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_financial_snapshot().await?;
        let name: String = sqlx::query_scalar(
            "SELECT name FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL",
        )
        .bind(provider)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        let balances:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('currency',e.currency,'earned_nanos',SUM(e.amount_nanos)::text,'unpaid_nanos',SUM(CASE WHEN s.attempt_id IS NULL THEN e.amount_nanos ELSE 0 END)::text,'paid_nanos',SUM(CASE WHEN s.attempt_id IS NOT NULL THEN e.amount_nanos ELSE 0 END)::text,'period_nanos',COALESCE(SUM(e.amount_nanos) FILTER(WHERE e.created_at>=now()-make_interval(days=>$2)),0)::text) FROM provider_earnings e LEFT JOIN provider_settlement_entries s ON s.attempt_id=e.attempt_id WHERE e.provider_id=$1 AND NOT EXISTS(SELECT 1 FROM provider_cost_reconciliations pcr WHERE pcr.attempt_id=e.attempt_id AND pcr.status='pending_reconciliation') GROUP BY e.currency ORDER BY e.currency").bind(provider).bind(days).fetch_all(&mut *tx).await?;
        let traffic:Value=sqlx::query_scalar("SELECT jsonb_build_object('requests',COUNT(*)::text,'completed',COUNT(*) FILTER(WHERE a.execution='confirmed_completed')::text,'unresolved',COUNT(*) FILTER(WHERE e.attempt_id IS NULL OR EXISTS(SELECT 1 FROM provider_cost_reconciliations pcr WHERE pcr.attempt_id=a.id AND pcr.status='pending_reconciliation'))::text,'prompt_tokens',COALESCE(SUM(a.prompt_tokens),0)::text,'completion_tokens',COALESCE(SUM(a.completion_tokens),0)::text) FROM provider_attempt_offers b JOIN attempts a ON a.id=b.attempt_id LEFT JOIN provider_earnings e ON e.attempt_id=a.id WHERE b.provider_id=$1 AND a.dispatched_at>=now()-make_interval(days=>$2)").bind(provider).bind(days).fetch_one(&mut *tx).await?;
        let daily:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('day',to_char(e.created_at AT TIME ZONE 'UTC','YYYY-MM-DD'),'currency',currency,'amount_nanos',SUM(amount_nanos)::text) FROM provider_earnings e WHERE provider_id=$1 AND created_at>=now()-make_interval(days=>$2) AND NOT EXISTS(SELECT 1 FROM provider_cost_reconciliations pcr WHERE pcr.attempt_id=e.attempt_id AND pcr.status='pending_reconciliation') GROUP BY currency, to_char(e.created_at AT TIME ZONE 'UTC','YYYY-MM-DD') ORDER BY to_char(e.created_at AT TIME ZONE 'UTC','YYYY-MM-DD')")
            .bind(provider).bind(days).fetch_all(&mut *tx).await?;
        let offer_page =
            crate::provider_offer_history::read_offer_page(&mut tx, provider, None, 1000)
                .await?
                .ok_or(StoreError::Conflict)?;
        let offers = &offer_page["data"];
        let offers_has_more = !offer_page["next_after"].is_null();
        let earnings: Option<Vec<Value>> = if include_earnings {
            Some(sqlx::query_scalar("SELECT jsonb_build_object('id',e.attempt_id,'model_alias',o.model_alias,'revision',e.revision_id,'offer_id',o.id,'context_minimum_input_tokens',e.context_minimum_input_tokens::text,'cached_prompt_tokens',e.cached_prompt_tokens::text,'cache_write_prompt_tokens',e.cache_write_prompt_tokens::text,'reasoning_completion_tokens',e.reasoning_completion_tokens::text,'currency',e.currency,'amount_nanos',e.amount_nanos::text,'prompt_tokens',e.prompt_tokens::text,'completion_tokens',e.completion_tokens::text,'billing_meter',e.billing_meter,'meter_quantity',e.meter_quantity,'created_at',e.created_at,'status',CASE WHEN pcr.attempt_id IS NOT NULL THEN 'pending_reconciliation' WHEN s.attempt_id IS NULL THEN 'accrued' ELSE 'paid' END) FROM provider_earnings e JOIN provider_attempt_offers b ON b.attempt_id=e.attempt_id JOIN provider_offers o ON o.id=b.offer_id LEFT JOIN provider_settlement_entries s ON s.attempt_id=e.attempt_id LEFT JOIN provider_cost_reconciliations pcr ON pcr.attempt_id=e.attempt_id AND pcr.status='pending_reconciliation' WHERE e.provider_id=$1 AND e.created_at>=now()-make_interval(days=>$2) ORDER BY e.created_at DESC,e.attempt_id LIMIT 100").bind(provider).bind(days).fetch_all(&mut *tx).await?)
        } else {
            None
        };
        let settlements:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'currency',currency,'amount_nanos',amount_nanos::text,'payment_reference',payment_reference,'created_at',created_at) FROM provider_settlements WHERE provider_id=$1 ORDER BY created_at DESC,id LIMIT 100").bind(provider).fetch_all(&mut *tx).await?;
        let consumption: Vec<Value> = sqlx::query_scalar(include_str!("provider_consumption.sql"))
            .bind(provider)
            .bind(days)
            .fetch_all(&mut *tx)
            .await?;
        let media_consumption:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('model_alias',o.model_alias,'meter',e.billing_meter,'currency',e.currency,'rate_revision',p.rate_revision,'resolution',p.snapshot->'tariff'->'dimensions'->>'resolution','reference_video',p.snapshot->'tariff'->'dimensions'->'reference_video','amount_units',p.snapshot->'tariff'->>'amount_units','decimal_places',p.snapshot->'tariff'->'decimal_places','per_quantity',p.snapshot->'tariff'->'per_quantity','requests',COUNT(*)::text,'quantity',SUM((e.meter_quantity->>'numerator')::numeric)::text,'quantity_denominator',e.meter_quantity->>'denominator','amount_nanos',SUM(e.amount_nanos)::text,'unpaid_nanos',SUM(CASE WHEN s.attempt_id IS NULL THEN e.amount_nanos ELSE 0 END)::text) FROM provider_earnings e JOIN supplier_media_attempt_pricing p ON p.attempt_id=e.attempt_id JOIN provider_attempt_offers b ON b.attempt_id=e.attempt_id JOIN provider_offers o ON o.id=b.offer_id LEFT JOIN provider_settlement_entries s ON s.attempt_id=e.attempt_id WHERE e.provider_id=$1 AND e.billing_meter<>'text_tokens' AND e.created_at>=now()-make_interval(days=>$2) GROUP BY o.model_alias,e.billing_meter,e.currency,p.rate_revision,p.snapshot,e.meter_quantity->>'denominator' ORDER BY o.model_alias,p.rate_revision,e.meter_quantity->>'denominator'").bind(provider).bind(days).fetch_all(&mut *tx).await?;
        // AC1 244–245: Aggregate completed operations by verified canonical model identity
        // and currency (counting each completed operation once even across multi-attempt
        // retries) with per-key breakdown using persisted `key_ordinal` and `created_at`.
        // Never exposes internal collision-free route aliases as display names, and never
        // coerces unknown/unreconciled costs to zero.
        let canonical_model_usage: Vec<Value> = sqlx::query_scalar(
            r#"
            WITH completed_ops AS (
                SELECT DISTINCT ON (a.operation_id)
                    a.operation_id,
                    a.id AS attempt_id,
                    COALESCE(mar.vendor_id, o.vendor_id) AS actual_vendor_id,
                    COALESCE(
                        vm.canonical_model_id,
                        vm_offer.canonical_model_id,
                        niu_public_model_id(v_route.api_base, COALESCE(vm.upstream_model, vm_offer.upstream_model)),
                        COALESCE(vm.upstream_model, vm_offer.upstream_model),
                        o.model_alias
                    ) AS canonical_model_id,
                    COALESCE(
                        NULLIF(btrim(vm.capabilities->'catalog'->>'name'), ''),
                        NULLIF(btrim(vm_offer.capabilities->'catalog'->>'name'), ''),
                        NULLIF(btrim(a.provider_model), ''),
                        NULLIF(btrim(vm.upstream_model), ''),
                        NULLIF(btrim(vm_offer.upstream_model), ''),
                        vm.canonical_model_id,
                        vm_offer.canonical_model_id,
                        o.model_alias
                    ) AS display_name,
                    COALESCE(
                        NULLIF(btrim(a.provider_model), ''),
                        NULLIF(btrim(vm.upstream_model), ''),
                        NULLIF(btrim(vm_offer.upstream_model), ''),
                        ''
                    ) AS observed_model_version,
                    COALESCE(e.currency, r.currency) AS currency,
                    CASE
                        WHEN pcr.attempt_id IS NOT NULL THEN NULL
                        ELSE e.amount_nanos
                    END AS earning_nanos,
                    (pcr.attempt_id IS NOT NULL) AS pending_reconciliation,
                    (e.attempt_id IS NULL OR pcr.attempt_id IS NOT NULL) AS cost_unknown
                FROM provider_attempt_offers b
                JOIN attempts a ON a.id = b.attempt_id
                JOIN provider_offers o ON o.id = b.offer_id
                JOIN provider_offer_revisions r ON r.id = b.revision_id
                LEFT JOIN managed_attempt_routes mar ON mar.attempt_id = a.id
                LEFT JOIN vendor_models vm ON vm.alias = mar.model_alias
                LEFT JOIN vendor_models vm_offer ON vm_offer.alias = o.model_alias
                LEFT JOIN vendors v_route ON v_route.id = COALESCE(mar.vendor_id, o.vendor_id)
                LEFT JOIN provider_earnings e ON e.attempt_id = a.id
                LEFT JOIN provider_cost_reconciliations pcr
                  ON pcr.attempt_id = a.id
                 AND pcr.status = 'pending_reconciliation'
                WHERE b.provider_id = $1
                  AND a.execution = 'confirmed_completed'
                  AND COALESCE(a.completed_at, a.dispatched_at, a.created_at) >= now() - make_interval(days => $2)
                ORDER BY a.operation_id, COALESCE(a.completed_at, a.created_at) DESC, a.id DESC
            ),
            per_key AS (
                SELECT
                    co.canonical_model_id,
                    co.observed_model_version,
                    MAX(co.display_name) AS display_name,
                    co.currency,
                    co.actual_vendor_id AS vendor_id,
                    v.key_ordinal,
                    v.credential_hint,
                    v.enabled,
                    to_char(v.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS created_at,
                    COUNT(*)::bigint AS completed_operations,
                    CASE WHEN BOOL_OR(co.cost_unknown) THEN NULL ELSE COALESCE(SUM(co.earning_nanos), 0)::bigint END AS payable_nanos,
                    COUNT(*) FILTER (WHERE co.pending_reconciliation)::bigint AS pending_reconciliation_count
                FROM completed_ops co
                JOIN vendors v ON v.id = co.actual_vendor_id
                GROUP BY
                    co.canonical_model_id,
                    co.observed_model_version,
                    co.currency,
                    co.actual_vendor_id,
                    v.key_ordinal,
                    v.credential_hint,
                    v.enabled,
                    v.created_at
            )
            SELECT jsonb_build_object(
                'canonical_model_id', pk.canonical_model_id,
                'observed_model_version', NULLIF(pk.observed_model_version, ''),
                'display_name', MAX(pk.display_name),
                'currency', pk.currency,
                'completed_operations', SUM(pk.completed_operations)::bigint,
                'payable_nanos', CASE
                    WHEN BOOL_OR(pk.payable_nanos IS NULL) THEN NULL
                    ELSE SUM(pk.payable_nanos)::bigint::text
                END,
                'pending_reconciliation_count', SUM(pk.pending_reconciliation_count)::bigint,
                'by_key', jsonb_agg(
                    jsonb_build_object(
                        'vendor_id', pk.vendor_id,
                        'key_ordinal', pk.key_ordinal,
                        'credential_hint', pk.credential_hint,
                        'enabled', pk.enabled,
                        'created_at', pk.created_at,
                        'completed_operations', pk.completed_operations,
                        'payable_nanos', pk.payable_nanos::text,
                        'pending_reconciliation_count', pk.pending_reconciliation_count
                    )
                    ORDER BY pk.key_ordinal ASC NULLS LAST, pk.created_at ASC, pk.vendor_id ASC
                )
            )
            FROM per_key pk
            GROUP BY pk.canonical_model_id, pk.observed_model_version, pk.currency
            ORDER BY SUM(pk.completed_operations) DESC, pk.canonical_model_id ASC, pk.observed_model_version ASC
            "#,
        )
        .bind(provider)
        .bind(days)
        .fetch_all(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        let cost_reconciliations = self
            .list_provider_cost_reconciliations(Some(provider))
            .await
            .unwrap_or_default();
        let mut response = json!({
            "id": provider,
            "name": name,
            "days": days,
            "balances": balances,
            "traffic": traffic,
            "daily": daily,
            "offers": offers,
            "offers_has_more": offers_has_more,
            "consumption": consumption,
            "canonical_model_usage": canonical_model_usage,
            "media_consumption": media_consumption,
            "settlements": settlements,
            "cost_reconciliations": cost_reconciliations
        });
        if let Some(earnings) = earnings
            && let Some(obj) = response.as_object_mut()
        {
            obj.insert("earnings".to_owned(), json!(earnings));
        }
        Ok(response)
    }
}

pub(crate) fn is_builtin_provider_slug(slug: &str) -> bool {
    let normalized = slug.trim().to_ascii_lowercase();
    matches!(
        normalized.as_str(),
        "openai"
            | "anthropic"
            | "google"
            | "google-ai-studio"
            | "gemini"
            | "deepseek"
            | "openrouter"
            | "qwen"
            | "dashscope"
            | "alibaba-qwen"
            | "glm"
            | "zhipu"
            | "zhipu-glm"
            | "volcengine"
            | "volcengine-ark"
            | "doubao"
            | "minimax"
            | "minimax-cn"
            | "qiniu"
            | "typesafe"
            | "fastrouter"
            | "babelark"
    )
}

fn normalize_brand_comparison(value: &str) -> String {
    value
        .trim()
        .chars()
        .filter(|ch| !ch.is_whitespace() && !matches!(ch, '-' | '_' | '.' | '·' | '/'))
        .flat_map(char::to_lowercase)
        .collect()
}

pub(crate) fn is_reserved_builtin_brand_name(name: &str) -> bool {
    let norm = normalize_brand_comparison(name);
    matches!(
        norm.as_str(),
        "openai"
            | "anthropic"
            | "claude"
            | "google"
            | "googleaistudio"
            | "googleai"
            | "googlegemini"
            | "gemini"
            | "deepseek"
            | "openrouter"
            | "qwen"
            | "alibabacloud"
            | "dashscope"
            | "glm"
            | "zhipu"
            | "zhipuai"
            | "volcengine"
            | "volcengineark"
            | "minimax"
            | "minimaxio"
            | "minimaxcn"
            | "qiniu"
            | "typesafe"
            | "typesafeai"
            | "fastrouter"
            | "babelark"
            | "谷歌"
            | "谷歌ai"
            | "谷歌aistudio"
            | "深度求索"
            | "通义千问"
            | "智谱"
            | "智谱ai"
            | "火山引擎"
            | "火山方舟"
            | "七牛云"
    )
}

#[cfg(test)]
mod provider_identity_tests {
    use super::{is_builtin_provider_slug, is_reserved_builtin_brand_name};

    #[test]
    fn blocks_impersonation_of_official_builtin_brands_without_blocking_custom_names() {
        assert!(is_builtin_provider_slug("google-ai-studio"));
        assert!(is_builtin_provider_slug("openai"));
        assert!(!is_builtin_provider_slug("star-river-cloud"));

        assert!(is_reserved_builtin_brand_name("Google AI Studio"));
        assert!(is_reserved_builtin_brand_name("  open-ai "));
        assert!(is_reserved_builtin_brand_name("谷歌 AI"));
        assert!(!is_reserved_builtin_brand_name("星河云"));
        assert!(!is_reserved_builtin_brand_name("星河云 · 海外"));
        assert!(!is_reserved_builtin_brand_name("My Local Gateway"));
    }
}
