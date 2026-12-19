//! Read-only platform admin overview snapshot:
//! - Real today's requests deduplicated by logical `operation_id` (grouping retries/failovers)
//! - Exact breakdown: `direct_completed`, `auto_failover`, `not_executed`, `pending_verification`
//! - Top 8 recent deduplicated requests with customer/workspace/provider/cost evidence
//! - Human-decision queue (`missing_agreement_credentials`) vs platform-automatic queue
//!   (`awaiting_official_pricing_credentials`, `active_onboarding_jobs`, `pending_reconciliation_count`)

use crate::{Store, StoreError};
use serde_json::{Value, json};

impl Store {
    pub async fn platform_admin_overview(&self, timezone: &str) -> Result<Value, StoreError> {
        let requested_tz = timezone.trim();
        let resolved_tz: String = if !requested_tz.is_empty() && requested_tz.len() <= 64 {
            sqlx::query_scalar("SELECT name FROM pg_timezone_names WHERE name = $1 LIMIT 1")
                .bind(requested_tz)
                .fetch_optional(&self.pool)
                .await?
                .unwrap_or_else(|| "UTC".to_owned())
        } else {
            "UTC".to_owned()
        };

        let (window_start, window_end): (String, String) = sqlx::query_as(
            "SELECT to_char((date_trunc('day', clock_timestamp() AT TIME ZONE $1) AT TIME ZONE $1) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                    to_char(clock_timestamp() AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
        )
        .bind(&resolved_tz)
        .fetch_one(&self.pool)
        .await?;

        type TodayCountsRow = (i64, i64, i64, i64, i64, i64);
        let (
            total_requests,
            direct_completed,
            auto_failover,
            not_executed,
            pending_verification,
            raw_attempts,
        ): TodayCountsRow = sqlx::query_as(
            "WITH bounds AS (
                SELECT (date_trunc('day', clock_timestamp() AT TIME ZONE $1) AT TIME ZONE $1) AS since,
                       clock_timestamp() AS until
             ),
             window_attempts AS (
                SELECT a.id,
                       COALESCE(a.operation_id::text, a.id::text) AS req_key,
                       a.execution,
                       a.settlement,
                       a.usage_confidence,
                       b.settlement_certainty,
                       b.reconciliation_status
                FROM attempts a
                CROSS JOIN bounds
                LEFT JOIN provider_earning_breakdowns b ON b.attempt_id = a.id
                WHERE a.created_at >= bounds.since
                  AND a.created_at <= bounds.until
             ),
             grouped AS (
                SELECT req_key,
                       count(*)::bigint AS attempt_count,
                       bool_or(execution = 'confirmed_completed') AS any_completed,
                       bool_and(execution IN ('confirmed_not_executed', 'not_sent')) AS all_not_executed,
                       bool_or(
                           execution = 'may_have_executed'
                           OR settlement = 'reconciliation_required'
                           OR (execution = 'confirmed_completed' AND usage_confidence = 'unknown')
                           OR COALESCE(settlement_certainty, 'verified') <> 'verified'
                           OR COALESCE(reconciliation_status, 'not_required') IN ('pending_reconciliation', 'disputed')
                       ) AS any_pending
                FROM window_attempts
                GROUP BY req_key
             )
             SELECT count(*)::bigint AS total_requests,
                    count(*) FILTER (WHERE any_completed AND attempt_count = 1 AND NOT any_pending)::bigint AS direct_completed,
                    count(*) FILTER (WHERE any_completed AND attempt_count > 1 AND NOT any_pending)::bigint AS auto_failover,
                    count(*) FILTER (WHERE NOT any_completed AND all_not_executed)::bigint AS not_executed,
                    count(*) FILTER (WHERE any_pending OR (NOT any_completed AND NOT all_not_executed))::bigint AS pending_verification,
                    COALESCE(sum(attempt_count), 0)::bigint AS raw_attempts
             FROM grouped",
        )
        .bind(&resolved_tz)
        .fetch_one(&self.pool)
        .await?;

        let recent_requests: Vec<Value> = sqlx::query_scalar(
            "WITH ranked_attempts AS (
                SELECT a.id AS attempt_id,
                       a.public_reference,
                       COALESCE(a.operation_id::text, a.id::text) AS req_key,
                       a.operation_id,
                       a.organization_id,
                       a.project_id,
                       a.resource_id,
                       a.execution,
                       a.settlement,
                       a.usage_confidence,
                       a.prompt_tokens,
                       a.completion_tokens,
                       a.created_at,
                       r.vendor_id,
                       r.pool_alias,
                       r.model_alias AS routed_model_alias,
                       vso.provider_id,
                       b.settlement_certainty,
                       b.reconciliation_status,
                       b.settled_payable_nanos,
                       b.currency AS breakdown_currency,
                       pe.amount_nanos AS earning_nanos,
                       pe.currency AS earning_currency,
                       (
                           SELECT sum(-e.amount_nanos)::bigint
                           FROM customer_balance_entries e
                           WHERE e.attempt_id = a.id AND e.kind = 'charge'
                       ) AS customer_charge_nanos,
                       (
                           SELECT e.currency
                           FROM customer_balance_entries e
                           WHERE e.attempt_id = a.id AND e.kind = 'charge'
                           LIMIT 1
                       ) AS customer_charge_currency
                FROM attempts a
                LEFT JOIN managed_attempt_routes r ON r.attempt_id = a.id
                LEFT JOIN vendor_supplier_ownership vso ON vso.vendor_id = r.vendor_id
                LEFT JOIN provider_earning_breakdowns b ON b.attempt_id = a.id
                LEFT JOIN provider_earnings pe ON pe.attempt_id = a.id
                ORDER BY a.created_at DESC
                LIMIT 200
             ),
             grouped AS (
                SELECT req_key,
                       max(created_at) AS last_at,
                       count(*)::bigint AS attempt_count,
                       bool_or(execution = 'confirmed_completed') AS any_completed,
                       bool_and(execution IN ('confirmed_not_executed', 'not_sent')) AS all_not_executed,
                       bool_or(
                           execution = 'may_have_executed'
                           OR settlement = 'reconciliation_required'
                           OR (execution = 'confirmed_completed' AND usage_confidence = 'unknown')
                           OR COALESCE(settlement_certainty, 'verified') <> 'verified'
                           OR COALESCE(reconciliation_status, 'not_required') IN ('pending_reconciliation', 'disputed')
                       ) AS any_pending,
                       COALESCE(sum(customer_charge_nanos), 0)::bigint AS total_customer_charge_nanos,
                       max(customer_charge_currency) AS customer_charge_currency,
                       COALESCE(sum(COALESCE(settled_payable_nanos, earning_nanos)), 0)::bigint AS total_provider_cost_nanos,
                       max(COALESCE(breakdown_currency, earning_currency)) AS provider_cost_currency,
                       max(prompt_tokens) AS prompt_tokens,
                       max(completion_tokens) AS completion_tokens
                FROM ranked_attempts
                GROUP BY req_key
                ORDER BY max(created_at) DESC
                LIMIT 8
             ),
             representative AS (
                SELECT DISTINCT ON (ra.req_key)
                       ra.req_key,
                       ra.attempt_id,
                       ra.public_reference,
                       ra.organization_id,
                       ra.project_id,
                       COALESCE(NULLIF(ra.pool_alias, ''), NULLIF(ra.resource_id, ''), ra.routed_model_alias) AS model_alias,
                       ra.routed_model_alias,
                       ra.provider_id,
                       ra.settlement_certainty
                FROM ranked_attempts ra
                JOIN grouped g ON g.req_key = ra.req_key
                ORDER BY ra.req_key,
                         CASE WHEN ra.execution = 'confirmed_completed' THEN 0 ELSE 1 END ASC,
                         ra.created_at DESC
             )
             SELECT jsonb_build_object(
                'reference', rep.public_reference,
                'created_at', to_char(g.last_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                'customer_name', COALESCE(o.name, ''),
                'customer_slug', COALESCE(o.slug, ''),
                'workspace_name', COALESCE(p.name, ''),
                'workspace_slug', COALESCE(p.route_slug, ''),
                'model_alias', rep.model_alias,
                'routed_model_alias', rep.routed_model_alias,
                'provider_name', pb.name,
                'provider_slug', pb.slug,
                'attempt_count', g.attempt_count,
                'outcome', CASE
                    WHEN g.any_completed AND g.attempt_count = 1 AND NOT g.any_pending THEN 'direct_completed'
                    WHEN g.any_completed AND g.attempt_count > 1 AND NOT g.any_pending THEN 'auto_failover'
                    WHEN NOT g.any_completed AND g.all_not_executed THEN 'not_executed'
                    ELSE 'pending_verification'
                END,
                'prompt_tokens', g.prompt_tokens,
                'completion_tokens', g.completion_tokens,
                'customer_charge_nanos', g.total_customer_charge_nanos::text,
                'customer_charge_currency', g.customer_charge_currency,
                'provider_cost_nanos', g.total_provider_cost_nanos::text,
                'provider_cost_currency', g.provider_cost_currency,
                'settlement_certainty', COALESCE(rep.settlement_certainty, CASE WHEN g.any_pending THEN 'pending_reconciliation' ELSE 'verified' END)
             )
             FROM grouped g
             JOIN representative rep ON rep.req_key = g.req_key
             LEFT JOIN organizations o ON o.id = rep.organization_id
             LEFT JOIN projects p ON p.id = rep.project_id
             LEFT JOIN provider_businesses pb ON pb.id = rep.provider_id
             ORDER BY g.last_at DESC",
        )
        .fetch_all(&self.pool)
        .await?;

        let pending_reconciliation_count: i64 = sqlx::query_scalar(
            "SELECT count(*)::bigint
             FROM provider_earning_breakdowns
             WHERE reconciliation_status IN ('pending_reconciliation', 'disputed')
                OR settlement_certainty <> 'verified'",
        )
        .fetch_one(&self.pool)
        .await?;

        let missing_agreement_sql = format!(
            "{}
             SELECT jsonb_build_object(
                'provider_id', p.id,
                'provider_slug', p.slug,
                'provider_name', p.name,
                'vendor_id', r.vendor_id,
                'vendor_revision', r.vendor_revision,
                'key_alias', r.key_alias,
                'short_label', r.short_label,
                'key_last4', r.key_last4,
                'model_count', count(DISTINCT r.model_alias),
                'models', jsonb_agg(DISTINCT r.model_alias ORDER BY r.model_alias)
             )
             FROM live_vendor_model_readiness r
             JOIN vendor_supplier_ownership vso ON vso.vendor_id = r.vendor_id
             JOIN provider_businesses p ON p.id = vso.provider_id AND p.deleted_at IS NULL
             WHERE r.vendor_enabled = TRUE
               AND r.has_credential
               AND r.retired_at IS NULL
               AND r.paused_at IS NULL
               AND r.pricing_status IN ('missing_agreement', 'channel_advertised')
               AND NOT r.callable_ready
               AND NOT r.operator_disabled
               AND NOT r.health_isolated
             GROUP BY p.id, p.slug, p.name, r.vendor_id, r.vendor_revision, r.key_alias, r.short_label, r.key_last4
             ORDER BY p.name ASC, r.short_label ASC",
            crate::vendor_credentials::LIVE_VENDOR_MODEL_READINESS_CTE
        );
        let missing_agreement_credentials: Vec<Value> = sqlx::query_scalar(&missing_agreement_sql)
            .fetch_all(&self.pool)
            .await?;

        let awaiting_official_sql = format!(
            "{}
             SELECT jsonb_build_object(
                'provider_id', p.id,
                'provider_slug', p.slug,
                'provider_name', p.name,
                'vendor_id', r.vendor_id,
                'key_alias', r.key_alias,
                'short_label', r.short_label,
                'key_last4', r.key_last4,
                'model_count', count(DISTINCT r.model_alias),
                'next_check_at', CASE WHEN min(r.next_check_at) IS NOT NULL THEN to_char(min(r.next_check_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END
             )
             FROM live_vendor_model_readiness r
             JOIN vendor_supplier_ownership vso ON vso.vendor_id = r.vendor_id
             JOIN provider_businesses p ON p.id = vso.provider_id AND p.deleted_at IS NULL
             WHERE r.vendor_enabled = TRUE
               AND r.has_credential
               AND r.retired_at IS NULL
               AND r.paused_at IS NULL
               AND r.pricing_status = 'awaiting_official_reference'
               AND NOT r.callable_ready
               AND NOT r.operator_disabled
               AND NOT r.health_isolated
             GROUP BY p.id, p.slug, p.name, r.vendor_id, r.key_alias, r.short_label, r.key_last4
             ORDER BY p.name ASC, r.short_label ASC",
            crate::vendor_credentials::LIVE_VENDOR_MODEL_READINESS_CTE
        );
        let awaiting_official_pricing_credentials: Vec<Value> =
            sqlx::query_scalar(&awaiting_official_sql)
                .fetch_all(&self.pool)
                .await?;

        let active_onboarding_jobs: Vec<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'job_id', j.id,
                'provider_id', p.id,
                'provider_slug', p.slug,
                'provider_name', p.name,
                'vendor_id', j.vendor_id,
                'key_alias', m.key_alias,
                'short_label', m.short_label,
                'key_last4', m.key_last4,
                'job_kind', j.job_kind,
                'status', j.status,
                'phase', j.phase,
                'discovered_count', j.discovered_count,
                'ready_count', j.ready_count,
                'error_code', j.error_code,
                'next_retry_at', CASE WHEN j.next_retry_at IS NOT NULL THEN to_char(j.next_retry_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END,
                'updated_at', to_char(j.updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
             )
             FROM vendor_onboarding_jobs j
             LEFT JOIN provider_businesses p ON p.id = j.provider_id AND p.deleted_at IS NULL
             LEFT JOIN vendor_credential_metadata m ON m.vendor_id = j.vendor_id
             WHERE j.status IN ('queued', 'running', 'waiting_confirmation')
             ORDER BY j.updated_at DESC
             LIMIT 12",
        )
        .fetch_all(&self.pool)
        .await?;

        Ok(json!({
            "timezone": resolved_tz,
            "window_start": window_start,
            "window_end": window_end,
            "today_requests": {
                "total_requests": total_requests,
                "direct_completed": direct_completed,
                "auto_failover": auto_failover,
                "not_executed": not_executed,
                "pending_verification": pending_verification,
                "raw_attempts": raw_attempts,
            },
            "recent_requests": recent_requests,
            "pending_reconciliation_count": pending_reconciliation_count,
            "missing_agreement_credentials": missing_agreement_credentials,
            "awaiting_official_pricing_credentials": awaiting_official_pricing_credentials,
            "active_onboarding_jobs": active_onboarding_jobs,
        }))
    }

    /// Platform-admin cross-workspace request list with deduplicated logical operations,
    /// workspace filter options, and customer + provider billing totals.
    /// Never exposes prompt/response message content or internal UUIDs.
    pub async fn platform_admin_requests(
        &self,
        workspace_slug: Option<&str>,
        customer_slug: Option<&str>,
        outcome: Option<&str>,
        model: Option<&str>,
        before_iso: Option<&str>,
        limit: i64,
    ) -> Result<Value, StoreError> {
        let clamped_limit = limit.clamp(1, 100);
        let ws_filter = workspace_slug.map(str::trim).filter(|s| !s.is_empty());
        let cust_filter = customer_slug.map(str::trim).filter(|s| !s.is_empty());
        let outcome_filter = outcome.map(str::trim).filter(|s| !s.is_empty());
        let model_filter = model.map(str::trim).filter(|s| !s.is_empty());
        let before_filter = before_iso.map(str::trim).filter(|s| !s.is_empty());

        let workspaces: Vec<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'workspace_slug', p.route_slug,
                'workspace_name', p.name,
                'customer_slug', o.slug,
                'customer_name', o.name
             )
             FROM projects p
             JOIN organizations o ON o.id = p.organization_id
             WHERE COALESCE(p.route_slug, '') <> ''
             ORDER BY o.name ASC, p.name ASC",
        )
        .fetch_all(&self.pool)
        .await?;

        let rows: Vec<Value> = sqlx::query_scalar(
            "WITH base_attempts AS (
                SELECT a.id AS attempt_id,
                       a.public_reference,
                       COALESCE(a.operation_id, a.id) AS req_key,
                       a.organization_id,
                       a.project_id,
                       o.slug AS customer_slug,
                       o.name AS customer_name,
                       p.route_slug AS workspace_slug,
                       p.name AS workspace_name,
                       a.resource_id,
                       a.execution,
                       a.usage_confidence,
                       a.settlement,
                       a.created_at,
                       a.prompt_tokens,
                       a.completion_tokens,
                       COALESCE(pe.cached_prompt_tokens, cc.cached_prompt_tokens, rtc.cached_input_tokens) AS cached_prompt_tokens,
                       COALESCE(pe.reasoning_completion_tokens, cc.reasoning_completion_tokens, rtc.reasoning_output_tokens) AS reasoning_completion_tokens,
                       COALESCE(pe.cache_write_prompt_tokens, cc.cache_write_prompt_tokens, rtc.cache_write_input_tokens) AS cache_write_prompt_tokens,
                       r.pool_alias,
                       r.model_alias AS routed_model_alias,
                       vso.provider_id,
                       m.short_label AS credential_short_label,
                       m.key_last4 AS credential_last4,
                       rt.http_status,
                       rt.total_ms,
                       b.settlement_certainty,
                       b.reconciliation_status,
                       b.settled_payable_nanos,
                       b.currency AS breakdown_currency,
                       pe.amount_nanos AS earning_nanos,
                       pe.currency AS earning_currency,
                       cc.amount_nanos AS charge_nanos,
                       cc.currency AS charge_currency,
                       (
                           SELECT sum(-e.amount_nanos)::bigint
                           FROM customer_balance_entries e
                           WHERE e.attempt_id = a.id AND e.kind = 'charge'
                       ) AS ledger_charge_nanos,
                       (
                           SELECT e.currency
                           FROM customer_balance_entries e
                           WHERE e.attempt_id = a.id AND e.kind = 'charge'
                           LIMIT 1
                       ) AS ledger_charge_currency
                FROM attempts a
                JOIN organizations o ON o.id = a.organization_id
                JOIN projects p ON p.id = a.project_id
                LEFT JOIN managed_attempt_routes r ON r.attempt_id = a.id
                LEFT JOIN vendor_supplier_ownership vso ON vso.vendor_id = r.vendor_id
                LEFT JOIN vendor_credential_metadata m ON m.vendor_id = r.vendor_id
                LEFT JOIN request_timings rt ON rt.attempt_id = a.id
                LEFT JOIN request_token_categories rtc ON rtc.attempt_id = a.id
                LEFT JOIN provider_earning_breakdowns b ON b.attempt_id = a.id
                LEFT JOIN provider_earnings pe ON pe.attempt_id = a.id
                LEFT JOIN customer_charges cc ON cc.attempt_id = a.id
                WHERE ($1::text IS NULL OR p.route_slug = $1)
                  AND ($2::text IS NULL OR o.slug = $2)
                  AND (
                      $3::text IS NULL
                      OR COALESCE(NULLIF(r.pool_alias, ''), NULLIF(a.resource_id, ''), r.model_alias) ILIKE ('%' || $3 || '%')
                      OR COALESCE(r.model_alias, '') ILIKE ('%' || $3 || '%')
                  )
             ),
             grouped AS (
                SELECT req_key,
                       max(created_at) AS last_at,
                       count(*)::bigint AS attempt_count,
                       bool_or(execution = 'confirmed_completed') AS any_completed,
                       bool_and(execution IN ('confirmed_not_executed', 'not_sent')) AS all_not_executed,
                       bool_or(
                           execution = 'may_have_executed'
                           OR settlement = 'reconciliation_required'
                           OR (execution = 'confirmed_completed' AND usage_confidence = 'unknown')
                           OR COALESCE(settlement_certainty, 'verified') <> 'verified'
                           OR COALESCE(reconciliation_status, 'not_required') IN ('pending_reconciliation', 'disputed')
                       ) AS any_pending,
                       COALESCE(sum(COALESCE(ledger_charge_nanos, charge_nanos)), 0)::bigint AS total_customer_charge_nanos,
                       max(COALESCE(ledger_charge_currency, charge_currency)) AS customer_charge_currency,
                       COALESCE(sum(COALESCE(settled_payable_nanos, earning_nanos)), 0)::bigint AS total_provider_cost_nanos,
                       max(COALESCE(breakdown_currency, earning_currency)) AS provider_cost_currency,
                       max(prompt_tokens) AS prompt_tokens,
                       max(completion_tokens) AS completion_tokens,
                       max(cached_prompt_tokens) AS cached_prompt_tokens,
                       max(reasoning_completion_tokens) AS reasoning_completion_tokens,
                       max(cache_write_prompt_tokens) AS cache_write_prompt_tokens,
                       max(total_ms) AS latency_ms
                FROM base_attempts
                GROUP BY req_key
             ),
             classified AS (
                SELECT g.*,
                       CASE
                           WHEN g.any_completed AND g.attempt_count = 1 AND NOT g.any_pending THEN 'direct_completed'
                           WHEN g.any_completed AND g.attempt_count > 1 AND NOT g.any_pending THEN 'auto_failover'
                           WHEN NOT g.any_completed AND g.all_not_executed THEN 'not_executed'
                           ELSE 'pending_verification'
                       END AS outcome
                FROM grouped g
             ),
             filtered AS (
                SELECT c.*
                FROM classified c
                WHERE ($4::text IS NULL OR c.outcome = $4)
                  AND ($5::timestamptz IS NULL OR c.last_at < $5::timestamptz)
                ORDER BY c.last_at DESC
                LIMIT $6
             ),
             representative AS (
                SELECT DISTINCT ON (ba.req_key)
                       ba.req_key,
                       ba.public_reference,
                       ba.customer_slug,
                       ba.customer_name,
                       ba.workspace_slug,
                       ba.workspace_name,
                       COALESCE(NULLIF(ba.pool_alias, ''), NULLIF(ba.resource_id, ''), ba.routed_model_alias) AS model_alias,
                       ba.routed_model_alias,
                       ba.provider_id,
                       ba.credential_short_label,
                       ba.credential_last4,
                       ba.http_status,
                       ba.settlement_certainty,
                       ba.reconciliation_status
                FROM base_attempts ba
                JOIN filtered f ON f.req_key = ba.req_key
                ORDER BY ba.req_key,
                         CASE WHEN ba.execution = 'confirmed_completed' THEN 0 ELSE 1 END ASC,
                         ba.created_at DESC
             )
             SELECT jsonb_build_object(
                'reference', rep.public_reference,
                'created_at', to_char(f.last_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'),
                'customer_name', COALESCE(rep.customer_name, ''),
                'customer_slug', COALESCE(rep.customer_slug, ''),
                'workspace_name', COALESCE(rep.workspace_name, ''),
                'workspace_slug', COALESCE(rep.workspace_slug, ''),
                'model_alias', rep.model_alias,
                'routed_model_alias', rep.routed_model_alias,
                'provider_name', pb.name,
                'provider_slug', pb.slug,
                'credential_short_label', rep.credential_short_label,
                'credential_last4', rep.credential_last4,
                'http_status', rep.http_status,
                'latency_ms', f.latency_ms,
                'attempt_count', f.attempt_count,
                'outcome', f.outcome,
                'prompt_tokens', f.prompt_tokens,
                'completion_tokens', f.completion_tokens,
                'cached_prompt_tokens', f.cached_prompt_tokens,
                'reasoning_completion_tokens', f.reasoning_completion_tokens,
                'cache_write_prompt_tokens', f.cache_write_prompt_tokens,
                'customer_charge_nanos', f.total_customer_charge_nanos::text,
                'customer_charge_currency', f.customer_charge_currency,
                'provider_cost_nanos', f.total_provider_cost_nanos::text,
                'provider_cost_currency', f.provider_cost_currency,
                'settlement_certainty', COALESCE(rep.settlement_certainty, CASE WHEN f.any_pending THEN 'pending_reconciliation' ELSE 'verified' END),
                'reconciliation_status', COALESCE(rep.reconciliation_status, 'not_required')
             )
             FROM filtered f
             JOIN representative rep ON rep.req_key = f.req_key
             LEFT JOIN provider_businesses pb ON pb.id = rep.provider_id
             ORDER BY f.last_at DESC",
        )
        .bind(ws_filter)
        .bind(cust_filter)
        .bind(model_filter)
        .bind(outcome_filter)
        .bind(before_filter)
        .bind(clamped_limit)
        .fetch_all(&self.pool)
        .await?;

        let summary: Value = sqlx::query_scalar(
            "WITH base AS (
                SELECT COALESCE(a.operation_id, a.id) AS req_key,
                       a.execution,
                       a.usage_confidence,
                       a.settlement,
                       a.prompt_tokens,
                       a.completion_tokens,
                       COALESCE(pe.cached_prompt_tokens, cc.cached_prompt_tokens, rtc.cached_input_tokens) AS cached_prompt_tokens,
                       b.settlement_certainty,
                       b.reconciliation_status,
                       COALESCE(b.settled_payable_nanos, pe.amount_nanos) AS provider_nanos,
                       COALESCE(b.currency, pe.currency) AS provider_currency,
                       COALESCE((SELECT sum(-e.amount_nanos)::bigint FROM customer_balance_entries e WHERE e.attempt_id = a.id AND e.kind = 'charge'), cc.amount_nanos) AS customer_nanos,
                       COALESCE((SELECT e.currency FROM customer_balance_entries e WHERE e.attempt_id = a.id AND e.kind = 'charge' LIMIT 1), cc.currency) AS customer_currency
                FROM attempts a
                JOIN organizations o ON o.id = a.organization_id
                JOIN projects p ON p.id = a.project_id
                LEFT JOIN managed_attempt_routes r ON r.attempt_id = a.id
                LEFT JOIN request_token_categories rtc ON rtc.attempt_id = a.id
                LEFT JOIN provider_earning_breakdowns b ON b.attempt_id = a.id
                LEFT JOIN provider_earnings pe ON pe.attempt_id = a.id
                LEFT JOIN customer_charges cc ON cc.attempt_id = a.id
                WHERE ($1::text IS NULL OR p.route_slug = $1)
                  AND ($2::text IS NULL OR o.slug = $2)
                  AND (
                      $3::text IS NULL
                      OR COALESCE(NULLIF(r.pool_alias, ''), NULLIF(a.resource_id, ''), r.model_alias) ILIKE ('%' || $3 || '%')
                      OR COALESCE(r.model_alias, '') ILIKE ('%' || $3 || '%')
                  )
             ),
             grouped AS (
                SELECT req_key,
                       count(*)::bigint AS attempt_count,
                       bool_or(execution = 'confirmed_completed') AS any_completed,
                       bool_and(execution IN ('confirmed_not_executed', 'not_sent')) AS all_not_executed,
                       bool_or(
                           execution = 'may_have_executed'
                           OR settlement = 'reconciliation_required'
                           OR (execution = 'confirmed_completed' AND usage_confidence = 'unknown')
                           OR COALESCE(settlement_certainty, 'verified') <> 'verified'
                           OR COALESCE(reconciliation_status, 'not_required') IN ('pending_reconciliation', 'disputed')
                       ) AS any_pending,
                       COALESCE(max(prompt_tokens), 0)::bigint AS prompt_tokens,
                       COALESCE(max(completion_tokens), 0)::bigint AS completion_tokens,
                       COALESCE(max(cached_prompt_tokens), 0)::bigint AS cached_prompt_tokens,
                       COALESCE(sum(customer_nanos), 0)::bigint AS customer_nanos,
                       max(customer_currency) AS customer_currency,
                       COALESCE(sum(provider_nanos), 0)::bigint AS provider_nanos,
                       max(provider_currency) AS provider_currency
                FROM base
                GROUP BY req_key
             )
             SELECT jsonb_build_object(
                'total_requests', count(*)::bigint,
                'direct_completed', count(*) FILTER (WHERE any_completed AND attempt_count = 1 AND NOT any_pending)::bigint,
                'auto_failover', count(*) FILTER (WHERE any_completed AND attempt_count > 1 AND NOT any_pending)::bigint,
                'not_executed', count(*) FILTER (WHERE NOT any_completed AND all_not_executed)::bigint,
                'pending_verification', count(*) FILTER (WHERE NOT (any_completed AND NOT any_pending) AND NOT (NOT any_completed AND all_not_executed))::bigint,
                'prompt_tokens', COALESCE(sum(prompt_tokens), 0)::bigint::text,
                'completion_tokens', COALESCE(sum(completion_tokens), 0)::bigint::text,
                'cached_prompt_tokens', COALESCE(sum(cached_prompt_tokens), 0)::bigint::text,
                'customer_charges', COALESCE((
                    SELECT jsonb_agg(jsonb_build_object('currency', cur, 'amount_nanos', amt::text) ORDER BY cur)
                    FROM (
                        SELECT customer_currency AS cur, sum(customer_nanos)::bigint AS amt
                        FROM grouped
                        WHERE customer_currency IS NOT NULL AND customer_nanos > 0
                        GROUP BY customer_currency
                    ) c
                ), '[]'::jsonb),
                'provider_payables', COALESCE((
                    SELECT jsonb_agg(jsonb_build_object('currency', cur, 'amount_nanos', amt::text) ORDER BY cur)
                    FROM (
                        SELECT provider_currency AS cur, sum(provider_nanos)::bigint AS amt
                        FROM grouped
                        WHERE provider_currency IS NOT NULL AND provider_nanos > 0
                        GROUP BY provider_currency
                    ) p
                ), '[]'::jsonb)
             )
             FROM grouped",
        )
        .bind(ws_filter)
        .bind(cust_filter)
        .bind(model_filter)
        .fetch_one(&self.pool)
        .await?;

        let next_before = if rows.len() as i64 == clamped_limit {
            rows.last()
                .and_then(|row| row.get("created_at").and_then(Value::as_str))
                .map(str::to_owned)
        } else {
            None
        };

        Ok(json!({
            "summary": summary,
            "workspaces": workspaces,
            "data": rows,
            "next_before": next_before,
        }))
    }

    /// Direct platform-admin lookup of full multi-attempt routing, token, customer
    /// billing, and provider payable evidence by public `attempts.public_reference`
    /// (e.g. `run-1`). Strictly excludes message content and internal UUIDs.
    pub async fn platform_admin_request_evidence(
        &self,
        reference: &str,
    ) -> Result<Option<Value>, StoreError> {
        let trimmed = reference.trim();
        if trimmed.is_empty() || trimmed.len() > 80 {
            return Ok(None);
        }
        let target: Option<(
            uuid::Uuid,
            uuid::Uuid,
            uuid::Uuid,
            String,
            String,
            String,
            String,
        )> = sqlx::query_as(
            "SELECT COALESCE(a.operation_id, a.id), a.organization_id, a.project_id,
                        o.name, o.slug, p.name, p.route_slug
                 FROM attempts a
                 JOIN organizations o ON o.id = a.organization_id
                 JOIN projects p ON p.id = a.project_id
                 WHERE a.public_reference = $1",
        )
        .bind(trimmed)
        .fetch_optional(&self.pool)
        .await?;
        let Some((
            req_key,
            _org_id,
            _proj_id,
            customer_name,
            customer_slug,
            workspace_name,
            workspace_slug,
        )) = target
        else {
            return Ok(None);
        };

        let attempts: Vec<Value> = sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'reference', a.public_reference,
                'attempt_index', row_number() OVER (ORDER BY a.created_at ASC, a.id ASC),
                'model_alias', COALESCE(NULLIF(r.pool_alias, ''), NULLIF(a.resource_id, ''), r.model_alias),
                'routed_model_alias', r.model_alias,
                'provider_model', a.provider_model,
                'provider_name', pb.name,
                'provider_slug', pb.slug,
                'credential_short_label', m.short_label,
                'credential_alias', m.key_alias,
                'credential_last4', m.key_last4,
                'execution', a.execution,
                'usage_confidence', a.usage_confidence,
                'settlement', a.settlement,
                'http_status', rt.http_status,
                'latency_ms', rt.total_ms,
                'created_at', to_char(a.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                'completed_at', CASE WHEN a.completed_at IS NOT NULL THEN to_char(a.completed_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END,
                'prompt_tokens', a.prompt_tokens,
                'completion_tokens', a.completion_tokens,
                'cached_prompt_tokens', COALESCE(pe.cached_prompt_tokens, cc.cached_prompt_tokens, rtc.cached_input_tokens),
                'reasoning_completion_tokens', COALESCE(pe.reasoning_completion_tokens, cc.reasoning_completion_tokens, rtc.reasoning_output_tokens),
                'cache_write_prompt_tokens', COALESCE(pe.cache_write_prompt_tokens, cc.cache_write_prompt_tokens, rtc.cache_write_input_tokens),
                'customer_charge_nanos', COALESCE(
                    (SELECT sum(-e.amount_nanos)::bigint FROM customer_balance_entries e WHERE e.attempt_id = a.id AND e.kind = 'charge'),
                    cc.amount_nanos
                )::text,
                'customer_charge_currency', COALESCE(
                    (SELECT e.currency FROM customer_balance_entries e WHERE e.attempt_id = a.id AND e.kind = 'charge' LIMIT 1),
                    cc.currency
                ),
                'provider_cost_nanos', COALESCE(b.settled_payable_nanos, pe.amount_nanos)::text,
                'provider_cost_currency', COALESCE(b.currency, pe.currency),
                'settlement_certainty', COALESCE(b.settlement_certainty, 'verified'),
                'reconciliation_status', COALESCE(b.reconciliation_status, 'not_required'),
                'applied_time_band', b.applied_time_band,
                'agreement_timezone', b.timezone
             )
             FROM attempts a
             LEFT JOIN managed_attempt_routes r ON r.attempt_id = a.id
             LEFT JOIN vendor_supplier_ownership vso ON vso.vendor_id = r.vendor_id
             LEFT JOIN provider_businesses pb ON pb.id = vso.provider_id
             LEFT JOIN vendor_credential_metadata m ON m.vendor_id = r.vendor_id
             LEFT JOIN request_timings rt ON rt.attempt_id = a.id
             LEFT JOIN request_token_categories rtc ON rtc.attempt_id = a.id
             LEFT JOIN provider_earning_breakdowns b ON b.attempt_id = a.id
             LEFT JOIN provider_earnings pe ON pe.attempt_id = a.id
             LEFT JOIN customer_charges cc ON cc.attempt_id = a.id
             WHERE COALESCE(a.operation_id, a.id) = $1
             ORDER BY a.created_at ASC, a.id ASC",
        )
        .bind(req_key)
        .fetch_all(&self.pool)
        .await?;

        Ok(Some(json!({
            "reference": trimmed,
            "customer_name": customer_name,
            "customer_slug": customer_slug,
            "workspace_name": workspace_name,
            "workspace_slug": workspace_slug,
            "attempt_count": attempts.len(),
            "attempts": attempts,
        })))
    }
}
