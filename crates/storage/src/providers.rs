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
        amount_nanos: Option<i64>,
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
        "SELECT COALESCE(SUM(e.unpaid_amount_nanos),0)::text, \
                COUNT(*) FILTER (WHERE NOT e.is_settled AND e.effective_amount_nanos > 0) \
         FROM provider_effective_payables e \
         WHERE e.provider_id=$1 AND e.currency=$2 AND e.unpaid_amount_nanos <> 0",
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
        "SELECT COALESCE(SUM(e.unpaid_amount_nanos),0)::text, \
                COUNT(*) FILTER (WHERE NOT e.is_settled AND e.effective_amount_nanos > 0) \
         FROM provider_effective_payables e \
         WHERE e.provider_id=$1 AND e.currency=$2 AND e.unpaid_amount_nanos <> 0 \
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
    pub name: String,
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
    pub purchase_request_fee_nanos: Option<&'a str>,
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

enum ProviderSnapshot {
    Usage,
    Dashboard,
    Administration,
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
                 r.purchase_request_fee_nanos > 0 OR r.prompt_rate > 1 \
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

    pub async fn provider_business_name(&self, id: Uuid) -> Result<Option<String>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT name FROM provider_businesses WHERE id=$1 AND deleted_at IS NULL",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn provider_businesses(&self) -> Result<Vec<Value>, StoreError> {
        Ok(sqlx::query_scalar(concat!(
            "WITH model_scope AS MATERIALIZED (
                SELECT vm.alias FROM vendor_models vm
                JOIN vendor_supplier_ownership own ON own.vendor_id=vm.vendor_id
                JOIN provider_businesses p ON p.id=own.provider_id AND p.deleted_at IS NULL
            )",
            include_str!("provider_model_health.sql"),
            include_str!("provider_offer_state.sql"),
            include_str!("provider_businesses.sql"),
        ))
        .fetch_all(&self.pool)
        .await?)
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
        if !valid_profile_fields(&input.name, description, website, logo)
            || input.expected_revision.is_some_and(|v| v < 1)
            || access_mode.is_some_and(|mode| !matches!(mode, "all" | "allowlist" | "blocklist"))
            || input
                .default_discount_bps
                .is_some_and(|bps| !(10..=100_000).contains(&bps))
        {
            return Err(StoreError::InvalidAccount);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let profile = sqlx::query_as("UPDATE provider_businesses SET name=$2,description=COALESCE($3,description),website_url=COALESCE($4,website_url),logo_url=COALESCE($5,logo_url),model_access_mode=COALESCE($6,model_access_mode),default_discount_bps=COALESCE($7,default_discount_bps),allowlisted_models=COALESCE($8,allowlisted_models),blocklisted_models=COALESCE($9,blocklisted_models),profile_revision=profile_revision+1 WHERE id=$1 AND deleted_at IS NULL AND ($10::bigint IS NULL OR profile_revision=$10) RETURNING id,slug,name,description,website_url,logo_url,model_access_mode,default_discount_bps,allowlisted_models,blocklisted_models,profile_revision AS revision")
            .bind(provider).bind(input.name.trim()).bind(description).bind(website).bind(logo).bind(access_mode).bind(input.default_discount_bps).bind(allowlisted).bind(blocklisted).bind(input.expected_revision)
            .fetch_optional(&mut *tx).await?.ok_or(StoreError::Conflict)?;
        let (actor_kind, actor_id) = actor.map_or(("unknown", None), |value| value.kind_and_id());
        sqlx::query("INSERT INTO provider_audit_events(provider_id,action,resource_id,actor_kind,actor_operator_id,provider_label) VALUES($1,'supplier_profile_updated',$1,$2,$3,$4)").bind(provider).bind(actor_kind).bind(actor_id).bind(input.name.trim()).execute(&mut *tx).await?;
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
        // Provider deletion is soft, so the foreign key cascade cannot stop
        // scheduled price reads. Retire the source in the same transaction.
        sqlx::query("DELETE FROM provider_price_sources WHERE provider_id=$1")
            .bind(provider)
            .execute(&mut *tx)
            .await?;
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
                purchase_request_fee_nanos: None,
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
            purchase_request_fee_nanos,
            cached_prompt_rate,
            reasoning_completion_rate,
            cache_write_prompt_rate,
            context_tiers,
        } = schedule;
        let fee = purchase_request_fee_nanos
            .map(crate::pricing::parse_token_rate)
            .transpose()?
            .unwrap_or(0);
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
            purchase_request_fee_nanos: i64,
            id: Uuid,
            provider_id: Uuid,
            current_revision: Uuid,
            vendor_id: Uuid,
            cached_prompt_rate: Option<i64>,
            reasoning_completion_rate: Option<i64>,
            cache_write_prompt_rate: Option<i64>,
            context_tiers: Value,
        }
        let existing: Option<CurrentOffer> = sqlx::query_as("SELECT o.id,o.provider_id,o.current_revision,o.vendor_id,r.purchase_request_fee_nanos,r.cached_prompt_rate,r.reasoning_completion_rate,r.cache_write_prompt_rate,r.context_tiers FROM provider_offers o JOIN provider_offer_revisions r ON r.id=o.current_revision WHERE o.model_alias=$1 FOR UPDATE OF o").bind(&input.model_alias).fetch_optional(&mut *tx).await?;
        let offer = match existing {
            Some(CurrentOffer {
                purchase_request_fee_nanos: prior_fee,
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
                    || (prior_fee != 0 && purchase_request_fee_nanos.is_none())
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
        sqlx::query("INSERT INTO provider_offer_revisions(id,offer_id,currency,prompt_rate,completion_rate,cached_prompt_rate,reasoning_completion_rate,cache_write_prompt_rate,context_tiers,purchase_request_fee_nanos) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)").bind(revision).bind(offer).bind(&input.currency).bind(prompt).bind(completion).bind(cached).bind(reasoning).bind(written).bind(sqlx::types::Json(&tiers)).bind(fee).execute(&mut *tx).await?;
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
            purchase_request_fee_nanos,
            cached_prompt_rate,
            reasoning_completion_rate,
            cache_write_prompt_rate,
            context_tiers,
        } = schedule;
        let fee = purchase_request_fee_nanos
            .map(crate::pricing::parse_token_rate)
            .transpose()?
            .unwrap_or(0);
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
            purchase_request_fee_nanos: i64,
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
            "SELECT o.id,o.provider_id,o.current_revision,o.vendor_id,r.purchase_request_fee_nanos,r.cached_prompt_rate,r.reasoning_completion_rate,r.cache_write_prompt_rate,r.context_tiers \
             FROM provider_offers o \
             JOIN provider_offer_revisions r ON r.id=o.current_revision \
             WHERE o.model_alias=$1 FOR UPDATE OF o",
        )
        .bind(&input.model_alias)
        .fetch_optional(&mut *tx)
        .await?;
        let offer = match existing {
            Some(CurrentOffer {
                purchase_request_fee_nanos: prior_fee,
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
                    || (prior_fee != 0 && purchase_request_fee_nanos.is_none())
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
        // Cost edits have the same floor as initial activation, including shared
        // calling aliases, long contexts, cache meters and scheduled promotions.
        let purchase = crate::vendor_credentials::EffectivePurchaseSchedule {
            request_fee: fee,
            currency: input.currency.clone(),
            prompt,
            completion,
            cached_prompt: cached,
            cache_write_prompt: written,
            reasoning_completion: reasoning,
            tiers: tiers
                .iter()
                .map(crate::ContextPriceTier::rates)
                .collect::<Result<_, _>>()?,
        };
        let heads:Vec<(Uuid,Uuid,String)>=sqlx::query_as(
            "SELECT h.id,h.current_revision,h.currency FROM platform_retail_price_heads h
             WHERE h.rate_kind='text' AND h.dimensions='{}'::jsonb AND h.meter=''
               AND h.current_revision IS NOT NULL AND (h.model_alias=$1 OR EXISTS(
                 SELECT 1 FROM model_route_pools p WHERE p.alias=h.model_alias AND p.provider_managed
                 AND p.candidates @> jsonb_build_array(jsonb_build_object('alias',$1::text))))
             ORDER BY h.id FOR UPDATE")
            .bind(&input.model_alias).fetch_all(&mut *tx).await?;
        for (head, revision, currency) in heads {
            if currency != purchase.currency {
                return Err(StoreError::PlatformCurrencyMismatch);
            }
            let schedules:Vec<Value>=sqlx::query_scalar(
                "SELECT schedule FROM platform_retail_standard_revisions WHERE id=$1 AND head_id=$2
                 UNION ALL SELECT p.schedule FROM platform_retail_promotions p
                 LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id=p.id
                 WHERE p.head_id=$2 AND LEAST(p.effective_until,COALESCE(r.effective_until,p.effective_until))>extract(epoch FROM now())")
                .bind(revision).bind(head).fetch_all(&mut *tx).await?;
            for value in schedules {
                let crate::RetailSchedule::Text(schedule) =
                    serde_json::from_value(value).map_err(|_| StoreError::InvalidPrice)?
                else {
                    return Err(StoreError::InvalidPrice);
                };
                if crate::vendor_credentials::text_retail_below_purchase_cost(
                    &schedule.normalized_rates()?,
                    &purchase,
                ) {
                    return Err(StoreError::PurchaseAboveRetail);
                }
            }
        }
        let revision = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO provider_offer_revisions(id,offer_id,currency,prompt_rate,completion_rate,cached_prompt_rate,reasoning_completion_rate,cache_write_prompt_rate,context_tiers,purchase_request_fee_nanos,resolved_agreement_id)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$14,
               COALESCE((SELECT resolved_agreement_id FROM provider_offer_revisions WHERE id=$10),
                        (SELECT a.id FROM vendor_model_readiness h
                         JOIN procurement_agreements a ON a.id::text=h.pricing_details->>'agreement_id'
                         JOIN vendors v ON v.id=h.vendor_id AND v.revision=h.vendor_revision
                         WHERE h.vendor_id=$11 AND h.model_alias=$12 AND a.provider_id=$13
                           AND h.pricing_status='verified_contract' AND a.currency=$3
                           AND a.status='active' AND a.effective_from <= now()
                           AND (a.effective_until IS NULL OR now()<a.effective_until))))",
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
        .bind(input.expected_revision)
        .bind(vendor)
        .bind(&input.model_alias)
        .bind(provider)
        .bind(fee)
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
                'purchase_request_fee_nanos',r.purchase_request_fee_nanos::text,'cached_prompt_rate',r.cached_prompt_rate::text,'reasoning_completion_rate',r.reasoning_completion_rate::text,'cache_write_prompt_rate',r.cache_write_prompt_rate::text,'context_tiers',r.context_tiers,'created_at',r.created_at)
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
        // Serialize concurrent completions, late-usage arrivals, recovery sweeps, and
        // audited reconciliation on the attempt row so nothing can double-count.
        let attempt_exists: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM attempts WHERE id = $1 FOR UPDATE")
                .bind(attempt)
                .fetch_optional(&mut **tx)
                .await?;
        if attempt_exists.is_none() {
            return Ok(());
        }

        // Strict replay / late-usage idempotency: if this attempt has already been posted
        // to `provider_earnings` OR already reconciled in `provider_earning_breakdowns`,
        // never overwrite or double-post.
        let already_finalized: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM provider_earnings WHERE attempt_id = $1) \
                 OR EXISTS(SELECT 1 FROM provider_earning_breakdowns \
                           WHERE attempt_id = $1 AND reconciliation_status = 'reconciled')",
        )
        .bind(attempt)
        .fetch_one(&mut **tx)
        .await?;
        if already_finalized {
            return Ok(());
        }

        let row=sqlx::query("SELECT b.provider_id,b.revision_id,r.resolved_agreement_id,r.purchase_request_fee_nanos,o.model_alias,r.currency,r.prompt_rate,r.completion_rate,r.cached_prompt_rate,r.reasoning_completion_rate,r.cache_write_prompt_rate,r.context_tiers,a.usage_confidence,a.prompt_tokens,a.completion_tokens,d.cached_input_tokens,d.reasoning_output_tokens,d.cache_write_input_tokens,pb.vendor_id AS pinned_vendor_id,pb.vendor_revision AS pinned_vendor_revision,pb.account_scope_key AS pinned_account_scope_key,pb.agreement_id AS pinned_agreement_id,pb.agreement_revision AS pinned_agreement_revision,COALESCE(pb.agreement_timezone,'UTC') AS pinned_timezone,COALESCE(pb.time_window_band,'standard') AS pinned_time_band,pb.reserved_provider_bound_nanos AS pinned_reserved_bound,COALESCE(pb.agreement_terms_json,'[]'::jsonb) AS pinned_terms_json,COALESCE(pb.modality_rates_json,'{}'::jsonb) AS pinned_modality_rates_json,extract(epoch from COALESCE(a.dispatched_at,pb.pinned_at,clock_timestamp()))::double precision AS billing_epoch FROM provider_attempt_offers b JOIN provider_offers o ON o.id=b.offer_id JOIN attempts a ON a.id=b.attempt_id LEFT JOIN request_token_categories d ON d.attempt_id=a.id LEFT JOIN provider_attempt_procurement_bindings pb ON pb.attempt_id=a.id JOIN provider_offer_revisions r ON r.id=b.revision_id WHERE a.id=$1 AND r.rate_kind='text' AND a.execution='confirmed_completed'")
            .bind(attempt).fetch_optional(&mut **tx).await?;
        if let Some(row) = row {
            let provider_id: Uuid = row.get("provider_id");
            let revision_id: Uuid = row.get("revision_id");
            let currency: String = row.get("currency");
            let model_alias: String = row.get("model_alias");
            let usage_confidence: String = row.get("usage_confidence");
            let pinned_agreement_id: Option<Uuid> = row.get("pinned_agreement_id");
            let time_window_band: String = row.get("pinned_time_band");

            // Completed upstream response without reported usage evidence: preserve the
            // attempt explicitly as uncertain/pending_reconciliation in breakdowns, and do
            // NOT fabricate a zero `provider_earnings` row.
            if usage_confidence != "provider_reported" {
                sqlx::query(
                    "INSERT INTO provider_earning_breakdowns (
                        attempt_id, provider_id, vendor_id, vendor_revision, account_scope_key,
                        model_alias, offer_revision_id, agreement_id, agreement_revision,
                        currency, timezone, applied_time_band, context_minimum_input_tokens,
                        reserved_bound_nanos, base_unadjusted_nanos, settled_payable_nanos,
                        settlement_certainty, supported_dimensions, unsupported_dimensions,
                        reconciliation_status, computation_tree
                     ) VALUES (
                        $1, $2, $3, $4, $5,
                        $6, $7, $8, $9,
                        $10, $11, $12, NULL,
                        $13, NULL, NULL,
                        'uncertain', '[]'::jsonb, '[\"missing_usage_evidence\"]'::jsonb,
                        'pending_reconciliation',
                        '{\"status\":\"missing_usage_evidence\",\"note\":\"Upstream completed without verifiable token usage; held pending reconciliation without posting zero payable.\"}'::jsonb
                     ) ON CONFLICT (attempt_id) DO NOTHING",
                )
                .bind(attempt)
                .bind(provider_id)
                .bind(row.get::<Option<Uuid>, _>("pinned_vendor_id"))
                .bind(row.get::<Option<i64>, _>("pinned_vendor_revision"))
                .bind(row.get::<Option<String>, _>("pinned_account_scope_key"))
                .bind(&model_alias)
                .bind(revision_id)
                .bind(pinned_agreement_id)
                .bind(row.get::<Option<i64>, _>("pinned_agreement_revision"))
                .bind(&currency)
                .bind(row.get::<String, _>("pinned_timezone"))
                .bind(&time_window_band)
                .bind(row.get::<Option<i64>, _>("pinned_reserved_bound"))
                .execute(&mut **tx)
                .await?;
                return Ok(());
            }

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
            let observed_cached_tokens: Option<i64> = row.get("cached_input_tokens");
            let observed_reasoning_tokens: Option<i64> = row.get("reasoning_output_tokens");
            let observed_written_tokens: Option<i64> = row.get("cache_write_input_tokens");
            let cached = match selected.map_or_else(
                || row.get::<Option<i64>, _>("cached_prompt_rate"),
                |tier| tier.cached_prompt,
            ) {
                Some(rate) => Some((observed_cached_tokens.ok_or(StoreError::Unresolved)?, rate)),
                None => None,
            };
            let reasoning = match selected.map_or_else(
                || row.get::<Option<i64>, _>("reasoning_completion_rate"),
                |tier| tier.reasoning_completion,
            ) {
                Some(rate) => Some((
                    observed_reasoning_tokens.ok_or(StoreError::Unresolved)?,
                    rate,
                )),
                None => None,
            };
            let written = match selected.map_or_else(
                || row.get::<Option<i64>, _>("cache_write_prompt_rate"),
                |tier| tier.cache_write_prompt,
            ) {
                Some(rate) => Some((observed_written_tokens.ok_or(StoreError::Unresolved)?, rate)),
                None => None,
            };

            // Read real per-modality token details (if reported, e.g. Gemini audio/image/video/text).
            let modality_rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
                "SELECT modality, input_tokens, cached_input_tokens, output_tokens
                 FROM request_modality_token_details
                 WHERE attempt_id = $1
                 ORDER BY modality ASC",
            )
            .bind(attempt)
            .fetch_all(&mut **tx)
            .await?;
            let modality_details: Vec<crate::ModalityTokenDetail> = modality_rows
                .into_iter()
                .map(
                    |(modality, input_tokens, cached_input_tokens, output_tokens)| {
                        crate::ModalityTokenDetail {
                            modality,
                            input_tokens,
                            cached_input_tokens,
                            output_tokens,
                        }
                    },
                )
                .collect();

            // Filter pinned agreement terms by half-open [effective_from, effective_until)
            // against the attempt's exact dispatch timestamp in PostgreSQL so multi-phase
            // agreements only apply the phase effective at dispatch!
            let mut active_terms: Vec<crate::StructuredProcurementTerm> = if let Some(ag_id) =
                pinned_agreement_id
            {
                let has_normalized_terms: bool = sqlx::query_scalar(
                    "SELECT EXISTS (
                            SELECT 1 FROM procurement_agreement_terms WHERE agreement_id = $1
                         )",
                )
                .bind(ag_id)
                .fetch_one(&mut **tx)
                .await
                .unwrap_or(false);
                if has_normalized_terms {
                    let term_rows: Vec<Value> = sqlx::query_scalar(
                            "SELECT jsonb_build_object(
                                'term_kind', t.term_kind,
                                'applies_to_dimension', t.applies_to_dimension,
                                'multiplier_num', t.multiplier_num,
                                'multiplier_den', t.multiplier_den,
                                'threshold_nanos', t.threshold_nanos,
                                'extra_amount_nanos', t.extra_amount_nanos,
                                'cap_tokens', t.cap_tokens,
                                'cap_months', t.cap_months,
                                'minimum_spend_nanos', t.minimum_spend_nanos,
                                'account_shared', t.account_shared,
                                'effective_from', to_char(t.effective_from AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                                'effective_until', CASE WHEN t.effective_until IS NOT NULL THEN to_char(t.effective_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END,
                                'metadata', t.metadata
                             )
                             FROM procurement_agreement_terms t
                             WHERE t.agreement_id = $1
                               AND t.effective_from <= to_timestamp($2)
                               AND (t.effective_until IS NULL OR t.effective_until > to_timestamp($2))
                             ORDER BY t.term_order ASC",
                        )
                        .bind(ag_id)
                        .bind(row.get::<f64, _>("billing_epoch"))
                        .fetch_all(&mut **tx)
                        .await
                        .unwrap_or_default();
                    term_rows
                        .into_iter()
                        .filter_map(|v| serde_json::from_value(v).ok())
                        .collect()
                } else {
                    serde_json::from_value(row.get::<Value, _>("pinned_terms_json"))
                        .unwrap_or_default()
                }
            } else {
                vec![]
            };

            // A key-specific net agreement may have its own fixed charge.
            // A resolved offer revision already includes the agreed fee,
            // including any subsequent operator discount.
            let mut request_fee: i64 = row.get("purchase_request_fee_nanos");
            if pinned_agreement_id.is_some()
                && row.get::<Option<Uuid>, _>("resolved_agreement_id") != pinned_agreement_id
                && let Some(net) = active_terms
                    .iter()
                    .find_map(|term| term.metadata["purchase_request_fee_nanos"].as_i64())
            {
                request_fee = net;
            }

            // Net offer rates already include simple per-token terms of this exact
            // agreement. Later agreements and other charges still apply at dispatch.
            if pinned_agreement_id.is_some()
                && row.get::<Option<Uuid>, _>("resolved_agreement_id") == pinned_agreement_id
            {
                active_terms.retain(|term| {
                    !((term.term_kind == "fixed_fee"
                        && term.metadata["rate_unit"] == "per_1m_tokens")
                        || matches!(term.term_kind.as_str(), "multiplier" | "dimension_override"))
                });
            }
            let modality_rates_json: Value = row.get("pinned_modality_rates_json");
            let billing_epoch: f64 = row.get("billing_epoch");
            let scheduled_rate_expired = modality_rates_json
                .get("effective_until_epoch")
                .and_then(Value::as_i64)
                .is_some_and(|until| billing_epoch >= until as f64);

            let mut settlement = crate::evaluate_attempt_procurement_settlement(
                &crate::AttemptProcurementSettlementInput {
                    prompt_tokens: prompt,
                    completion_tokens: completion,
                    cached_input_tokens: cached.map(|(q, _)| q),
                    cache_write_input_tokens: written.map(|(q, _)| q),
                    reasoning_output_tokens: reasoning.map(|(q, _)| q),
                    base_request_fee_nanos: request_fee,
                    base_prompt_rate: rates.prompt,
                    base_completion_rate: rates.completion,
                    base_cached_rate: cached.map(|(_, r)| r),
                    base_cache_write_rate: written.map(|(_, r)| r),
                    base_reasoning_rate: reasoning.map(|(_, r)| r),
                    context_minimum_input_tokens: selected_threshold,
                    modality_details: &modality_details,
                    active_terms: &active_terms,
                    modality_rates_json: &modality_rates_json,
                    time_window_band: &time_window_band,
                },
            )?;
            if scheduled_rate_expired {
                settlement.settlement_certainty = "uncertain";
                settlement.reconciliation_status = "pending_reconciliation";
                settlement.settled_payable_nanos = None;
                if let Some(arr) = settlement.unsupported_dimensions.as_array_mut() {
                    arr.push(json!({
                        "dimension": "scheduled_rate_change_expired",
                        "effective_until_epoch": modality_rates_json.get("effective_until_epoch"),
                        "next_rate_change_at": modality_rates_json.get("next_rate_change_at"),
                        "reason": "official_scheduled_rate_transition_due_for_review",
                    }));
                }
                if let Some(obj) = settlement.computation_tree.as_object_mut() {
                    obj.insert("scheduled_rate_expired".to_owned(), json!(true));
                }
            }

            // Preserve real observed prompt-cache / reasoning / cache-write token
            // counts even when the active offer/contract has no distinct discounted
            // cache rate (billing still uses the contract's prompt_rate, never inventing
            // a cache discount while faithfully retaining actual token evidence).
            let persisted_cached_tokens = cached
                .map(|(quantity, _)| quantity)
                .or_else(|| observed_cached_tokens.filter(|&q| q >= 0 && q <= prompt));
            let persisted_reasoning_tokens = reasoning
                .map(|(quantity, _)| quantity)
                .or_else(|| observed_reasoning_tokens.filter(|&q| q >= 0 && q <= completion));
            let persisted_written_tokens = written.map(|(quantity, _)| quantity).or_else(|| {
                observed_written_tokens.filter(|&q| {
                    q >= 0 && q <= prompt.saturating_sub(persisted_cached_tokens.unwrap_or(0))
                })
            });
            if let Some(obj) = settlement.computation_tree.as_object_mut() {
                if let Some(c) = persisted_cached_tokens {
                    obj.insert("observed_cached_input_tokens".to_owned(), json!(c));
                }
                if let Some(r) = persisted_reasoning_tokens {
                    obj.insert("observed_reasoning_output_tokens".to_owned(), json!(r));
                }
                if let Some(w) = persisted_written_tokens {
                    obj.insert("observed_cache_write_input_tokens".to_owned(), json!(w));
                }
            }

            // Persist or upgrade an un-reconciled uncertain breakdown when late usage arrives;
            // never overwrite an already reconciled breakdown.
            sqlx::query(
                "INSERT INTO provider_earning_breakdowns (
                    attempt_id, provider_id, vendor_id, vendor_revision, account_scope_key,
                    model_alias, offer_revision_id, agreement_id, agreement_revision,
                    currency, timezone, applied_time_band, context_minimum_input_tokens,
                    reserved_bound_nanos, base_unadjusted_nanos, settled_payable_nanos,
                    settlement_certainty, supported_dimensions, unsupported_dimensions,
                    reconciliation_status, computation_tree
                 ) VALUES (
                    $1, $2, $3, $4, $5,
                    $6, $7, $8, $9,
                    $10, $11, $12, $13,
                    $14, $15, $16,
                    $17, $18, $19,
                    $20, $21
                 )
                 ON CONFLICT (attempt_id) DO UPDATE SET
                    context_minimum_input_tokens = EXCLUDED.context_minimum_input_tokens,
                    base_unadjusted_nanos = EXCLUDED.base_unadjusted_nanos,
                    settled_payable_nanos = EXCLUDED.settled_payable_nanos,
                    settlement_certainty = EXCLUDED.settlement_certainty,
                    supported_dimensions = EXCLUDED.supported_dimensions,
                    unsupported_dimensions = EXCLUDED.unsupported_dimensions,
                    reconciliation_status = EXCLUDED.reconciliation_status,
                    computation_tree = EXCLUDED.computation_tree
                 WHERE provider_earning_breakdowns.reconciliation_status <> 'reconciled'
                   AND provider_earning_breakdowns.settlement_certainty = 'uncertain'",
            )
            .bind(attempt)
            .bind(provider_id)
            .bind(row.get::<Option<Uuid>, _>("pinned_vendor_id"))
            .bind(row.get::<Option<i64>, _>("pinned_vendor_revision"))
            .bind(row.get::<Option<String>, _>("pinned_account_scope_key"))
            .bind(&model_alias)
            .bind(revision_id)
            .bind(pinned_agreement_id)
            .bind(row.get::<Option<i64>, _>("pinned_agreement_revision"))
            .bind(&currency)
            .bind(row.get::<String, _>("pinned_timezone"))
            .bind(&time_window_band)
            .bind(selected_threshold)
            .bind(row.get::<Option<i64>, _>("pinned_reserved_bound"))
            .bind(settlement.base_unadjusted_nanos)
            .bind(settlement.settled_payable_nanos)
            .bind(settlement.settlement_certainty)
            .bind(&settlement.supported_dimensions)
            .bind(&settlement.unsupported_dimensions)
            .bind(settlement.reconciliation_status)
            .bind(&settlement.computation_tree)
            .execute(&mut **tx)
            .await?;

            // CRITICAL: When `settlement_certainty == 'uncertain'` (`settled_payable_nanos == None`),
            // DO NOT post $0 or a misleading partial row into `provider_earnings`! Keep the attempt
            // explicitly pending audited reconciliation.
            let Some(amount) = settlement.settled_payable_nanos else {
                return Ok(());
            };

            let written_tokens = persisted_written_tokens;
            let cached_tokens = persisted_cached_tokens;
            let reasoning_tokens = persisted_reasoning_tokens;
            sqlx::query("INSERT INTO provider_earnings(attempt_id,provider_id,revision_id,currency,amount_nanos,prompt_tokens,completion_tokens,cached_prompt_tokens,reasoning_completion_tokens,cache_write_prompt_tokens,context_minimum_input_tokens) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11) ON CONFLICT(attempt_id) DO NOTHING")
                .bind(attempt).bind(provider_id).bind(revision_id).bind(&currency).bind(amount).bind(prompt).bind(completion).bind(cached_tokens).bind(reasoning_tokens).bind(written_tokens).bind(selected_threshold).execute(&mut **tx).await?;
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

    /// Record a payout for unpaid earnings in one currency through an inclusive
    /// cutoff. When `amount_nanos` is omitted, settles the full unpaid balance in
    /// the window; when provided, allocates the exact split payment FIFO without
    /// ever exceeding the unpaid payable balance.
    pub async fn record_provider_period_settlement(
        &self,
        provider: Uuid,
        key: Uuid,
        reference: &str,
        currency: &str,
        from_ms: Option<i64>,
        cutoff_ms: i64,
    ) -> Result<ProviderSettlementResult, StoreError> {
        self.record_provider_period_settlement_with_amount(
            provider, key, reference, currency, from_ms, cutoff_ms, None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_provider_period_settlement_with_amount(
        &self,
        provider: Uuid,
        key: Uuid,
        reference: &str,
        currency: &str,
        from_ms: Option<i64>,
        cutoff_ms: i64,
        amount_nanos: Option<i64>,
    ) -> Result<ProviderSettlementResult, StoreError> {
        self.record_provider_settlement_selection(
            provider,
            key,
            reference,
            ProviderSettlementSelection::Period {
                currency: currency.to_owned(),
                from_ms,
                cutoff_ms,
                amount_nanos,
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
            "SELECT COUNT(*),COALESCE(SUM(e.unpaid_amount_nanos),0)::text \
             FROM provider_effective_payables e \
             WHERE e.provider_id=$1 AND e.currency=$2 AND e.unpaid_amount_nanos>0 \
               AND e.created_at <= to_timestamp($4::bigint / 1000.0) \
               AND ($3::bigint IS NULL OR e.created_at >= to_timestamp($3::bigint / 1000.0))",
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
                amount_nanos,
            } => {
                if !valid_settlement_period(&currency, from_ms, cutoff_ms)
                    || amount_nanos.is_some_and(|v| v <= 0)
                {
                    return Err(StoreError::InvalidProviderSettlement);
                }
                ProviderSettlementSelection::Period {
                    currency,
                    from_ms,
                    cutoff_ms,
                    amount_nanos,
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
                    amount_nanos,
                } => {
                    prior_reference.as_str() == reference
                        && prior_currency.as_str() == currency.as_str()
                        && prior_from == *from_ms
                        && prior_cutoff == Some(*cutoff_ms)
                        && amount_nanos.is_none_or(|req| req == prior_amount)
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
                    "SELECT e.attempt_id,e.currency,e.unpaid_amount_nanos FROM provider_effective_payables e \
                     WHERE e.provider_id=$1 AND e.attempt_id=ANY($2) \
                       AND e.unpaid_amount_nanos>0",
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
                ..
            } => {
                sqlx::query_as(
                    "SELECT e.attempt_id,e.currency,e.unpaid_amount_nanos FROM provider_effective_payables e \
                     WHERE e.provider_id=$1 AND e.currency=$2 AND e.unpaid_amount_nanos>0 \
                       AND e.created_at <= to_timestamp($4::bigint / 1000.0) \
                       AND ($3::bigint IS NULL OR e.created_at >= to_timestamp($3::bigint / 1000.0)) \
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
        let requested_cap = match &selection {
            ProviderSettlementSelection::Period { amount_nanos, .. } => *amount_nanos,
            ProviderSettlementSelection::Attempts(_) => None,
        };
        let mut total_available = 0i64;
        for (_, row_currency, row_unpaid) in &rows {
            if row_currency != &currency {
                return Err(StoreError::InvalidPrice);
            }
            total_available = total_available
                .checked_add(*row_unpaid)
                .ok_or(StoreError::AggregateOverflow)?;
        }
        if total_available <= 0 {
            return Err(StoreError::NoProviderSettlementEarnings);
        }
        if let Some(requested) = requested_cap
            && requested > total_available
        {
            return Err(StoreError::InvalidProviderSettlement);
        }
        let target_amount = requested_cap.unwrap_or(total_available);
        let mut sorted = Vec::with_capacity(rows.len());
        let mut settled_amounts = Vec::with_capacity(rows.len());
        let mut remaining_to_allocate = target_amount;
        for (attempt, _, row_unpaid) in rows {
            if remaining_to_allocate <= 0 {
                break;
            }
            let alloc = row_unpaid.min(remaining_to_allocate);
            if alloc <= 0 {
                continue;
            }
            sorted.push(attempt);
            settled_amounts.push(alloc);
            remaining_to_allocate -= alloc;
        }
        if remaining_to_allocate != 0 || sorted.is_empty() {
            return Err(StoreError::InvalidProviderSettlement);
        }
        let amount = target_amount;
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
        sqlx::query("INSERT INTO provider_settlement_entries(provider_id,settlement_id,attempt_id,settled_amount_nanos) SELECT $1,$2,u.attempt_id,u.settled_amount_nanos FROM unnest($3::uuid[],$4::bigint[]) AS u(attempt_id,settled_amount_nanos)").bind(provider).bind(id).bind(&sorted).bind(&settled_amounts).execute(&mut *tx).await?;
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
        self.provider_snapshot(provider, days, ProviderSnapshot::Administration)
            .await
    }

    pub async fn provider_member_dashboard(
        &self,
        provider: Uuid,
        days: i32,
    ) -> Result<Value, StoreError> {
        self.provider_snapshot(provider, days, ProviderSnapshot::Dashboard)
            .await
    }

    /// A usage-only read does not need live offer qualification, raw earning
    /// identifiers, or the separate traffic and daily analytics series.
    pub async fn provider_usage_summary(
        &self,
        provider: Uuid,
        days: i32,
    ) -> Result<Value, StoreError> {
        self.provider_snapshot(provider, days, ProviderSnapshot::Usage)
            .await
    }

    async fn provider_snapshot(
        &self,
        provider: Uuid,
        days: i32,
        snapshot: ProviderSnapshot,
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
        let balances:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('currency',e.currency,'earned_nanos',SUM(e.effective_amount_nanos)::text,'unpaid_nanos',SUM(e.unpaid_amount_nanos)::text,'paid_nanos',SUM(e.paid_amount_nanos)::text,'period_nanos',COALESCE(SUM(e.effective_amount_nanos) FILTER(WHERE e.created_at>=now()-make_interval(days=>$2)),0)::text) FROM provider_effective_payables e WHERE e.provider_id=$1 GROUP BY e.currency ORDER BY e.currency").bind(provider).bind(days).fetch_all(&mut *tx).await?;
        let settlements:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('id',id,'currency',currency,'amount_nanos',amount_nanos::text,'payment_reference',payment_reference,'created_at',created_at) FROM provider_settlements WHERE provider_id=$1 ORDER BY created_at DESC,id LIMIT 100").bind(provider).fetch_all(&mut *tx).await?;
        let consumption: Vec<Value> = sqlx::query_scalar(include_str!("provider_consumption.sql"))
            .bind(provider)
            .bind(days)
            .fetch_all(&mut *tx)
            .await?;
        let media_consumption:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('model_alias',o.model_alias,'meter',e.billing_meter,'currency',e.currency,'rate_revision',p.rate_revision,'resolution',p.snapshot->'tariff'->'dimensions'->>'resolution','reference_video',p.snapshot->'tariff'->'dimensions'->'reference_video','amount_units',p.snapshot->'tariff'->>'amount_units','decimal_places',p.snapshot->'tariff'->'decimal_places','per_quantity',p.snapshot->'tariff'->'per_quantity','requests',COUNT(*)::text,'quantity',SUM((e.meter_quantity->>'numerator')::numeric)::text,'quantity_denominator',e.meter_quantity->>'denominator','amount_nanos',SUM(e.effective_amount_nanos)::text,'unpaid_nanos',SUM(e.unpaid_amount_nanos)::text) FROM provider_effective_payables e JOIN supplier_media_attempt_pricing p ON p.attempt_id=e.attempt_id JOIN provider_attempt_offers b ON b.attempt_id=e.attempt_id JOIN provider_offers o ON o.id=b.offer_id WHERE e.provider_id=$1 AND e.billing_meter<>'text_tokens' AND e.created_at>=now()-make_interval(days=>$2) GROUP BY o.model_alias,e.billing_meter,e.currency,p.rate_revision,p.snapshot,e.meter_quantity->>'denominator' ORDER BY o.model_alias,p.rate_revision,e.meter_quantity->>'denominator'").bind(provider).bind(days).fetch_all(&mut *tx).await?;
        let mut response = json!({"id":provider,"name":name,"days":days,"balances":balances,
            "consumption":consumption,"media_consumption":media_consumption,"settlements":settlements});
        if matches!(snapshot, ProviderSnapshot::Usage) {
            crate::commit_tx(tx).await?;
            return Ok(response);
        }
        let traffic:Value=sqlx::query_scalar("SELECT jsonb_build_object('requests',COUNT(*)::text,'completed',COUNT(*) FILTER(WHERE a.execution='confirmed_completed')::text,'unresolved',COUNT(*) FILTER(WHERE e.attempt_id IS NULL OR e.reconciliation_status IN ('pending_reconciliation','disputed'))::text,'prompt_tokens',COALESCE(SUM(a.prompt_tokens),0)::text,'completion_tokens',COALESCE(SUM(a.completion_tokens),0)::text) FROM provider_attempt_offers b JOIN attempts a ON a.id=b.attempt_id LEFT JOIN provider_effective_payables e ON e.attempt_id=a.id WHERE b.provider_id=$1 AND a.dispatched_at>=now()-make_interval(days=>$2)").bind(provider).bind(days).fetch_one(&mut *tx).await?;
        let daily:Vec<Value>=sqlx::query_scalar("SELECT jsonb_build_object('day',to_char(e.created_at AT TIME ZONE 'UTC','YYYY-MM-DD'),'currency',currency,'amount_nanos',SUM(effective_amount_nanos)::text) FROM provider_effective_payables e WHERE provider_id=$1 AND created_at>=now()-make_interval(days=>$2) GROUP BY currency, to_char(e.created_at AT TIME ZONE 'UTC','YYYY-MM-DD') ORDER BY to_char(e.created_at AT TIME ZONE 'UTC','YYYY-MM-DD')")
            .bind(provider).bind(days).fetch_all(&mut *tx).await?;
        let offer_page =
            crate::provider_offer_history::read_offer_page(&mut tx, provider, None, 1000)
                .await?
                .ok_or(StoreError::Conflict)?;
        let offers = &offer_page["data"];
        let offers_has_more = !offer_page["next_after"].is_null();
        let earnings: Option<Vec<Value>> = if matches!(snapshot, ProviderSnapshot::Administration) {
            Some(sqlx::query_scalar("SELECT jsonb_build_object('id',e.attempt_id,'model_alias',o.model_alias,'revision',e.revision_id,'offer_id',o.id,'context_minimum_input_tokens',e.context_minimum_input_tokens::text,'cached_prompt_tokens',e.cached_prompt_tokens::text,'cache_write_prompt_tokens',e.cache_write_prompt_tokens::text,'reasoning_completion_tokens',e.reasoning_completion_tokens::text,'currency',e.currency,'amount_nanos',e.effective_amount_nanos::text,'prompt_tokens',e.prompt_tokens::text,'completion_tokens',e.completion_tokens::text,'billing_meter',e.billing_meter,'meter_quantity',e.meter_quantity,'created_at',e.created_at,'status',CASE WHEN NOT e.is_settled THEN 'accrued' ELSE 'paid' END,'reconciliation_status',COALESCE(e.reconciliation_status,'not_required')) FROM provider_effective_payables e JOIN provider_attempt_offers b ON b.attempt_id=e.attempt_id JOIN provider_offers o ON o.id=b.offer_id WHERE e.provider_id=$1 AND e.created_at>=now()-make_interval(days=>$2) ORDER BY e.created_at DESC,e.attempt_id LIMIT 100").bind(provider).bind(days).fetch_all(&mut *tx).await?)
        } else {
            None
        };
        crate::commit_tx(tx).await?;
        response["traffic"] = traffic;
        response["daily"] = json!(daily);
        response["offers"] = offers.clone();
        response["offers_has_more"] = json!(offers_has_more);
        if let Some(earnings) = earnings
            && let Some(obj) = response.as_object_mut()
        {
            obj.insert("earnings".to_owned(), json!(earnings));
        }
        Ok(response)
    }
}
