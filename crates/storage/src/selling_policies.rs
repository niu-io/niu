//! Durable authorized commercial selling policies (R1 / .66 / .59).
//!
//! Enforces one unified pricing and ledger system across all accounts:
//! - Never infers free usage from `unlimited_credit`, local/self-hosted URLs,
//!   personal account kind, ownership, or missing prices.
//! - Workspace waivers (`rule_kind = 'workspace_waiver'`) are strictly scoped
//!   to `(organization_id, project_id)` and only materialize `$0.00` into
//!   `customer_tariffs` when upstream procurement is contractually verified `0/0`
//!   — never creating a globally free `platform_retail_price_heads` entry.
//! - Existing published standard prices and existing customer/workspace tariffs
//!   are never overwritten unless a policy explicitly sets `allow_overwrite_existing`.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::Row;
use uuid::Uuid;

use crate::{Store, StoreError, procurement_terms::term_scope_match_rank};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CommercialSellingPolicy {
    pub id: Uuid,
    pub scope_type: String,
    pub organization_id: Option<Uuid>,
    pub organization_name: Option<String>,
    pub project_id: Option<Uuid>,
    pub project_name: Option<String>,
    pub project_slug: Option<String>,
    pub provider_id: Option<Uuid>,
    pub provider_name: Option<String>,
    pub provider_slug: Option<String>,
    pub account_scope_key: Option<String>,
    pub model_scope_key: String,
    pub model_scope: Value,
    pub rule_kind: String,
    pub currency: String,
    pub fixed_prompt_rate: Option<i64>,
    pub fixed_completion_rate: Option<i64>,
    pub allow_overwrite_existing: bool,
    pub status: String,
    pub version: i64,
    pub effective_from: String,
    pub effective_until: Option<String>,
    pub statement_summary: String,
    pub authorized_by_actor: String,
    pub authorized_at: String,
}

#[derive(Clone, Debug)]
pub struct NewCommercialSellingPolicy {
    pub scope_type: String,
    pub organization_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub provider_id: Option<Uuid>,
    pub account_scope_key: Option<String>,
    pub model_scope_key: String,
    pub model_scope: Value,
    pub rule_kind: String,
    pub currency: String,
    pub fixed_prompt_rate: Option<i64>,
    pub fixed_completion_rate: Option<i64>,
    pub allow_overwrite_existing: bool,
    pub effective_from: Option<String>,
    pub effective_until: Option<String>,
    pub statement_summary: String,
    pub idempotency_key: Option<String>,
    pub authorized_by_actor: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorkspaceSellingTarget {
    pub organization_id: Uuid,
    pub organization_name: String,
    pub project_id: Uuid,
    pub project_name: String,
    pub project_slug: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ModelAwaitingSellingAuthorization {
    pub provider_id: Uuid,
    pub provider_name: String,
    pub provider_slug: String,
    pub vendor_id: Uuid,
    pub credential_version: i64,
    pub upstream_model: String,
    pub canonical_model_id: String,
    pub route_alias: String,
    pub display_name: String,
    pub currency: String,
    pub offer_prompt_rate: i64,
    pub offer_completion_rate: i64,
    pub is_standard_text: bool,
}

fn row_to_selling_policy(r: &sqlx::postgres::PgRow) -> CommercialSellingPolicy {
    CommercialSellingPolicy {
        id: r.get("id"),
        scope_type: r.get("scope_type"),
        organization_id: r.get("organization_id"),
        organization_name: r.get("organization_name"),
        project_id: r.get("project_id"),
        project_name: r.get("project_name"),
        project_slug: r.get("project_slug"),
        provider_id: r.get("provider_id"),
        provider_name: r.get("provider_name"),
        provider_slug: r.get("provider_slug"),
        account_scope_key: r.get("account_scope_key"),
        model_scope_key: r.get("model_scope_key"),
        model_scope: r.get("model_scope"),
        rule_kind: r.get("rule_kind"),
        currency: r.get("currency"),
        fixed_prompt_rate: r.get("fixed_prompt_rate"),
        fixed_completion_rate: r.get("fixed_completion_rate"),
        allow_overwrite_existing: r.get("allow_overwrite_existing"),
        status: r.get("status"),
        version: r.get("version"),
        effective_from: r.get("effective_from"),
        effective_until: r.get("effective_until"),
        statement_summary: r.get("statement_summary"),
        authorized_by_actor: r.get("authorized_by_actor"),
        authorized_at: r.get("authorized_at"),
    }
}

const SELECT_SELLING_POLICY_COLUMNS: &str = r#"
    p.id,
    p.scope_type,
    p.organization_id,
    o.name AS organization_name,
    p.project_id,
    pr.name AS project_name,
    pr.route_slug AS project_slug,
    p.provider_id,
    pb.name AS provider_name,
    pb.slug AS provider_slug,
    p.account_scope_key,
    p.model_scope_key,
    p.model_scope,
    p.rule_kind,
    p.currency,
    p.fixed_prompt_rate,
    p.fixed_completion_rate,
    p.allow_overwrite_existing,
    p.status,
    p.version,
    to_char(p.effective_from AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS effective_from,
    to_char(p.effective_until AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS effective_until,
    p.statement_summary,
    p.authorized_by_actor,
    to_char(p.authorized_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS authorized_at
"#;

impl Store {
    /// Resolve a workspace ID (or single/default workspace) to its verified `(organization_id, project_id)` target.
    pub async fn resolve_workspace_selling_target(
        &self,
        project_id: Uuid,
    ) -> Result<Option<WorkspaceSellingTarget>, StoreError> {
        let row = sqlx::query(
            r#"
            SELECT
                o.id AS organization_id,
                o.name AS organization_name,
                pr.id AS project_id,
                pr.name AS project_name,
                COALESCE(pr.route_slug, '') AS project_slug
            FROM projects pr
            JOIN organizations o ON o.id = pr.organization_id
            WHERE pr.id = $1
            "#,
        )
        .bind(project_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| WorkspaceSellingTarget {
            organization_id: r.get("organization_id"),
            organization_name: r.get("organization_name"),
            project_id: r.get("project_id"),
            project_name: r.get("project_name"),
            project_slug: r.get("project_slug"),
        }))
    }

    /// List available workspaces for administrator selling-policy authorization proposals.
    pub async fn list_workspaces_for_selling_authorization(
        &self,
    ) -> Result<Vec<WorkspaceSellingTarget>, StoreError> {
        let rows = sqlx::query(
            r#"
            SELECT
                o.id AS organization_id,
                o.name AS organization_name,
                pr.id AS project_id,
                pr.name AS project_name,
                COALESCE(pr.route_slug, '') AS project_slug
            FROM projects pr
            JOIN organizations o ON o.id = pr.organization_id
            ORDER BY pr.created_at ASC, pr.id ASC
            LIMIT 100
            "#,
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| WorkspaceSellingTarget {
                organization_id: r.get("organization_id"),
                organization_name: r.get("organization_name"),
                project_id: r.get("project_id"),
                project_name: r.get("project_name"),
                project_slug: r.get("project_slug"),
            })
            .collect())
    }

    /// List active & recent commercial selling policies.
    pub async fn list_commercial_selling_policies(
        &self,
    ) -> Result<Vec<CommercialSellingPolicy>, StoreError> {
        let sql = format!(
            r#"
            SELECT {SELECT_SELLING_POLICY_COLUMNS}
            FROM commercial_selling_policies p
            LEFT JOIN organizations o ON o.id = p.organization_id
            LEFT JOIN projects pr ON pr.id = p.project_id
            LEFT JOIN provider_businesses pb ON pb.id = p.provider_id
            WHERE p.status IN ('active', 'dismissed')
            ORDER BY (p.status = 'active') DESC, p.effective_from DESC, p.created_at DESC
            LIMIT 100
            "#
        );
        let rows = sqlx::query(&sql).fetch_all(&self.pool).await?;
        Ok(rows.iter().map(row_to_selling_policy).collect())
    }

    /// Persist a durable authorized commercial selling policy atomically with
    /// idempotency-key reconciliation and immediate wakeup of covered readiness rows.
    pub async fn save_commercial_selling_policy(
        &self,
        input: &NewCommercialSellingPolicy,
    ) -> Result<CommercialSellingPolicy, StoreError> {
        if !matches!(input.scope_type.as_str(), "platform_standard" | "workspace") {
            return Err(StoreError::InvalidPrice);
        }
        if !matches!(
            input.rule_kind.as_str(),
            "workspace_waiver"
                | "pass_through_verified_upstream"
                | "verified_publisher_list"
                | "fixed_rate"
        ) {
            return Err(StoreError::InvalidPrice);
        }
        if input.scope_type == "platform_standard"
            && (input.organization_id.is_some()
                || input.project_id.is_some()
                || input.rule_kind == "workspace_waiver")
        {
            return Err(StoreError::InvalidPrice);
        }
        if input.scope_type == "workspace"
            && (input.organization_id.is_none() || input.project_id.is_none())
        {
            return Err(StoreError::InvalidPrice);
        }
        if input.currency.len() != 3 || !input.currency.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err(StoreError::InvalidPrice);
        }
        if input.rule_kind == "fixed_rate"
            && (input.fixed_prompt_rate.is_none() || input.fixed_completion_rate.is_none())
        {
            return Err(StoreError::InvalidPrice);
        }

        let mut tx = self.begin_bounded_recording().await?;

        // Idempotency reconciliation (Q1 166-167): retry with same key returns original policy!
        if let Some(idem) = input
            .idempotency_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let zero_uuid = Uuid::nil();
            let existing_id: Option<Uuid> = sqlx::query_scalar(
                r#"
                SELECT id
                FROM commercial_selling_policies
                WHERE scope_type = $1
                  AND COALESCE(organization_id, $2) = COALESCE($3, $2)
                  AND COALESCE(project_id, $2) = COALESCE($4, $2)
                  AND idempotency_key = $5
                LIMIT 1
                "#,
            )
            .bind(&input.scope_type)
            .bind(zero_uuid)
            .bind(input.organization_id)
            .bind(input.project_id)
            .bind(idem)
            .fetch_optional(&mut *tx)
            .await?;

            if let Some(id) = existing_id {
                let sql = format!(
                    r#"
                    SELECT {SELECT_SELLING_POLICY_COLUMNS}
                    FROM commercial_selling_policies p
                    LEFT JOIN organizations o ON o.id = p.organization_id
                    LEFT JOIN projects pr ON pr.id = p.project_id
                    LEFT JOIN provider_businesses pb ON pb.id = p.provider_id
                    WHERE p.id = $1
                    "#
                );
                let row = sqlx::query(&sql).bind(id).fetch_one(&mut *tx).await?;
                crate::commit_tx(tx).await?;
                return Ok(row_to_selling_policy(&row));
            }
        }

        let eff_from_iso: String = sqlx::query_scalar(
            r#"
            SELECT to_char(
                COALESCE($1::timestamptz, statement_timestamp()) AT TIME ZONE 'UTC',
                'YYYY-MM-DD"T"HH24:MI:SS.US"Z"'
            )
            "#,
        )
        .bind(input.effective_from.as_deref())
        .fetch_one(&mut *tx)
        .await?;

        let next_version: i64 = sqlx::query_scalar(
            r#"
            SELECT COALESCE(MAX(version), 0) + 1
            FROM commercial_selling_policies
            WHERE scope_type = $1
              AND organization_id IS NOT DISTINCT FROM $2
              AND project_id IS NOT DISTINCT FROM $3
              AND provider_id IS NOT DISTINCT FROM $4
              AND account_scope_key IS NOT DISTINCT FROM $5
              AND model_scope_key = $6
            "#,
        )
        .bind(&input.scope_type)
        .bind(input.organization_id)
        .bind(input.project_id)
        .bind(input.provider_id)
        .bind(input.account_scope_key.as_deref())
        .bind(&input.model_scope_key)
        .fetch_one(&mut *tx)
        .await?;

        // Close any currently open matching policy at eff_from_iso without invalidating
        // non-overlapping scheduled future policies.
        sqlx::query(
            r#"
            UPDATE commercial_selling_policies
            SET effective_until = $7::timestamptz,
                updated_at = statement_timestamp()
            WHERE scope_type = $1
              AND organization_id IS NOT DISTINCT FROM $2
              AND project_id IS NOT DISTINCT FROM $3
              AND provider_id IS NOT DISTINCT FROM $4
              AND account_scope_key IS NOT DISTINCT FROM $5
              AND model_scope_key = $6
              AND status = 'active'
              AND effective_from < $7::timestamptz
              AND (effective_until IS NULL OR effective_until > $7::timestamptz)
            "#,
        )
        .bind(&input.scope_type)
        .bind(input.organization_id)
        .bind(input.project_id)
        .bind(input.provider_id)
        .bind(input.account_scope_key.as_deref())
        .bind(&input.model_scope_key)
        .bind(&eff_from_iso)
        .execute(&mut *tx)
        .await?;

        // Supersede identical-start active policy in the same slot.
        sqlx::query(
            r#"
            UPDATE commercial_selling_policies
            SET status = 'superseded',
                updated_at = statement_timestamp()
            WHERE scope_type = $1
              AND organization_id IS NOT DISTINCT FROM $2
              AND project_id IS NOT DISTINCT FROM $3
              AND provider_id IS NOT DISTINCT FROM $4
              AND account_scope_key IS NOT DISTINCT FROM $5
              AND model_scope_key = $6
              AND status = 'active'
              AND effective_from = $7::timestamptz
            "#,
        )
        .bind(&input.scope_type)
        .bind(input.organization_id)
        .bind(input.project_id)
        .bind(input.provider_id)
        .bind(input.account_scope_key.as_deref())
        .bind(&input.model_scope_key)
        .bind(&eff_from_iso)
        .execute(&mut *tx)
        .await?;

        let new_id = Uuid::new_v4();
        sqlx::query(
            r#"
            INSERT INTO commercial_selling_policies (
                id, scope_type, organization_id, project_id, provider_id,
                account_scope_key, model_scope_key, model_scope, rule_kind,
                currency, fixed_prompt_rate, fixed_completion_rate,
                allow_overwrite_existing, status, version,
                effective_from, effective_until, statement_summary,
                idempotency_key, authorized_by_actor
            )
            VALUES (
                $1, $2, $3, $4, $5,
                $6, $7, $8, $9,
                $10, $11, $12,
                $13, 'active', $14,
                $15::timestamptz, $16::timestamptz, $17,
                $18, $19
            )
            "#,
        )
        .bind(new_id)
        .bind(&input.scope_type)
        .bind(input.organization_id)
        .bind(input.project_id)
        .bind(input.provider_id)
        .bind(input.account_scope_key.as_deref())
        .bind(&input.model_scope_key)
        .bind(&input.model_scope)
        .bind(&input.rule_kind)
        .bind(&input.currency)
        .bind(input.fixed_prompt_rate)
        .bind(input.fixed_completion_rate)
        .bind(input.allow_overwrite_existing)
        .bind(next_version)
        .bind(&eff_from_iso)
        .bind(input.effective_until.as_deref())
        .bind(&input.statement_summary)
        .bind(
            input
                .idempotency_key
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty()),
        )
        .bind(&input.authorized_by_actor)
        .execute(&mut *tx)
        .await?;

        // Wake all currently eligible pending/pricing_required readiness rows immediately!
        let is_effective_now: bool =
            sqlx::query_scalar("SELECT $1::timestamptz <= statement_timestamp()")
                .bind(&eff_from_iso)
                .fetch_one(&mut *tx)
                .await?;
        if is_effective_now {
            sqlx::query(
                r#"
                UPDATE vendor_model_readiness r
                SET stage = 'discovered',
                    pricing_status = 'not_started',
                    error_code = NULL,
                    next_check_at = statement_timestamp(),
                    pricing_next_check_at = statement_timestamp(),
                    lease_owner = NULL,
                    lease_expires_at = NULL,
                    updated_at = statement_timestamp()
                FROM vendors v
                WHERE r.vendor_id = v.id
                  AND v.enabled
                  AND octet_length(v.credential_ciphertext) > 0
                  AND r.credential_version = v.credential_effective_revision
                  AND ($1::uuid IS NULL OR r.provider_id = $1)
                  AND r.stage IN ('pricing_required', 'awaiting_pricing', 'discovered')
                "#,
            )
            .bind(input.provider_id)
            .execute(&mut *tx)
            .await?;
        }

        let sql = format!(
            r#"
            SELECT {SELECT_SELLING_POLICY_COLUMNS}
            FROM commercial_selling_policies p
            LEFT JOIN organizations o ON o.id = p.organization_id
            LEFT JOIN projects pr ON pr.id = p.project_id
            LEFT JOIN provider_businesses pb ON pb.id = p.provider_id
            WHERE p.id = $1
            "#
        );
        let saved = sqlx::query(&sql).bind(new_id).fetch_one(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(row_to_selling_policy(&saved))
    }

    /// Revoke or dismiss a selling policy without altering any existing tariffs or running service.
    pub async fn update_commercial_selling_policy_status(
        &self,
        policy_id: Uuid,
        new_status: &str,
    ) -> Result<bool, StoreError> {
        if !matches!(new_status, "revoked" | "dismissed") {
            return Err(StoreError::InvalidPrice);
        }
        let res = sqlx::query(
            r#"
            UPDATE commercial_selling_policies
            SET status = $2,
                updated_at = statement_timestamp()
            WHERE id = $1 AND status = 'active'
            "#,
        )
        .bind(policy_id)
        .bind(new_status)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected() > 0)
    }

    /// Resolve all currently effective selling policies matching `(provider_id, account_scope_key, model, currency)`.
    pub async fn resolve_matching_selling_policies(
        &self,
        provider_id: Uuid,
        account_scope_key: &str,
        canonical_model_id: &str,
        upstream_model: &str,
        is_standard_text: bool,
        currency: &str,
    ) -> Result<Vec<CommercialSellingPolicy>, StoreError> {
        let sql = format!(
            r#"
            SELECT {SELECT_SELLING_POLICY_COLUMNS}
            FROM commercial_selling_policies p
            LEFT JOIN organizations o ON o.id = p.organization_id
            LEFT JOIN projects pr ON pr.id = p.project_id
            LEFT JOIN provider_businesses pb ON pb.id = p.provider_id
            WHERE p.status = 'active'
              AND p.currency = $3
              AND (p.provider_id IS NULL OR p.provider_id = $1)
              AND (p.account_scope_key IS NULL OR p.account_scope_key = $2)
              AND p.effective_from <= statement_timestamp()
              AND (p.effective_until IS NULL OR p.effective_until > statement_timestamp())
            ORDER BY
                (p.scope_type = 'workspace') DESC,
                (p.provider_id IS NOT NULL) DESC,
                (p.account_scope_key IS NOT NULL) DESC,
                p.effective_from DESC,
                p.version DESC
            "#
        );
        let rows = sqlx::query(&sql)
            .bind(provider_id)
            .bind(account_scope_key)
            .bind(currency)
            .fetch_all(&self.pool)
            .await?;

        let mut matched: Vec<(u8, CommercialSellingPolicy)> = Vec::new();
        for row in &rows {
            let policy = row_to_selling_policy(row);
            let rank = term_scope_match_rank(
                &policy.model_scope,
                canonical_model_id,
                upstream_model,
                is_standard_text,
            );
            if rank > 0 {
                matched.push((rank, policy));
            }
        }
        matched.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
        Ok(matched.into_iter().map(|(_, p)| p).collect())
    }

    /// List currently ready commercial models with active qualified text offers
    /// that match an effective selling policy, so granting a new workspace policy
    /// or waiver materializes tariffs immediately without re-probing ready routes.
    pub async fn list_ready_commercial_models_for_policy(
        &self,
        policy: &CommercialSellingPolicy,
    ) -> Result<Vec<(String, String, i64, i64, Option<i64>, Option<i64>, Option<i64>)>, StoreError> {
        let rows = sqlx::query(
            r#"
            SELECT DISTINCT ON (r.canonical_model_id)
                r.canonical_model_id,
                r.upstream_model,
                r.catalog_metadata,
                fr.currency,
                fr.prompt_rate,
                fr.completion_rate,
                fr.cached_prompt_rate,
                fr.reasoning_completion_rate,
                fr.cache_write_prompt_rate
            FROM vendor_model_readiness r
            JOIN vendors v ON v.id = r.vendor_id
            JOIN provider_offers f
              ON f.vendor_id = v.id
             AND f.model_alias = r.route_alias
             AND f.active
            JOIN provider_offer_revisions fr ON fr.id = f.current_revision
            WHERE r.stage = 'ready'
              AND r.credential_version = v.credential_effective_revision
              AND v.enabled
              AND octet_length(v.credential_ciphertext) > 0
              AND NOT EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id)
              AND niu_offer_qualification_current(f.provider_id, f.id, f.current_revision)
              AND fr.rate_kind = 'text'
              AND fr.currency = $1
              AND ($2::uuid IS NULL OR r.provider_id = $2)
            ORDER BY r.canonical_model_id, fr.prompt_rate DESC, fr.completion_rate DESC
            "#,
        )
        .bind(&policy.currency)
        .bind(policy.provider_id)
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::new();
        for row in rows {
            let canonical_model_id: String = row.get("canonical_model_id");
            let upstream_model: String = row.get("upstream_model");
            let metadata: Value = row.get("catalog_metadata");
            let is_std_text = metadata
                .get("output_modalities")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter().any(|v| v.as_str() == Some("text"))
                        && !arr.iter().any(|v| {
                            matches!(v.as_str(), Some("audio" | "video" | "image"))
                        })
                })
                .unwrap_or(true);
            if term_scope_match_rank(
                &policy.model_scope,
                &canonical_model_id,
                &upstream_model,
                is_std_text,
            ) > 0
            {
                out.push((
                    canonical_model_id,
                    row.get("currency"),
                    row.get("prompt_rate"),
                    row.get("completion_rate"),
                    row.get("cached_prompt_rate"),
                    row.get("reasoning_completion_rate"),
                    row.get("cache_write_prompt_rate"),
                ));
            }
        }
        Ok(out)
    }

    /// Check whether a specific workspace already has a published `customer_tariffs` row for `model_alias`.
    pub async fn workspace_has_customer_tariff(
        &self,
        organization_id: Uuid,
        project_id: Uuid,
        model_alias: &str,
    ) -> Result<bool, StoreError> {
        let exists: bool = sqlx::query_scalar(
            r#"
            SELECT EXISTS(
                SELECT 1
                FROM customer_tariffs t
                WHERE t.organization_id = $1
                  AND t.project_id = $2
                  AND t.model_alias = $3
                  AND t.current_revision IS NOT NULL
            )
            "#,
        )
        .bind(organization_id)
        .bind(project_id)
        .bind(model_alias)
        .fetch_one(&self.pool)
        .await?;
        Ok(exists)
    }

    /// Check whether at least one workspace has a sustainable `customer_tariffs` row
    /// covering `model_alias` in `currency` with rates >= `(min_prompt_rate, min_completion_rate)`.
    pub async fn has_sustainable_workspace_tariff(
        &self,
        model_alias: &str,
        currency: &str,
        min_prompt_rate: i64,
        min_completion_rate: i64,
    ) -> Result<bool, StoreError> {
        let exists: bool = sqlx::query_scalar(
            r#"
            SELECT EXISTS(
                SELECT 1
                FROM customer_tariffs t
                JOIN customer_tariff_revisions r ON r.id = t.current_revision
                WHERE t.model_alias = $1
                  AND r.currency = $2
                  AND r.prompt_rate >= $3
                  AND r.completion_rate >= $4
            )
            "#,
        )
        .bind(model_alias)
        .bind(currency)
        .bind(min_prompt_rate)
        .bind(min_completion_rate)
        .fetch_one(&self.pool)
        .await?;
        Ok(exists)
    }

    /// Wake any `vendor_model_readiness` rows for `model_alias` (by route_alias, canonical_model_id,
    /// or upstream_model) after a workspace tariff or standard retail price is published.
    pub async fn wake_model_readiness_for_alias(&self, model_alias: &str) -> Result<u64, StoreError> {
        let res = sqlx::query(
            r#"
            UPDATE vendor_model_readiness r
            SET stage = 'discovered',
                error_code = NULL,
                next_check_at = statement_timestamp(),
                pricing_next_check_at = statement_timestamp(),
                lease_owner = NULL,
                lease_expires_at = NULL,
                updated_at = statement_timestamp()
            FROM vendors v
            WHERE r.vendor_id = v.id
              AND v.enabled
              AND octet_length(v.credential_ciphertext) > 0
              AND r.credential_version = v.credential_effective_revision
              AND r.stage IN ('pricing_required', 'awaiting_pricing', 'discovered')
              AND (
                  r.route_alias = $1
                  OR r.canonical_model_id = $1
                  OR r.upstream_model = $1
              )
            "#,
        )
        .bind(model_alias)
        .execute(&self.pool)
        .await?;
        Ok(res.rows_affected())
    }

    /// Compute live readiness state and callable model list for each active
    /// `CommercialSellingPolicy` so V1 (`203–206`) can rehydrate effective waivers
    /// and in-progress verification truthfully across reloads.
    pub async fn selling_policy_live_status(
        &self,
        policy: &CommercialSellingPolicy,
    ) -> Result<(String, Vec<String>, Vec<String>), StoreError> {
        let mut scoped_models: Vec<String> = policy
            .model_scope
            .get("models")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();

        let rows = sqlx::query(
            r#"
            SELECT
                r.canonical_model_id,
                r.stage,
                CASE
                    WHEN $1 = 'workspace' THEN EXISTS (
                        SELECT 1
                        FROM customer_tariffs ct
                        WHERE ct.organization_id = $2
                          AND ct.project_id = $3
                          AND ct.model_alias = r.canonical_model_id
                          AND ct.current_revision IS NOT NULL
                    )
                    ELSE EXISTS (
                        SELECT 1
                        FROM platform_retail_price_heads pr
                        WHERE pr.model_alias = r.canonical_model_id
                          AND pr.current_revision IS NOT NULL
                    )
                END AS tariff_materialized
            FROM vendor_model_readiness r
            JOIN vendors v ON v.id = r.vendor_id
            WHERE v.enabled = TRUE
              AND octet_length(v.credential_ciphertext) > 0
              AND r.credential_version = v.credential_effective_revision
              AND ($4::uuid IS NULL OR r.provider_id = $4)
            ORDER BY r.canonical_model_id ASC
            "#,
        )
        .bind(&policy.scope_type)
        .bind(policy.organization_id)
        .bind(policy.project_id)
        .bind(policy.provider_id)
        .fetch_all(&self.pool)
        .await?;

        let mut callable = std::collections::BTreeSet::new();
        let mut verifying = false;
        let mut matched_models = std::collections::BTreeSet::new();
        for row in rows {
            let model_id: String = row.get("canonical_model_id");
            let stage: String = row.get("stage");
            let tariff_materialized: bool = row.get("tariff_materialized");
            if term_scope_match_rank(&policy.model_scope, &model_id, &model_id, true) == 0 {
                continue;
            }
            matched_models.insert(model_id.clone());
            if stage == "ready" && tariff_materialized {
                callable.insert(model_id);
            } else if matches!(stage.as_str(), "discovered" | "checking_pricing" | "verifying") {
                verifying = true;
            }
        }
        if scoped_models.is_empty() {
            scoped_models = matched_models.into_iter().collect();
        }
        let callable_vec: Vec<String> = callable.into_iter().collect();
        let effective_state = if !callable_vec.is_empty() {
            "ready".to_owned()
        } else if verifying {
            "verifying".to_owned()
        } else {
            "active".to_owned()
        };
        Ok((effective_state, scoped_models, callable_vec))
    }

    /// List models currently blocked specifically on missing selling authorization
    /// (`stage = 'pricing_required'`, with a verified active provider offer).
    /// Used to surface R1 172-173 proposals ONLY when commercial authorization truly does not exist.
    pub async fn list_models_awaiting_selling_authorization(
        &self,
        provider_id: Option<Uuid>,
    ) -> Result<Vec<ModelAwaitingSellingAuthorization>, StoreError> {
        let rows = sqlx::query(
            r#"
            SELECT
                r.provider_id,
                pb.name AS provider_name,
                pb.slug AS provider_slug,
                r.vendor_id,
                r.credential_version,
                r.upstream_model,
                r.canonical_model_id,
                COALESCE(r.route_alias, vm.alias, r.canonical_model_id) AS route_alias,
                COALESCE(r.display_name, r.upstream_model) AS display_name,
                fr.currency,
                fr.prompt_rate AS offer_prompt_rate,
                fr.completion_rate AS offer_completion_rate,
                NOT (COALESCE(r.catalog_metadata, '{}'::jsonb) ? 'video_schema') AS is_standard_text
            FROM vendor_model_readiness r
            JOIN vendors v ON v.id = r.vendor_id
            JOIN provider_businesses pb ON pb.id = r.provider_id AND pb.deleted_at IS NULL
            JOIN vendor_models vm
              ON vm.vendor_id = r.vendor_id
             AND vm.upstream_model = r.upstream_model
             AND vm.enabled
            JOIN provider_offers f
              ON f.provider_id = r.provider_id
             AND f.vendor_id = r.vendor_id
             AND f.model_alias = vm.alias
             AND f.active
            JOIN provider_offer_revisions fr ON fr.id = f.current_revision
            WHERE v.enabled
              AND octet_length(v.credential_ciphertext) > 0
              AND r.credential_version = v.credential_effective_revision
              AND r.stage = 'pricing_required'
              AND ($1::uuid IS NULL OR r.provider_id = $1)
            ORDER BY pb.name ASC, r.canonical_model_id ASC
            LIMIT 200
            "#,
        )
        .bind(provider_id)
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|r| ModelAwaitingSellingAuthorization {
                provider_id: r.get("provider_id"),
                provider_name: r.get("provider_name"),
                provider_slug: r.get("provider_slug"),
                vendor_id: r.get("vendor_id"),
                credential_version: r.get("credential_version"),
                upstream_model: r.get("upstream_model"),
                canonical_model_id: r.get("canonical_model_id"),
                route_alias: r.get("route_alias"),
                display_name: r.get("display_name"),
                currency: r.get("currency"),
                offer_prompt_rate: r.get("offer_prompt_rate"),
                offer_completion_rate: r.get("offer_completion_rate"),
                is_standard_text: r.get("is_standard_text"),
            })
            .collect())
    }
}
