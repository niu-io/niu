//! Account-scoped, effective-window versioned procurement terms (I1 / N1 150–151)
//! and latest settled customer billing event lookup (M1 144–145).
//!
//! Invariants:
//! - Procurement terms are scoped strictly by `(provider_id, account_scope_key, scope_key)`
//!   and `[effective_from, effective_until)`.
//! - Saving a future-dated term (`effective_from > now()`) caps a prior open-ended term's
//!   `effective_until` at the new term's `effective_from` rather than invalidating today's rate.
//! - Keys whose upstream account identity cannot be proven identical do not inherit discounts
//!   across accounts (they bind to their own `vendor:<id>` scope until account identity is verified).
//! - Net rates (`fixed_net_rate`, `internal_operating`) NEVER carry a secondary discount factor.
//! - Procurement terms store ONLY procurement cost basis — never a guessed default retail markup.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

use crate::{Store, StoreError};

/// Stable persisted credential identity for a provider key (AC1 243/246).
/// Always carries the database-persisted `key_ordinal` and `created_at` so UI and
/// preview/commit flows NEVER derive ordinals from filtered list positions.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderKeyAccountRow {
    pub vendor_id: Uuid,
    pub key_ordinal: Option<i32>,
    pub credential_version: i64,
    pub credential_hint: Option<String>,
    pub enabled: bool,
    pub created_at: String,
    pub adapter: String,
    pub api_base: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderProcurementTerms {
    pub id: Uuid,
    pub provider_id: Uuid,
    pub account_scope_key: String,
    pub account_verified: bool,
    pub scope_key: String,
    pub version: i64,
    pub status: String,
    pub basis_kind: String,
    pub currency: String,
    pub discount_bps: Option<i32>,
    pub fixed_prompt_rate: Option<i64>,
    pub fixed_completion_rate: Option<i64>,
    pub fixed_cached_prompt_rate: Option<i64>,
    pub fixed_cache_write_prompt_rate: Option<i64>,
    pub fixed_reasoning_completion_rate: Option<i64>,
    pub model_scope: Value,
    pub pricing_mode: String,
    pub effective_from: String,
    pub effective_until: Option<String>,
    pub source_timezone: String,
    pub clause_text: String,
    pub parsed_summary: Value,
    pub monthly_minimum_spend_nanos: Option<i64>,
    pub monthly_minimum_currency: Option<String>,
    pub monthly_minimum_basis: Option<String>,
    pub unresolved_qualifiers: Value,
    pub authorized_by_actor: String,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct NewProviderProcurementTerms {
    pub account_scope_key: String,
    pub account_verified: bool,
    pub scope_key: String,
    pub basis_kind: String,
    pub currency: String,
    pub discount_bps: Option<i32>,
    pub fixed_prompt_rate: Option<i64>,
    pub fixed_completion_rate: Option<i64>,
    pub fixed_cached_prompt_rate: Option<i64>,
    pub fixed_cache_write_prompt_rate: Option<i64>,
    pub fixed_reasoning_completion_rate: Option<i64>,
    pub model_scope: Value,
    pub pricing_mode: String,
    pub effective_from_rfc3339: Option<String>,
    pub effective_until_rfc3339: Option<String>,
    pub source_timezone: String,
    pub clause_text: String,
    pub parsed_summary: Value,
    pub monthly_minimum_spend_nanos: Option<i64>,
    pub monthly_minimum_currency: Option<String>,
    pub monthly_minimum_basis: Option<String>,
    pub unresolved_qualifiers: Value,
    pub idempotency_key: Option<String>,
    pub authorized_by_actor: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderDiscoveredModelForTerms {
    pub vendor_id: Uuid,
    pub credential_version: i64,
    pub upstream_model: String,
    pub canonical_model_id: String,
    pub display_name: Option<String>,
    pub stage: String,
    pub pricing_status: String,
    pub error_code: Option<String>,
    pub pricing_checked_at: Option<String>,
    pub pricing_next_check_at: Option<String>,
    pub pricing_attempt_count: i32,
    pub existing_retail_currency: Option<String>,
    pub existing_retail_prompt_rate: Option<i64>,
    pub existing_retail_completion_rate: Option<i64>,
    pub has_active_offer: bool,
}

const SELECT_TERMS_COLS: &str = r#"
    id,
    provider_id,
    account_scope_key,
    account_verified,
    scope_key,
    version,
    status,
    basis_kind,
    currency,
    discount_bps,
    fixed_prompt_rate,
    fixed_completion_rate,
    fixed_cached_prompt_rate,
    fixed_cache_write_prompt_rate,
    fixed_reasoning_completion_rate,
    model_scope,
    pricing_mode,
    to_char(effective_from AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS effective_from,
    to_char(effective_until AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS effective_until,
    source_timezone,
    clause_text,
    parsed_summary,
    monthly_minimum_spend_nanos,
    monthly_minimum_currency,
    monthly_minimum_basis,
    unresolved_qualifiers,
    authorized_by_actor,
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS created_at
"#;

fn row_to_terms(row: &sqlx::postgres::PgRow) -> ProviderProcurementTerms {
    ProviderProcurementTerms {
        id: row.get("id"),
        provider_id: row.get("provider_id"),
        account_scope_key: row.get("account_scope_key"),
        account_verified: row.get("account_verified"),
        scope_key: row.get("scope_key"),
        version: row.get("version"),
        status: row.get("status"),
        basis_kind: row.get("basis_kind"),
        currency: row.get("currency"),
        discount_bps: row.get("discount_bps"),
        fixed_prompt_rate: row.get("fixed_prompt_rate"),
        fixed_completion_rate: row.get("fixed_completion_rate"),
        fixed_cached_prompt_rate: row.get("fixed_cached_prompt_rate"),
        fixed_cache_write_prompt_rate: row.get("fixed_cache_write_prompt_rate"),
        fixed_reasoning_completion_rate: row.get("fixed_reasoning_completion_rate"),
        model_scope: row.get("model_scope"),
        pricing_mode: row.get("pricing_mode"),
        effective_from: row.get("effective_from"),
        effective_until: row.get("effective_until"),
        source_timezone: row.get("source_timezone"),
        clause_text: row.get("clause_text"),
        parsed_summary: row.get("parsed_summary"),
        monthly_minimum_spend_nanos: row.get("monthly_minimum_spend_nanos"),
        monthly_minimum_currency: row.get("monthly_minimum_currency"),
        monthly_minimum_basis: row.get("monthly_minimum_basis"),
        unresolved_qualifiers: row.get("unresolved_qualifiers"),
        authorized_by_actor: row.get("authorized_by_actor"),
        created_at: row.get("created_at"),
    }
}

/// Canonical deterministic account scope key for a vendor connection.
/// - When the vendor has a verified shared upstream account identifier (e.g.
///   OpenRouter label/account or verified provider account key), keys belonging
///   to that exact verified account share `acct:<id>`.
/// - Otherwise (unverified account identity), bind strictly to the individual
///   credential version/vendor (`vendor:<vendor_id>:rev:<credential_version>`)
///   so replacing a key with a credential from a different account NEVER
///   inherits the prior account's discount!
pub fn vendor_account_scope_key(
    vendor_id: Uuid,
    credential_version: i64,
    verified_account_id: Option<&str>,
) -> (String, bool) {
    if let Some(acct) = verified_account_id
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 160)
    {
        (format!("acct:{acct}"), true)
    } else {
        (format!("vendor:{vendor_id}:rev:{credential_version}"), false)
    }
}

/// Evaluate whether `model_scope` matches `(canonical_model_id, upstream_model, is_standard_text)`.
/// Returns specificity rank: `3` for exact model list match, `2` for verified exact
/// model-segment family boundary match, `1` for explicit modality/account scope, or `0` if uncovered.
/// Never uses loose substring `contains` so distinct model families cannot cross-match (.64).
pub fn term_scope_match_rank(
    model_scope: &Value,
    canonical_model_id: &str,
    upstream_model: &str,
    is_standard_text: bool,
) -> u8 {
    fn model_segment(raw: &str) -> &str {
        let trimmed = raw.trim();
        let without_models = trimmed.strip_prefix("models/").unwrap_or(trimmed);
        without_models
            .rsplit_once('/')
            .map_or(without_models, |(_, model)| model)
    }

    fn matches_exact_family_boundary(model_name: &str, family: &str) -> bool {
        let seg = model_segment(model_name).to_ascii_lowercase();
        if seg == family {
            return true;
        }
        let Some(rest) = seg.strip_prefix(family) else {
            return false;
        };
        matches!(rest.chars().next(), Some('-' | '_' | '.'))
    }

    let canon = canonical_model_id.trim().to_ascii_lowercase();
    let up = upstream_model.trim().to_ascii_lowercase();
    let kind = model_scope
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("");
    // Check explicit exclusions first.
    if let Some(excluded) = model_scope.get("exclude_models").and_then(Value::as_array) {
        for item in excluded {
            if let Some(m) = item.as_str().map(|s| s.trim().to_ascii_lowercase())
                && (m == canon || m == up)
            {
                return 0;
            }
        }
    }
    match kind {
        "models" => {
            let matched = model_scope
                .get("models")
                .and_then(Value::as_array)
                .is_some_and(|arr| {
                    arr.iter().any(|v| {
                        v.as_str().is_some_and(|s| {
                            let s = s.trim().to_ascii_lowercase();
                            s == canon || s == up
                        })
                    })
                });
            if matched { 3 } else { 0 }
        }
        "family" => {
            let matched = model_scope
                .get("families")
                .and_then(Value::as_array)
                .is_some_and(|arr| {
                    arr.iter().any(|v| {
                        v.as_str().is_some_and(|f| {
                            let f = f.trim().to_ascii_lowercase();
                            !f.is_empty()
                                && (matches_exact_family_boundary(&canon, &f)
                                    || matches_exact_family_boundary(&up, &f))
                        })
                    })
                });
            if matched { 2 } else { 0 }
        }
        "standard_text" => if is_standard_text { 1 } else { 0 },
        "all_discovered_account" => 1,
        _ => 0,
    }
}

impl Store {
    /// List ALL saved vendor connections owned by `provider_id` (both enabled and paused)
    /// with persisted `key_ordinal` and `created_at` (AC1 243/246).
    pub async fn provider_vendor_accounts(
        &self,
        provider_id: Uuid,
    ) -> Result<Vec<ProviderKeyAccountRow>, StoreError> {
        let rows = sqlx::query(
            r#"
            SELECT
                v.id,
                v.key_ordinal,
                v.credential_effective_revision,
                v.credential_hint,
                v.enabled,
                to_char(v.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS created_at,
                v.adapter,
                v.api_base
            FROM vendors v
            JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
            WHERE own.provider_id = $1
              AND octet_length(v.credential_ciphertext) > 0
            ORDER BY v.key_ordinal ASC NULLS LAST, v.created_at ASC, v.id ASC
            "#,
        )
        .bind(provider_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| ProviderKeyAccountRow {
                vendor_id: r.get("id"),
                key_ordinal: r.get("key_ordinal"),
                credential_version: r.get("credential_effective_revision"),
                credential_hint: r.get("credential_hint"),
                enabled: r.get("enabled"),
                created_at: r.get("created_at"),
                adapter: r.get("adapter"),
                api_base: r.get("api_base"),
            })
            .collect())
    }

    /// List enabled saved vendor connections owned by `provider_id` with persisted
    /// `key_ordinal` and `created_at` so server and UI never derive positional ordinals (AC1).
    pub async fn provider_enabled_vendor_accounts(
        &self,
        provider_id: Uuid,
    ) -> Result<Vec<ProviderKeyAccountRow>, StoreError> {
        let all = self.provider_vendor_accounts(provider_id).await?;
        Ok(all.into_iter().filter(|k| k.enabled).collect())
    }

    /// List grouped historical cross-key supplier cost reconciliation items (Z1 .86 / 233–234, AD1 247–248).
    /// Excludes `not_sent` / `confirmed_not_executed` attempts with zero supplier cost and zero customer charge.
    pub async fn list_provider_cost_reconciliations(
        &self,
        provider_id: Option<Uuid>,
    ) -> Result<Vec<Value>, StoreError> {
        let mut tx = self.begin_bounded_financial_snapshot().await?;
        let items = Self::list_provider_cost_reconciliations_in_tx(
            &mut tx,
            provider_id,
            None,
            None,
            None,
        )
        .await?;
        crate::commit_tx(tx).await?;
        Ok(items)
    }

    /// Snapshot-consistent read of pending cost reconciliations filtered by optional provider,
    /// currency, and UTC dispatch interval `[from_rfc3339, until_rfc3339)` (AD1 247–248).
    pub(crate) async fn list_provider_cost_reconciliations_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        provider_id: Option<Uuid>,
        currency: Option<&str>,
        from_rfc3339: Option<&str>,
        until_rfc3339: Option<&str>,
    ) -> Result<Vec<Value>, StoreError> {
        let rows = sqlx::query(
            r#"
            SELECT
                pcr.provider_id,
                pb.name AS provider_name,
                pb.slug AS provider_slug,
                pcr.canonical_model_id,
                COALESCE(
                    MAX(NULLIF(btrim(vm.capabilities->'catalog'->>'name'), '')),
                    MAX(NULLIF(btrim(a.provider_model), '')),
                    MAX(NULLIF(btrim(vm.upstream_model), '')),
                    pcr.canonical_model_id
                ) AS display_name,
                pcr.actual_vendor_id,
                COALESCE(pcr.actual_key_ordinal, v_act.key_ordinal) AS actual_key_ordinal,
                v_act.credential_hint AS actual_credential_hint,
                to_char(COALESCE(pcr.actual_vendor_created_at, v_act.created_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS actual_created_at,
                pcr.attributed_vendor_id,
                COALESCE(pcr.attributed_key_ordinal, v_attr.key_ordinal) AS attributed_key_ordinal,
                v_attr.credential_hint AS attributed_credential_hint,
                to_char(COALESCE(pcr.attributed_vendor_created_at, v_attr.created_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS attributed_created_at,
                pcr.status,
                pcr.reason,
                COUNT(*)::bigint AS affected_requests,
                COALESCE(SUM(COALESCE(pcr.customer_charge_nanos, 0)), 0)::bigint AS total_customer_charge_nanos,
                MAX(COALESCE(pcr.customer_charge_currency, pe.currency, por.currency)) AS customer_charge_currency,
                to_char(MAX(pcr.detected_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.MS"Z"') AS latest_detected_at,
                (
                    SELECT COUNT(*)::bigint
                    FROM provider_attempt_offers pao2
                    JOIN attempts a2 ON a2.id = pao2.attempt_id
                    WHERE pao2.provider_id = pcr.provider_id
                      AND a2.execution = 'confirmed_completed'
                ) AS provider_completed_requests
            FROM provider_cost_reconciliations pcr
            JOIN attempts a ON a.id = pcr.attempt_id
            JOIN provider_businesses pb ON pb.id = pcr.provider_id
            LEFT JOIN vendors v_act ON v_act.id = pcr.actual_vendor_id
            LEFT JOIN vendors v_attr ON v_attr.id = pcr.attributed_vendor_id
            LEFT JOIN vendor_models vm ON vm.alias = pcr.model_alias
            LEFT JOIN provider_earnings pe ON pe.attempt_id = pcr.attempt_id
            LEFT JOIN provider_attempt_offers pao ON pao.attempt_id = pcr.attempt_id
            LEFT JOIN provider_offer_revisions por ON por.id = pao.revision_id
            WHERE ($1::uuid IS NULL OR pcr.provider_id = $1)
              AND pcr.status = 'pending_reconciliation'
              AND ($2::text IS NULL OR COALESCE(pcr.customer_charge_currency, pe.currency, por.currency) = $2)
              AND ($3::text IS NULL OR COALESCE(a.dispatched_at, a.created_at) >= $3::timestamptz)
              AND ($4::text IS NULL OR COALESCE(a.dispatched_at, a.created_at) < $4::timestamptz)
              AND (
                  a.execution NOT IN ('not_sent', 'confirmed_not_executed')
                  OR pe.attempt_id IS NOT NULL
                  OR EXISTS (SELECT 1 FROM cost_entries ce WHERE ce.attempt_id = pcr.attempt_id)
                  OR EXISTS (SELECT 1 FROM customer_charges cc WHERE cc.attempt_id = pcr.attempt_id)
                  OR EXISTS (SELECT 1 FROM customer_media_charges cmc WHERE cmc.attempt_id = pcr.attempt_id)
              )
            GROUP BY
                pcr.provider_id,
                pb.name,
                pb.slug,
                pcr.canonical_model_id,
                pcr.actual_vendor_id,
                COALESCE(pcr.actual_key_ordinal, v_act.key_ordinal),
                v_act.credential_hint,
                COALESCE(pcr.actual_vendor_created_at, v_act.created_at),
                pcr.attributed_vendor_id,
                COALESCE(pcr.attributed_key_ordinal, v_attr.key_ordinal),
                v_attr.credential_hint,
                COALESCE(pcr.attributed_vendor_created_at, v_attr.created_at),
                pcr.status,
                pcr.reason
            ORDER BY MAX(pcr.detected_at) DESC, pcr.canonical_model_id ASC
            LIMIT 50
            "#,
        )
        .bind(provider_id)
        .bind(currency)
        .bind(from_rfc3339)
        .bind(until_rfc3339)
        .fetch_all(&mut **tx)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| {
                json!({
                    "provider_id": r.get::<Uuid, _>("provider_id"),
                    "provider_name": r.get::<String, _>("provider_name"),
                    "provider_slug": r.get::<String, _>("provider_slug"),
                    "canonical_model_id": r.get::<String, _>("canonical_model_id"),
                    "display_name": r.get::<String, _>("display_name"),
                    "actual_vendor_id": r.get::<Uuid, _>("actual_vendor_id"),
                    "actual_key_ordinal": r.get::<Option<i32>, _>("actual_key_ordinal"),
                    "actual_credential_hint": r.get::<Option<String>, _>("actual_credential_hint"),
                    "actual_created_at": r.get::<Option<String>, _>("actual_created_at"),
                    "attributed_vendor_id": r.get::<Uuid, _>("attributed_vendor_id"),
                    "attributed_key_ordinal": r.get::<Option<i32>, _>("attributed_key_ordinal"),
                    "attributed_credential_hint": r.get::<Option<String>, _>("attributed_credential_hint"),
                    "attributed_created_at": r.get::<Option<String>, _>("attributed_created_at"),
                    "status": r.get::<String, _>("status"),
                    "reason": r.get::<String, _>("reason"),
                    "affected_requests": r.get::<i64, _>("affected_requests"),
                    "total_customer_charge_nanos": r.get::<i64, _>("total_customer_charge_nanos").to_string(),
                    "customer_charge_currency": r.get::<Option<String>, _>("customer_charge_currency"),
                    "customer_charge_unchanged": true,
                    "latest_detected_at": r.get::<Option<String>, _>("latest_detected_at"),
                    "provider_completed_requests": r.get::<i64, _>("provider_completed_requests"),
                })
            })
            .collect())
    }

    /// Resolve the exact UTC RFC3339 timestamp for the start of next calendar month
    /// (`YYYY-MM-01 00:00:00`) in `tz_name` using PostgreSQL's authoritative server clock
    /// and calendar (including Dec -> Jan year rollover and time zone rules — AF1 253–254).
    /// Returns `(rfc3339_utc, local_yyyy_mm_dd)`.
    pub async fn resolve_next_month_start_in_timezone(
        &self,
        tz_name: &str,
    ) -> Result<(String, String), StoreError> {
        let safe_tz = if tz_name.trim().is_empty() || tz_name.len() > 64 {
            "UTC"
        } else {
            tz_name.trim()
        };
        let row: (String, String) = sqlx::query_as(
            r#"
            WITH target AS (
                SELECT (date_trunc('month', statement_timestamp() AT TIME ZONE $1) + interval '1 month') AS local_start
            )
            SELECT
                to_char((local_start AT TIME ZONE $1) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS utc_rfc3339,
                to_char(local_start, 'YYYY-MM-DD') AS local_date
            FROM target
            "#,
        )
        .bind(safe_tz)
        .fetch_one(&self.pool)
        .await?;
        Ok(row)
    }

    /// Resolve an explicit `YYYY-MM-DD` calendar date at `00:00:00` in `tz_name` to UTC RFC3339
    /// and check whether it is strictly in the future relative to the server clock (AF1 253–254).
    pub async fn resolve_calendar_date_in_timezone(
        &self,
        yyyy_mm_dd: &str,
        tz_name: &str,
    ) -> Result<Option<(String, bool)>, StoreError> {
        let safe_tz = if tz_name.trim().is_empty() || tz_name.len() > 64 {
            "UTC"
        } else {
            tz_name.trim()
        };
        let res = sqlx::query_as::<_, (String, bool)>(
            r#"
            WITH target AS (
                SELECT (($1::date::timestamp) AT TIME ZONE $2) AS instant_utc
            )
            SELECT
                to_char(instant_utc AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS utc_rfc3339,
                (instant_utc > statement_timestamp()) AS is_future
            FROM target
            "#,
        )
        .bind(yyyy_mm_dd)
        .bind(safe_tz)
        .fetch_optional(&self.pool)
        .await;
        match res {
            Ok(opt) => Ok(opt),
            Err(_) => Ok(None),
        }
    }

    /// Resolve the exact UTC RFC3339 exclusive end timestamp for the end of `this month`
    /// (`months_ahead = 0`) or `next month` (`months_ahead = 1`) in `tz_name` using
    /// PostgreSQL's authoritative server clock and calendar (AF1 End dates and periods).
    /// Returns `(exclusive_end_utc_rfc3339, inclusive_last_local_date_yyyy_mm_dd)`.
    /// Example in Dec 2026 with `months_ahead = 1`: `("2027-02-01T00:00:00Z", "2027-01-31")`.
    pub async fn resolve_month_end_exclusive_in_timezone(
        &self,
        months_ahead: i32,
        tz_name: &str,
    ) -> Result<(String, String), StoreError> {
        let safe_tz = if tz_name.trim().is_empty() || tz_name.len() > 64 {
            "UTC"
        } else {
            tz_name.trim()
        };
        let exclusive_offset_months = months_ahead.clamp(0, 24) + 1;
        let row: (String, String) = sqlx::query_as(
            r#"
            WITH target AS (
                SELECT (date_trunc('month', statement_timestamp() AT TIME ZONE $1) + make_interval(months => $2)) AS local_excl_end
            )
            SELECT
                to_char((local_excl_end AT TIME ZONE $1) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS utc_rfc3339,
                to_char((local_excl_end - interval '1 day'), 'YYYY-MM-DD') AS inclusive_last_date
            FROM target
            "#,
        )
        .bind(safe_tz)
        .bind(exclusive_offset_months)
        .fetch_one(&self.pool)
        .await?;
        Ok(row)
    }

    /// Resolve an explicit end calendar date `YYYY-MM-DD` in `tz_name` to an exclusive UTC
    /// RFC3339 boundary plus its inclusive final calendar day (AF1 End dates and periods).
    /// When `inclusive = true`, `2027-01-31` becomes exclusive `2027-02-01T00:00:00Z` with
    /// inclusive display `2027-01-31`. Returns `Some((exclusive_utc, inclusive_local_date, is_future))`.
    pub async fn resolve_calendar_end_date_in_timezone(
        &self,
        yyyy_mm_dd: &str,
        inclusive: bool,
        tz_name: &str,
    ) -> Result<Option<(String, String, bool)>, StoreError> {
        let safe_tz = if tz_name.trim().is_empty() || tz_name.len() > 64 {
            "UTC"
        } else {
            tz_name.trim()
        };
        let res = sqlx::query_as::<_, (String, String, bool)>(
            r#"
            WITH target AS (
                SELECT
                    CASE
                        WHEN $3 THEN ($1::date + interval '1 day')::timestamp
                        ELSE ($1::date)::timestamp
                    END AS local_excl_end
            )
            SELECT
                to_char((local_excl_end AT TIME ZONE $2) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS utc_rfc3339,
                to_char((local_excl_end - interval '1 day'), 'YYYY-MM-DD') AS inclusive_last_date,
                ((local_excl_end AT TIME ZONE $2) > statement_timestamp()) AS is_future
            FROM target
            "#,
        )
        .bind(yyyy_mm_dd)
        .bind(safe_tz)
        .bind(inclusive)
        .fetch_optional(&self.pool)
        .await;
        match res {
            Ok(opt) => Ok(opt),
            Err(_) => Ok(None),
        }
    }

    /// Read the currently active credential revision for a vendor connection.
    pub async fn vendor_credential_effective_revision(
        &self,
        vendor_id: Uuid,
    ) -> Result<Option<i64>, StoreError> {
        let rev: Option<i64> = sqlx::query_scalar(
            "SELECT credential_effective_revision FROM vendors WHERE id = $1",
        )
        .bind(vendor_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(rev)
    }

    /// Resolve the SINGLE currently effective procurement term for
    /// `(provider_id, account_scope_key, canonical_model_id, upstream_model)` at `now`.
    /// Strict isolation:
    /// - Only considers terms bound to the EXACT `account_scope_key` (never leaking
    ///   across unverified or distinct accounts).
    /// - Strictly enforces `effective_from <= now` AND `(effective_until IS NULL OR effective_until > now)`.
    /// - Resolves deterministic precedence: exact model scope (3) > family scope (2) > explicit account-wide (1),
    ///   then highest `version`.
    pub async fn resolve_effective_procurement_term(
        &self,
        provider_id: Uuid,
        account_scope_key: &str,
        canonical_model_id: &str,
        upstream_model: &str,
        is_standard_text: bool,
    ) -> Result<Option<ProviderProcurementTerms>, StoreError> {
        let sql = format!(
            r#"
            SELECT {SELECT_TERMS_COLS}
            FROM provider_procurement_terms
            WHERE provider_id = $1
              AND account_scope_key = $2
              AND status = 'active'
              AND effective_from <= statement_timestamp()
              AND (effective_until IS NULL OR effective_until > statement_timestamp())
            ORDER BY version DESC
            "#
        );
        let rows = sqlx::query(&sql)
            .bind(provider_id)
            .bind(account_scope_key)
            .fetch_all(&self.pool)
            .await?;

        let mut best: Option<(u8, i64, ProviderProcurementTerms)> = None;
        for row in &rows {
            let term = row_to_terms(row);
            let rank = term_scope_match_rank(
                &term.model_scope,
                canonical_model_id,
                upstream_model,
                is_standard_text,
            );
            if rank == 0 {
                continue;
            }
            let replace = match &best {
                None => true,
                Some((best_rank, best_ver, _)) => {
                    rank > *best_rank || (rank == *best_rank && term.version > *best_ver)
                }
            };
            if replace {
                let ver = term.version;
                best = Some((rank, ver, term));
            }
        }
        Ok(best.map(|(_, _, term)| term))
    }

    /// Resolve an explicit inclusive calendar month range `[start_month..=end_month]`
    /// in `year` within `tz_name` using PostgreSQL's authoritative calendar (AH1 264–265).
    /// Returns `(start_utc_rfc3339, start_local_yyyy_mm_dd, end_exclusive_utc_rfc3339, end_inclusive_local_yyyy_mm_dd)`.
    pub async fn resolve_month_range_in_timezone(
        &self,
        year: i32,
        start_month: i32,
        end_month: i32,
        tz_name: &str,
    ) -> Result<Option<(String, String, String, String)>, StoreError> {
        if !(2020..=2100).contains(&year)
            || !(1..=12).contains(&start_month)
            || !(1..=12).contains(&end_month)
            || end_month < start_month
        {
            return Ok(None);
        }
        let safe_tz = if tz_name.trim().is_empty() || tz_name.len() > 64 {
            "UTC"
        } else {
            tz_name.trim()
        };
        let row: Option<(String, String, String, String)> = sqlx::query_as(
            r#"
            WITH bounds AS (
                SELECT
                    make_timestamp($1, $2, 1, 0, 0, 0) AS local_start,
                    (make_timestamp($1, $3, 1, 0, 0, 0) + interval '1 month') AS local_end_excl
            )
            SELECT
                to_char((local_start AT TIME ZONE $4) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                to_char(local_start, 'YYYY-MM-DD'),
                to_char((local_end_excl AT TIME ZONE $4) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"'),
                to_char(local_end_excl - interval '1 day', 'YYYY-MM-DD')
            FROM bounds
            "#,
        )
        .bind(year)
        .bind(start_month)
        .bind(end_month)
        .bind(safe_tz)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    /// Persist an incomplete or unresolved procurement clause strictly as a durable
    /// `status = 'draft'` without modifying, truncating, or superseding any active or
    /// scheduled agreement, offer, retail tariff, or model readiness state (AH1 .98 / 262–263).
    pub async fn save_provider_procurement_terms_draft(
        &self,
        provider_id: Uuid,
        input: NewProviderProcurementTerms,
    ) -> Result<Option<ProviderProcurementTerms>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM provider_businesses WHERE id = $1 AND deleted_at IS NULL FOR UPDATE)",
        )
        .bind(provider_id)
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Ok(None);
        }

        if let Some(ref idem_key) = input.idempotency_key {
            let existing_sql = format!(
                r#"
                SELECT {SELECT_TERMS_COLS}
                FROM provider_procurement_terms
                WHERE provider_id = $1 AND idempotency_key = $2
                LIMIT 1
                "#
            );
            if let Some(existing_row) = sqlx::query(&existing_sql)
                .bind(provider_id)
                .bind(idem_key)
                .fetch_optional(&mut *tx)
                .await?
            {
                crate::commit_tx(tx).await?;
                return Ok(Some(row_to_terms(&existing_row)));
            }
        }

        // Supersede ONLY earlier drafts on the exact same account_scope_key (never active/scheduled!).
        sqlx::query(
            r#"
            UPDATE provider_procurement_terms
            SET status = 'superseded'
            WHERE provider_id = $1
              AND account_scope_key = $2
              AND status = 'draft'
            "#,
        )
        .bind(provider_id)
        .bind(&input.account_scope_key)
        .execute(&mut *tx)
        .await?;

        let next_version: i64 = sqlx::query_scalar(
            r#"
            SELECT COALESCE(MAX(version), 0) + 1
            FROM provider_procurement_terms
            WHERE provider_id = $1
              AND account_scope_key = $2
              AND scope_key = $3
            "#,
        )
        .bind(provider_id)
        .bind(&input.account_scope_key)
        .bind(&input.scope_key)
        .fetch_one(&mut *tx)
        .await?;

        let id = Uuid::new_v4();
        let insert_sql = format!(
            r#"
            INSERT INTO provider_procurement_terms (
                id,
                provider_id,
                account_scope_key,
                account_verified,
                scope_key,
                version,
                status,
                basis_kind,
                currency,
                discount_bps,
                fixed_prompt_rate,
                fixed_completion_rate,
                fixed_cached_prompt_rate,
                fixed_cache_write_prompt_rate,
                fixed_reasoning_completion_rate,
                model_scope,
                pricing_mode,
                effective_from,
                effective_until,
                source_timezone,
                clause_text,
                parsed_summary,
                monthly_minimum_spend_nanos,
                monthly_minimum_currency,
                monthly_minimum_basis,
                unresolved_qualifiers,
                idempotency_key,
                authorized_by_actor
            )
            VALUES (
                $1, $2, $3, $4, $5, $6, 'draft', $7, $8, $9,
                $10, $11, $12, $13, $14,
                $15, $16,
                COALESCE($17::timestamptz, statement_timestamp()),
                $18::timestamptz,
                $19, $20, $21, $22, $23, $24, $25, $26, $27
            )
            RETURNING {SELECT_TERMS_COLS}
            "#
        );
        let safe_basis = if matches!(
            input.basis_kind.as_str(),
            "discount_off_official"
                | "official_list"
                | "fixed_net_rate"
                | "internal_operating"
                | "unresolved_draft"
        ) {
            input.basis_kind.as_str()
        } else {
            "unresolved_draft"
        };
        let safe_discount = if matches!(safe_basis, "fixed_net_rate" | "internal_operating") {
            None
        } else {
            input.discount_bps
        };
        let row = sqlx::query(&insert_sql)
            .bind(id)
            .bind(provider_id)
            .bind(&input.account_scope_key)
            .bind(input.account_verified)
            .bind(&input.scope_key)
            .bind(next_version)
            .bind(safe_basis)
            .bind(&input.currency)
            .bind(safe_discount)
            .bind(input.fixed_prompt_rate)
            .bind(input.fixed_completion_rate)
            .bind(input.fixed_cached_prompt_rate)
            .bind(input.fixed_cache_write_prompt_rate)
            .bind(input.fixed_reasoning_completion_rate)
            .bind(&input.model_scope)
            .bind(&input.pricing_mode)
            .bind(input.effective_from_rfc3339.as_deref())
            .bind(input.effective_until_rfc3339.as_deref())
            .bind(&input.source_timezone)
            .bind(&input.clause_text)
            .bind(&input.parsed_summary)
            .bind(input.monthly_minimum_spend_nanos)
            .bind(input.monthly_minimum_currency.as_deref())
            .bind(input.monthly_minimum_basis.as_deref())
            .bind(&input.unresolved_qualifiers)
            .bind(input.idempotency_key.as_deref())
            .bind(&input.authorized_by_actor)
            .fetch_one(&mut *tx)
            .await?;

        crate::commit_tx(tx).await?;
        Ok(Some(row_to_terms(&row)))
    }

    /// Reconcile account-level monthly minimum commitments ONCE per
    /// `(account_scope_key, billing_month, currency)` across ALL models and
    /// ALL credentials belonging to that verified account (AH1 264–265).
    /// Strictly administrator-only; NEVER exposed to customer bills or endpoints.
    pub async fn account_monthly_minimum_reconciliations(
        &self,
        provider_id: Uuid,
    ) -> Result<Vec<Value>, StoreError> {
        let sql = format!(
            r#"
            SELECT {SELECT_TERMS_COLS}
            FROM provider_procurement_terms
            WHERE provider_id = $1
              AND status = 'active'
              AND monthly_minimum_spend_nanos IS NOT NULL
              AND monthly_minimum_basis = 'post_discount_account_aggregate'
            ORDER BY effective_from DESC, version DESC
            "#
        );
        let term_rows = sqlx::query(&sql)
            .bind(provider_id)
            .fetch_all(&self.pool)
            .await?;
        if term_rows.is_empty() {
            return Ok(Vec::new());
        }

        let mut results = Vec::new();
        for term_row in term_rows {
            let term = row_to_terms(&term_row);
            let Some(min_nanos) = term.monthly_minimum_spend_nanos else {
                continue;
            };
            let min_currency = term
                .monthly_minimum_currency
                .clone()
                .unwrap_or_else(|| term.currency.clone());
            let tz = if term.source_timezone.trim().is_empty() || term.source_timezone.len() > 64 {
                "UTC"
            } else {
                term.source_timezone.trim()
            };

            // AK1 .102 (273–275): Enumerate ONLY contractual months that have ALREADY STARTED
            // in the authoritative contract timezone (`local_month <= current_month_in_tz`).
            // NEVER issue reconciliations, shortfalls, or debts for future months!
            let month_rows = sqlx::query(
                r#"
                WITH clock AS (
                    SELECT
                        statement_timestamp() AS now_ts,
                        date_trunc('month', (statement_timestamp() AT TIME ZONE $4)) AS current_m,
                        to_char(statement_timestamp() AT TIME ZONE $4, 'YYYY-MM-DD') AS as_of_contract_date
                ),
                bounds AS (
                    SELECT
                        date_trunc('month', ($2::timestamptz AT TIME ZONE $4)) AS start_m,
                        LEAST(
                            clock.current_m,
                            CASE
                                WHEN $3::timestamptz IS NOT NULL THEN date_trunc('month', (($3::timestamptz - interval '1 microsecond') AT TIME ZONE $4))
                                ELSE clock.current_m
                            END
                        ) AS last_m,
                        clock.now_ts,
                        clock.as_of_contract_date
                    FROM clock
                ),
                months AS (
                    SELECT
                        generate_series(bounds.start_m, bounds.last_m, interval '1 month') AS local_month,
                        bounds.now_ts,
                        bounds.as_of_contract_date
                    FROM bounds
                    WHERE bounds.last_m >= bounds.start_m
                ),
                account_vendors AS (
                    SELECT v.id
                    FROM vendors v
                    JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
                    WHERE own.provider_id = $1
                      AND (
                          $5 LIKE 'acct:%'
                          OR ($5 = 'vendor:' || v.id::text || ':rev:' || v.credential_effective_revision::text)
                          OR ($5 LIKE 'vendor:' || v.id::text || ':rev:%')
                      )
                )
                SELECT
                    to_char(m.local_month, 'YYYY-MM') AS billing_month,
                    to_char((m.local_month AT TIME ZONE $4) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS period_start,
                    to_char(((m.local_month + interval '1 month') AT TIME ZONE $4) AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS period_end,
                    ((m.local_month + interval '1 month') AT TIME ZONE $4) <= m.now_ts AS period_closed,
                    m.as_of_contract_date,
                    COALESCE((
                        SELECT SUM(pe.amount_nanos)::bigint
                        FROM provider_earnings pe
                        JOIN attempts a ON a.id = pe.attempt_id
                        JOIN managed_attempt_routes mar ON mar.attempt_id = a.id
                        JOIN account_vendors av ON av.id = mar.vendor_id
                        WHERE pe.provider_id = $1
                          AND pe.currency = $6
                          AND COALESCE(a.dispatched_at, a.created_at) >= GREATEST($2::timestamptz, (m.local_month AT TIME ZONE $4))
                          AND COALESCE(a.dispatched_at, a.created_at) < LEAST(COALESCE($3::timestamptz, 'infinity'::timestamptz), ((m.local_month + interval '1 month') AT TIME ZONE $4))
                          AND NOT EXISTS (
                              SELECT 1 FROM provider_cost_reconciliations pcr
                              WHERE pcr.attempt_id = pe.attempt_id
                                AND pcr.status = 'pending_reconciliation'
                          )
                    ), 0)::bigint AS eligible_spend_nanos,
                    (
                        SELECT COUNT(*)::bigint
                        FROM provider_cost_reconciliations pcr
                        JOIN attempts a ON a.id = pcr.attempt_id
                        JOIN account_vendors av ON av.id = pcr.actual_vendor_id
                        WHERE pcr.provider_id = $1
                          AND pcr.status = 'pending_reconciliation'
                          AND COALESCE(a.dispatched_at, a.created_at) >= GREATEST($2::timestamptz, (m.local_month AT TIME ZONE $4))
                          AND COALESCE(a.dispatched_at, a.created_at) < LEAST(COALESCE($3::timestamptz, 'infinity'::timestamptz), ((m.local_month + interval '1 month') AT TIME ZONE $4))
                    ) AS pending_reconciliation_count
                FROM months m
                WHERE (m.local_month AT TIME ZONE $4) <= m.now_ts
                  AND $2::timestamptz <= m.now_ts
                ORDER BY m.local_month ASC
                LIMIT 24
                "#,
            )
            .bind(provider_id)
            .bind(&term.effective_from)
            .bind(term.effective_until.as_deref())
            .bind(tz)
            .bind(&term.account_scope_key)
            .bind(&min_currency)
            .fetch_all(&self.pool)
            .await?;

            for mr in month_rows {
                let spend: i64 = mr.get("eligible_spend_nanos");
                let pending_rec: i64 = mr.get("pending_reconciliation_count");
                let closed: bool = mr.get("period_closed");
                let as_of_contract_date: String = mr.get("as_of_contract_date");
                // AK1 .102 (274–275): NEVER emit an early shortfall or payable top-up before
                // the contractual month has closed AND all underlying records are reconciled!
                let finalized = closed && pending_rec == 0;
                let shortfall = (min_nanos - spend).max(0);
                let effective_payable = spend.max(min_nanos);
                let status = if pending_rec > 0 {
                    "pending_reconciliation"
                } else if closed {
                    "final_reconciled"
                } else {
                    "in_progress"
                };
                results.push(json!({
                    "term_id": term.id,
                    "term_version": term.version,
                    "account_scope_key": term.account_scope_key,
                    "billing_month": mr.get::<String, _>("billing_month"),
                    "period_start": mr.get::<String, _>("period_start"),
                    "period_end": mr.get::<String, _>("period_end"),
                    "source_timezone": tz,
                    "as_of_contract_date": as_of_contract_date,
                    "currency": min_currency,
                    "basis": "post_discount_account_aggregate",
                    "minimum_spend_nanos": min_nanos.to_string(),
                    "eligible_discounted_spend_nanos": spend.to_string(),
                    "shortfall_nanos": if finalized { json!(shortfall.to_string()) } else { Value::Null },
                    "effective_payable_nanos": if finalized { json!(effective_payable.to_string()) } else { Value::Null },
                    "met_minimum": finalized && spend >= min_nanos,
                    "period_closed": closed,
                    "pending_reconciliation_count": pending_rec,
                    "status": status,
                }));
            }
        }
        Ok(results)
    }

    /// Return all active and historical versioned procurement terms for `provider_id`.
    pub async fn list_provider_procurement_terms(
        &self,
        provider_id: Uuid,
    ) -> Result<Vec<ProviderProcurementTerms>, StoreError> {
        let sql = format!(
            r#"
            SELECT {SELECT_TERMS_COLS}
            FROM provider_procurement_terms
            WHERE provider_id = $1
            ORDER BY effective_from DESC, version DESC
            LIMIT 100
            "#
        );
        let rows = sqlx::query(&sql)
            .bind(provider_id)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.iter().map(row_to_terms).collect())
    }

    /// Atomically persist a new authorized account-scoped procurement terms version
    /// without prematurely invalidating today's rates or clobbering unrelated scopes/accounts:
    /// - Locks the provider row.
    /// - For the SAME `(provider_id, account_scope_key, scope_key)` only:
    ///   - Any existing active term starting at or after the new `effective_from` is marked `'superseded'`.
    ///   - Any existing active term starting BEFORE the new `effective_from` whose `effective_until`
    ///     is NULL or extends past the new `effective_from` has its `effective_until` truncated to
    ///     the new `effective_from`, keeping today's rates live until the scheduled cutover!
    /// - Inserts the new version and wakes matching awaiting-pricing models if immediately effective.
    pub async fn save_provider_procurement_terms(
        &self,
        provider_id: Uuid,
        input: NewProviderProcurementTerms,
    ) -> Result<Option<ProviderProcurementTerms>, StoreError> {
        if matches!(
            input.basis_kind.as_str(),
            "fixed_net_rate" | "internal_operating"
        ) && input.discount_bps.is_some()
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM provider_businesses WHERE id = $1 AND deleted_at IS NULL FOR UPDATE)",
        )
        .bind(provider_id)
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Ok(None);
        }

        // Idempotent reconciliation on lost response / retry (Q1 166–167):
        // never post a second agreement when the original Idempotency-Key already committed.
        if let Some(ref idem_key) = input.idempotency_key {
            let existing_sql = format!(
                r#"
                SELECT {SELECT_TERMS_COLS}
                FROM provider_procurement_terms
                WHERE provider_id = $1 AND idempotency_key = $2
                LIMIT 1
                "#
            );
            if let Some(existing_row) = sqlx::query(&existing_sql)
                .bind(provider_id)
                .bind(idem_key)
                .fetch_optional(&mut *tx)
                .await?
            {
                crate::commit_tx(tx).await?;
                return Ok(Some(row_to_terms(&existing_row)));
            }
        }

        let next_version: i64 = sqlx::query_scalar(
            r#"
            SELECT COALESCE(MAX(version), 0) + 1
            FROM provider_procurement_terms
            WHERE provider_id = $1
              AND account_scope_key = $2
              AND scope_key = $3
            "#,
        )
        .bind(provider_id)
        .bind(&input.account_scope_key)
        .bind(&input.scope_key)
        .fetch_one(&mut *tx)
        .await?;

        // Compute ONE shared effective_from timestamp inside this transaction so all
        // interval checks, boundary caps, and the insert share the exact same instant
        // with zero gap or clock skew (.64).
        let eff_from_iso: String = sqlx::query_scalar(
            "SELECT to_char(COALESCE($1::timestamptz, statement_timestamp()) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
        )
        .bind(input.effective_from_rfc3339.as_deref())
        .fetch_one(&mut *tx)
        .await?;

        // Find the earliest already-scheduled future term strictly after eff_from on the
        // SAME (provider_id, account_scope_key, scope_key).
        let next_scheduled_start: Option<String> = sqlx::query_scalar(
            r#"
            SELECT to_char(effective_from AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"')
            FROM provider_procurement_terms
            WHERE provider_id = $1
              AND account_scope_key = $2
              AND scope_key = $3
              AND status = 'active'
              AND effective_from > $4::timestamptz
            ORDER BY effective_from ASC
            LIMIT 1
            "#,
        )
        .bind(provider_id)
        .bind(&input.account_scope_key)
        .bind(&input.scope_key)
        .bind(&eff_from_iso)
        .fetch_optional(&mut *tx)
        .await?;

        // Resolve the effective_until boundary cleanly:
        // - If caller left effective_until open (None) and a future scheduled contract already
        //   exists on this account+scope, cap the new term at that future boundary so a
        //   current-period correction NEVER overwrites or cancels scheduled future rates (.64).
        // - If caller explicitly supplied an effective_until that crosses into an existing
        //   future scheduled term (overlap ambiguity), reject with Conflict for reconciliation.
        let resolved_eff_until: Option<String> = match (&input.effective_until_rfc3339, &next_scheduled_start) {
            (None, Some(next_start)) => Some(next_start.clone()),
            (None, None) => None,
            (Some(explicit_end), Some(next_start)) => {
                let crosses_future: bool = sqlx::query_scalar(
                    "SELECT $1::timestamptz > $2::timestamptz",
                )
                .bind(explicit_end.as_str())
                .bind(next_start.as_str())
                .fetch_one(&mut *tx)
                .await?;
                if crosses_future {
                    return Err(StoreError::Conflict);
                }
                Some(explicit_end.clone())
            }
            (Some(explicit_end), None) => Some(explicit_end.clone()),
        };

        // Supersede ONLY same-account, same-scope active terms that start at the exact same
        // instant `eff_from` (never touching non-overlapping future scheduled contracts!).
        sqlx::query(
            r#"
            UPDATE provider_procurement_terms
            SET status = 'superseded'
            WHERE provider_id = $1
              AND account_scope_key = $2
              AND scope_key = $3
              AND status = 'active'
              AND effective_from = $4::timestamptz
            "#,
        )
        .bind(provider_id)
        .bind(&input.account_scope_key)
        .bind(&input.scope_key)
        .bind(&eff_from_iso)
        .execute(&mut *tx)
        .await?;

        // Retire any pending draft on this same account_scope_key now that an active
        // agreement is being authorized (AH1 263 -> 265).
        sqlx::query(
            r#"
            UPDATE provider_procurement_terms
            SET status = 'superseded'
            WHERE provider_id = $1
              AND account_scope_key = $2
              AND status = 'draft'
            "#,
        )
        .bind(provider_id)
        .bind(&input.account_scope_key)
        .execute(&mut *tx)
        .await?;

        // Capture any continuing prior active term on the same `(account_scope_key, scope_key)`
        // whose original effective window extends PAST our new bounded `resolved_eff_until`
        // so that a bounded temporary exception (e.g., Jan–Mar 2027 80% + monthly minimum)
        // preserves the independent continuing baseline resumption (e.g., Apr 2027 90%, AH1 264–265).
        let continuing_baseline_after_end: Option<ProviderProcurementTerms> =
            if let Some(ref bounded_end) = resolved_eff_until {
                let prior_sql = format!(
                    r#"
                    SELECT {SELECT_TERMS_COLS}
                    FROM provider_procurement_terms
                    WHERE provider_id = $1
                      AND account_scope_key = $2
                      AND scope_key = $3
                      AND status = 'active'
                      AND effective_from < $4::timestamptz
                      AND (effective_until IS NULL OR effective_until > $5::timestamptz)
                    ORDER BY effective_from DESC, version DESC
                    LIMIT 1
                    FOR UPDATE
                    "#
                );
                sqlx::query(&prior_sql)
                    .bind(provider_id)
                    .bind(&input.account_scope_key)
                    .bind(&input.scope_key)
                    .bind(&eff_from_iso)
                    .bind(bounded_end.as_str())
                    .fetch_optional(&mut *tx)
                    .await?
                    .map(|r| row_to_terms(&r))
            } else {
                None
            };

        // Cap (do NOT supersede!) any earlier active term on the same account+scope whose window
        // extends past `eff_from`, using the exact same `eff_from` timestamp so no gap exists.
        sqlx::query(
            r#"
            UPDATE provider_procurement_terms
            SET effective_until = $4::timestamptz
            WHERE provider_id = $1
              AND account_scope_key = $2
              AND scope_key = $3
              AND status = 'active'
              AND effective_from < $4::timestamptz
              AND (effective_until IS NULL OR effective_until > $4::timestamptz)
            "#,
        )
        .bind(provider_id)
        .bind(&input.account_scope_key)
        .bind(&input.scope_key)
        .bind(&eff_from_iso)
        .execute(&mut *tx)
        .await?;

        let id = Uuid::new_v4();
        let insert_sql = format!(
            r#"
            INSERT INTO provider_procurement_terms (
                id,
                provider_id,
                account_scope_key,
                account_verified,
                scope_key,
                version,
                status,
                basis_kind,
                currency,
                discount_bps,
                fixed_prompt_rate,
                fixed_completion_rate,
                fixed_cached_prompt_rate,
                fixed_cache_write_prompt_rate,
                fixed_reasoning_completion_rate,
                model_scope,
                pricing_mode,
                effective_from,
                effective_until,
                source_timezone,
                clause_text,
                parsed_summary,
                monthly_minimum_spend_nanos,
                monthly_minimum_currency,
                monthly_minimum_basis,
                unresolved_qualifiers,
                idempotency_key,
                authorized_by_actor
            )
            VALUES (
                $1, $2, $3, $4, $5, $6, 'active', $7, $8, $9,
                $10, $11, $12, $13, $14,
                $15, $16,
                $17::timestamptz,
                $18::timestamptz,
                $19, $20, $21, $22, $23, $24, $25, $26, $27
            )
            RETURNING {SELECT_TERMS_COLS}
            "#
        );
        let row = sqlx::query(&insert_sql)
            .bind(id)
            .bind(provider_id)
            .bind(&input.account_scope_key)
            .bind(input.account_verified)
            .bind(&input.scope_key)
            .bind(next_version)
            .bind(&input.basis_kind)
            .bind(&input.currency)
            .bind(input.discount_bps)
            .bind(input.fixed_prompt_rate)
            .bind(input.fixed_completion_rate)
            .bind(input.fixed_cached_prompt_rate)
            .bind(input.fixed_cache_write_prompt_rate)
            .bind(input.fixed_reasoning_completion_rate)
            .bind(&input.model_scope)
            .bind(&input.pricing_mode)
            .bind(&eff_from_iso)
            .bind(resolved_eff_until.as_deref())
            .bind(&input.source_timezone)
            .bind(&input.clause_text)
            .bind(&input.parsed_summary)
            .bind(input.monthly_minimum_spend_nanos)
            .bind(input.monthly_minimum_currency.as_deref())
            .bind(input.monthly_minimum_basis.as_deref())
            .bind(&input.unresolved_qualifiers)
            .bind(input.idempotency_key.as_deref())
            .bind(&input.authorized_by_actor)
            .fetch_one(&mut *tx)
            .await?;

        // If an independent continuing baseline existed past `resolved_eff_until` and no
        // other active agreement already begins at `resolved_eff_until`, preserve its
        // resumption segment automatically without inventing any new rate (AH1 264–265).
        if let (Some(baseline), Some(bounded_end)) =
            (continuing_baseline_after_end, resolved_eff_until.as_deref())
        {
            let already_has_after: bool = sqlx::query_scalar(
                r#"
                SELECT EXISTS(
                    SELECT 1 FROM provider_procurement_terms
                    WHERE provider_id = $1
                      AND account_scope_key = $2
                      AND scope_key = $3
                      AND status = 'active'
                      AND effective_from = $4::timestamptz
                )
                "#,
            )
            .bind(provider_id)
            .bind(&input.account_scope_key)
            .bind(&input.scope_key)
            .bind(bounded_end)
            .fetch_one(&mut *tx)
            .await?;
            if !already_has_after {
                let mut resume_summary = baseline.parsed_summary.clone();
                if let Some(obj) = resume_summary.as_object_mut() {
                    obj.insert("resumed_from_term_id".to_owned(), json!(baseline.id));
                    obj.insert("resumed_after_exception_term_id".to_owned(), json!(id));
                }
                let resume_id = Uuid::new_v4();
                sqlx::query(
                    r#"
                    INSERT INTO provider_procurement_terms (
                        id, provider_id, account_scope_key, account_verified, scope_key,
                        version, status, basis_kind, currency, discount_bps,
                        fixed_prompt_rate, fixed_completion_rate, fixed_cached_prompt_rate,
                        fixed_cache_write_prompt_rate, fixed_reasoning_completion_rate,
                        model_scope, pricing_mode, effective_from, effective_until,
                        source_timezone, clause_text, parsed_summary,
                        monthly_minimum_spend_nanos, monthly_minimum_currency, monthly_minimum_basis,
                        unresolved_qualifiers, authorized_by_actor
                    )
                    VALUES (
                        $1, $2, $3, $4, $5, $6, 'active', $7, $8, $9,
                        $10, $11, $12, $13, $14,
                        $15, $16, $17::timestamptz, $18::timestamptz,
                        $19, $20, $21, $22, $23, $24, $25, $26
                    )
                    "#,
                )
                .bind(resume_id)
                .bind(provider_id)
                .bind(&baseline.account_scope_key)
                .bind(baseline.account_verified)
                .bind(&baseline.scope_key)
                .bind(next_version + 1)
                .bind(&baseline.basis_kind)
                .bind(&baseline.currency)
                .bind(baseline.discount_bps)
                .bind(baseline.fixed_prompt_rate)
                .bind(baseline.fixed_completion_rate)
                .bind(baseline.fixed_cached_prompt_rate)
                .bind(baseline.fixed_cache_write_prompt_rate)
                .bind(baseline.fixed_reasoning_completion_rate)
                .bind(&baseline.model_scope)
                .bind(&baseline.pricing_mode)
                .bind(bounded_end)
                .bind(baseline.effective_until.as_deref())
                .bind(&baseline.source_timezone)
                .bind(&baseline.clause_text)
                .bind(&resume_summary)
                .bind(baseline.monthly_minimum_spend_nanos)
                .bind(baseline.monthly_minimum_currency.as_deref())
                .bind(baseline.monthly_minimum_basis.as_deref())
                .bind(&baseline.unresolved_qualifiers)
                .bind(&baseline.authorized_by_actor)
                .execute(&mut *tx)
                .await?;
            }
        }

        sqlx::query(
            "INSERT INTO provider_audit_events(provider_id, action, resource_id) VALUES($1, 'procurement_terms_authorized', $2)",
        )
        .bind(provider_id)
        .bind(id)
        .execute(&mut *tx)
        .await?;

        // Wake awaiting-pricing models on enabled keys for this provider that fall within
        // the newly effective term's time window (AG1 .96 / 261): transition immediately
        // out of awaiting_pricing/discovered into checking_pricing/checking and clear any
        // stale worker lease so the UI immediately removes the missing-price prompt and the
        // background reconciler activates the offer without waiting for lease expiry.
        let is_effective_now: bool = sqlx::query_scalar(
            "SELECT effective_from <= statement_timestamp() AND (effective_until IS NULL OR effective_until > statement_timestamp()) FROM provider_procurement_terms WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;

        if is_effective_now {
            sqlx::query(
                r#"
                UPDATE vendor_model_readiness r
                SET
                    stage = 'checking_pricing',
                    pricing_status = 'checking',
                    error_code = NULL,
                    pricing_next_check_at = statement_timestamp(),
                    next_check_at = statement_timestamp(),
                    lease_owner = NULL,
                    lease_expires_at = NULL,
                    updated_at = statement_timestamp()
                FROM vendors v
                JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
                WHERE r.vendor_id = v.id
                  AND own.provider_id = $1
                  AND r.provider_id = $1
                  AND v.enabled
                  AND octet_length(v.credential_ciphertext) > 0
                  AND r.credential_version = v.credential_effective_revision
                  AND (
                      $2 LIKE 'acct:%'
                      OR $2 = 'vendor:' || v.id::text || ':rev:' || v.credential_effective_revision::text
                  )
                  AND r.stage IN ('discovered', 'awaiting_pricing', 'checking_pricing', 'pricing_required', 'verification_failed')
                "#,
            )
            .bind(provider_id)
            .bind(&input.account_scope_key)
            .execute(&mut *tx)
            .await?;
        }

        crate::commit_tx(tx).await?;
        Ok(Some(row_to_terms(&row)))
    }

    /// Return current-version discovered models on `provider_id` along with any existing
    /// platform retail standard tariff and active offer so preview & auto-application
    /// preserve existing customer prices without silently raising them.
    pub async fn provider_discovered_models_for_terms(
        &self,
        provider_id: Uuid,
    ) -> Result<Vec<ProviderDiscoveredModelForTerms>, StoreError> {
        let rows = sqlx::query(
            r#"
            SELECT DISTINCT ON (r.vendor_id, r.canonical_model_id, r.upstream_model)
                r.vendor_id,
                r.credential_version,
                r.upstream_model,
                r.canonical_model_id,
                r.display_name,
                r.stage,
                r.pricing_status,
                r.error_code,
                to_char(r.pricing_checked_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS pricing_checked_at,
                to_char(r.pricing_next_check_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS pricing_next_check_at,
                COALESCE(r.pricing_attempt_count, 0) AS pricing_attempt_count,
                ret.currency AS existing_retail_currency,
                (ret.schedule->>'prompt_rate')::bigint AS existing_retail_prompt_rate,
                (ret.schedule->>'completion_rate')::bigint AS existing_retail_completion_rate,
                EXISTS (
                    SELECT 1
                    FROM provider_offers f
                    WHERE f.provider_id = $1
                      AND f.vendor_id = r.vendor_id
                      AND (f.model_alias = COALESCE(r.route_alias, r.canonical_model_id) OR f.model_alias = r.upstream_model)
                      AND f.active
                ) AS has_active_offer
            FROM vendor_model_readiness r
            JOIN vendors v ON v.id = r.vendor_id
            JOIN vendor_supplier_ownership own ON own.vendor_id = v.id AND own.provider_id = $1
            LEFT JOIN LATERAL (
                SELECT h.currency, rev.schedule
                FROM platform_retail_price_heads h
                JOIN platform_retail_standard_revisions rev ON rev.id = h.current_revision
                WHERE h.rate_kind = 'text'
                  AND (h.model_alias = r.canonical_model_id OR h.model_alias = r.upstream_model)
                  AND (
                      NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton)
                      OR EXISTS (SELECT 1 FROM platform_currency pc WHERE pc.singleton AND pc.currency = h.currency)
                  )
                ORDER BY (h.model_alias = r.canonical_model_id) DESC
                LIMIT 1
            ) ret ON TRUE
            WHERE r.provider_id = $1
              AND v.enabled
              AND octet_length(v.credential_ciphertext) > 0
              AND r.credential_version = v.credential_effective_revision
            ORDER BY r.vendor_id, r.canonical_model_id, r.upstream_model, r.updated_at DESC
            "#,
        )
        .bind(provider_id)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| ProviderDiscoveredModelForTerms {
                vendor_id: row.get("vendor_id"),
                credential_version: row.get("credential_version"),
                upstream_model: row.get("upstream_model"),
                canonical_model_id: row.get("canonical_model_id"),
                display_name: row.get("display_name"),
                stage: row.get("stage"),
                pricing_status: row.get("pricing_status"),
                error_code: row.get("error_code"),
                pricing_checked_at: row.get("pricing_checked_at"),
                pricing_next_check_at: row.get("pricing_next_check_at"),
                pricing_attempt_count: row.get("pricing_attempt_count"),
                existing_retail_currency: row.get("existing_retail_currency"),
                existing_retail_prompt_rate: row.get("existing_retail_prompt_rate"),
                existing_retail_completion_rate: row.get("existing_retail_completion_rate"),
                has_active_offer: row.get("has_active_offer"),
            })
            .collect())
    }

    /// Return the latest strictly settled customer billing event per provider (M1 144–145).
    /// Latest settled customer usage event per provider (M1 144–145 / W1 213–214).
    /// Excludes holds, technical probes, and unresolved traffic. Distinguishes actual
    /// settled debit (`amount_nanos > 0` with posted charge entry) from settled $0.00
    /// workspace waiver (`amount_nanos = 0`, `waived: true`).
    /// Contains ONLY customer-safe fields (never upstream cost or margin).
    pub async fn latest_settled_billing_events_by_provider(
        &self,
    ) -> Result<BTreeMap<Uuid, Value>, StoreError> {
        let rows = sqlx::query(
            r#"
            SELECT DISTINCT ON (pao.provider_id)
                pao.provider_id,
                mar.vendor_id,
                v.key_ordinal AS key_ordinal,
                a.public_reference AS attempt_reference,
                pr.name AS workspace_name,
                to_char(c.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS occurred_at,
                COALESCE(
                    CASE
                        WHEN vm.alias IS NOT NULL
                         AND NOT EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = vm.vendor_id)
                         AND NOT (vm.capabilities ? 'video_schema')
                        THEN niu_public_model_id(v.api_base, vm.upstream_model)
                    END,
                    vm.canonical_model_id,
                    a.resource_id
                ) AS model_id,
                c.prompt_tokens,
                c.completion_tokens,
                c.cached_prompt_tokens,
                c.reasoning_completion_tokens,
                c.currency,
                c.amount_nanos::text AS amount_nanos,
                (c.amount_nanos = 0) AS waived
            FROM customer_charges c
            JOIN attempts a ON a.id = c.attempt_id
            JOIN projects pr ON pr.organization_id = a.organization_id AND pr.id = a.project_id
            JOIN provider_attempt_offers pao ON pao.attempt_id = c.attempt_id
            LEFT JOIN managed_attempt_routes mar ON mar.attempt_id = c.attempt_id
            LEFT JOIN customer_balance_entries e
              ON e.attempt_id = c.attempt_id
             AND e.kind = 'charge'
             AND e.amount_nanos = -c.amount_nanos
            LEFT JOIN vendor_models vm ON vm.alias = COALESCE(mar.model_alias, a.resource_id)
            LEFT JOIN vendors v ON v.id = COALESCE(mar.vendor_id, vm.vendor_id)
            WHERE a.execution = 'confirmed_completed'
              AND (
                  (c.amount_nanos > 0 AND e.attempt_id IS NOT NULL)
                  OR c.amount_nanos = 0
              )
            ORDER BY pao.provider_id, c.created_at DESC, c.attempt_id DESC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;

        let mut map = BTreeMap::new();
        for row in rows {
            let pid: Uuid = row.get("provider_id");
            let vendor_id: Option<Uuid> = row.get("vendor_id");
            let key_ordinal: Option<i32> = row.get("key_ordinal");
            let attempt_reference: Option<String> = row.get("attempt_reference");
            let workspace_name: String = row.get("workspace_name");
            let occurred_at: String = row.get("occurred_at");
            let model_id: String = row.get("model_id");
            let prompt_tokens: i64 = row.get("prompt_tokens");
            let completion_tokens: i64 = row.get("completion_tokens");
            let cached_prompt_tokens: Option<i64> = row.get("cached_prompt_tokens");
            let reasoning_completion_tokens: Option<i64> = row.get("reasoning_completion_tokens");
            let currency: String = row.get("currency");
            let amount_nanos: String = row.get("amount_nanos");
            let waived: bool = row.get("waived");
            map.insert(
                pid,
                json!({
                    "vendor_id": vendor_id,
                    "key_ordinal": key_ordinal,
                    "attempt_reference": attempt_reference,
                    "workspace_name": workspace_name,
                    "occurred_at": occurred_at,
                    "model_id": model_id,
                    "prompt_tokens": prompt_tokens,
                    "completion_tokens": completion_tokens,
                    "cached_prompt_tokens": cached_prompt_tokens.unwrap_or(0),
                    "reasoning_completion_tokens": reasoning_completion_tokens.unwrap_or(0),
                    "currency": currency,
                    "amount_nanos": amount_nanos,
                    "waived": waived,
                    "settlement": "settled",
                }),
            );
        }
        Ok(map)
    }

    /// Per-provider account procurement terms summary for `provider_businesses()`.
    pub async fn provider_procurement_terms_summaries(
        &self,
    ) -> Result<BTreeMap<Uuid, Value>, StoreError> {
        let active_rows = sqlx::query(&format!(
            r#"
            SELECT {SELECT_TERMS_COLS}
            FROM provider_procurement_terms
            WHERE status = 'active'
              AND effective_from <= statement_timestamp()
              AND (effective_until IS NULL OR effective_until > statement_timestamp())
            ORDER BY version DESC
            "#
        ))
        .fetch_all(&self.pool)
        .await?;

        let mut active_by_provider: BTreeMap<Uuid, Vec<ProviderProcurementTerms>> = BTreeMap::new();
        for row in active_rows {
            let term = row_to_terms(&row);
            active_by_provider
                .entry(term.provider_id)
                .or_default()
                .push(term);
        }

        let awaiting_rows = sqlx::query(
            r#"
            SELECT
                r.provider_id,
                COUNT(DISTINCT r.canonical_model_id) FILTER (
                    WHERE (
                        r.stage IN ('awaiting_pricing', 'pricing_required')
                        OR r.pricing_status IN ('terms_required', 'no_quote_endpoint')
                    )
                      AND r.pricing_status <> 'awaiting_official_reference'
                      AND COALESCE(r.error_code, '') <> 'awaiting_official_reference_price'
                )::bigint AS awaiting_pricing_models
            FROM vendor_model_readiness r
            JOIN vendors v ON v.id = r.vendor_id
            JOIN vendor_supplier_ownership own ON own.vendor_id = v.id AND own.provider_id = r.provider_id
            WHERE v.enabled
              AND octet_length(v.credential_ciphertext) > 0
              AND r.credential_version = v.credential_effective_revision
            GROUP BY r.provider_id
            "#,
        )
        .fetch_all(&self.pool)
        .await?;

        let mut awaiting_by_provider: BTreeMap<Uuid, i64> = BTreeMap::new();
        for row in awaiting_rows {
            awaiting_by_provider.insert(row.get("provider_id"), row.get("awaiting_pricing_models"));
        }

        // Latest active workspace selling authorization per provider (W1 211: "已授权 Default · 正在验证模型").
        let auth_ws_rows = sqlx::query(
            r#"
            SELECT DISTINCT ON (r.provider_id)
                r.provider_id,
                pr.name AS workspace_name
            FROM vendor_model_readiness r
            JOIN vendors v ON v.id = r.vendor_id
            JOIN vendor_supplier_ownership own ON own.vendor_id = v.id AND own.provider_id = r.provider_id
            JOIN commercial_selling_policies p
              ON p.status = 'active'
             AND p.scope_type = 'workspace'
             AND p.project_id IS NOT NULL
             AND (p.provider_id IS NULL OR p.provider_id = r.provider_id)
             AND p.effective_from <= statement_timestamp()
             AND (p.effective_until IS NULL OR p.effective_until > statement_timestamp())
            JOIN projects pr ON pr.id = p.project_id
            WHERE v.enabled
              AND octet_length(v.credential_ciphertext) > 0
              AND r.credential_version = v.credential_effective_revision
              AND (
                  (p.model_scope->>'kind' = 'models'
                   AND EXISTS (
                       SELECT 1 FROM jsonb_array_elements_text(COALESCE(p.model_scope->'models', '[]'::jsonb)) m(id)
                       WHERE m.id = r.canonical_model_id OR m.id = r.upstream_model
                   ))
                  OR p.model_scope->>'kind' = 'all_discovered_account'
              )
            ORDER BY r.provider_id, p.authorized_at DESC, p.id DESC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;

        let mut auth_ws_by_provider: BTreeMap<Uuid, String> = BTreeMap::new();
        for row in auth_ws_rows {
            auth_ws_by_provider.insert(row.get("provider_id"), row.get("workspace_name"));
        }

        let mut all_ids = std::collections::BTreeSet::new();
        all_ids.extend(active_by_provider.keys().copied());
        all_ids.extend(awaiting_by_provider.keys().copied());
        all_ids.extend(auth_ws_by_provider.keys().copied());

        let mut out = BTreeMap::new();
        for pid in all_ids {
            let active_list = active_by_provider.get(&pid).cloned().unwrap_or_default();
            let primary = active_list.first().cloned();
            let awaiting = awaiting_by_provider.get(&pid).copied().unwrap_or(0);
            let authorized_workspace_name = auth_ws_by_provider.get(&pid).cloned();
            out.insert(
                pid,
                json!({
                    "has_active_terms": !active_list.is_empty(),
                    "active_terms_count": active_list.len(),
                    "active_terms": primary,
                    "awaiting_pricing_models": awaiting,
                    "authorized_workspace_name": authorized_workspace_name,
                }),
            );
        }
        Ok(out)
    }
}
