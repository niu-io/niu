//! Transactional publication authority. Compiler implementations must be pure:
//! no credentials, network operations or reads outside the supplied input.
use crate::{RouteRegistryInputs, Store, StoreError};
use serde_json::Value;
use sqlx::{Postgres, Transaction};
use std::sync::Arc;

pub trait RouteRegistryCompiler: Send + Sync {
    fn static_identity(&self) -> &str;
    fn compile(&self, inputs: RouteRegistryInputs) -> Result<Value, StoreError>;
}

/// Server-only serialized compilation. It contains no credential material.
/// Endpoint and procurement metadata must never be projected directly to clients.
#[derive(Clone, Debug, Default)]
pub struct LiveRouteEligibility {
    /// Publication visible to the SQL statement that read these exclusions.
    pub generation: Option<i64>,
    pub unavailable: std::collections::BTreeSet<String>,
    pub cooling_down: std::collections::BTreeSet<uuid::Uuid>,
    pub cooldown_retry_after: std::collections::BTreeMap<uuid::Uuid, i32>,
    pub unhealthy_models:
        std::collections::BTreeMap<(uuid::Uuid, String), crate::ModelHealthExclusion>,
}

pub struct RouteRegistryPublication {
    pub generation: i64,
    pub static_identity: String,
    pub compiled: Value,
}

impl Store {
    /// Install before bootstrap, mutation handlers or dispatch workers are cloned.
    pub fn with_route_compiler(mut self, compiler: Arc<dyn RouteRegistryCompiler>) -> Self {
        self.route_compiler = Some(compiler);
        self
    }

    /// Bound publication contention without leaking settings to other pool users.
    /// The same limits cover bootstrap, domain writes and the final publication.
    async fn begin_route_publication(&self) -> Result<Transaction<'static, Postgres>, StoreError> {
        let mut tx = self.begin_tx().await?;
        sqlx::query("SELECT set_config('lock_timeout','1s',true), set_config('statement_timeout','5s',true)")
            .execute(&mut *tx)
            .await?;
        // Must precede every domain row lock to establish one lock ordering.
        sqlx::query("SELECT pg_advisory_xact_lock(716554)")
            .execute(&mut *tx)
            .await?;
        Ok(tx)
    }

    pub(crate) async fn begin_route_write(
        &self,
    ) -> Result<Transaction<'static, Postgres>, StoreError> {
        let mut tx = self.begin_route_publication().await?;
        let active_identity: Option<String> = sqlx::query_scalar(
            "SELECT g.static_identity FROM routing_registry_active a JOIN routing_registry_generations g ON g.generation=a.generation"
        ).fetch_optional(&mut *tx).await?;
        if let Some(identity) = active_identity {
            let compiler = self.route_compiler.as_ref().ok_or(StoreError::Conflict)?;
            if identity != compiler.static_identity() {
                return Err(StoreError::Conflict);
            }
        }
        sqlx::query("SELECT set_config('niu.registry_writer','v1',true)")
            .execute(&mut *tx)
            .await?;
        Ok(tx)
    }

    pub(crate) async fn commit_route_write(
        &self,
        mut tx: Transaction<'static, Postgres>,
    ) -> Result<(), StoreError> {
        if let Some(compiler) = &self.route_compiler {
            let (dirty, current): (Option<String>, Option<String>) = sqlx::query_as(
                "SELECT current_setting('niu.registry_dirty', true), \
                 (SELECT g.static_identity FROM routing_registry_active a JOIN routing_registry_generations g ON g.generation=a.generation)"
            ).fetch_one(&mut *tx).await?;
            if current
                .as_deref()
                .is_some_and(|identity| identity != compiler.static_identity())
            {
                return Err(StoreError::Conflict);
            }
            if dirty.as_deref() == Some("1") || current.is_none() {
                let compiled =
                    compiler.compile(Self::routing_registry_inputs_in_tx(&mut tx).await?)?;
                Self::publish_compilation(&mut tx, compiler.as_ref(), compiled).await?;
            }
        }
        sqlx::query("SELECT set_config('niu.registry_dirty','0',true)")
            .execute(&mut *tx)
            .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    async fn publish_compilation(
        tx: &mut Transaction<'_, Postgres>,
        compiler: &dyn RouteRegistryCompiler,
        compiled: Value,
    ) -> Result<(), StoreError> {
        struct ByteCounter(usize);
        impl std::io::Write for ByteCounter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0 = self.0.saturating_add(buf.len());
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut counter = ByteCounter(0);
        if !compiled.is_object()
            || serde_json::to_writer(&mut counter, &compiled).is_err()
            || counter.0 > 16 * 1024 * 1024
        {
            return Err(StoreError::InvalidVendor);
        }
        let offer_revisions = compiled
            .get("offers")
            .cloned()
            .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
        let generation: i64 = sqlx::query_scalar(
            "INSERT INTO routing_registry_generations(static_identity,compiled,offer_revisions) VALUES($1,$2,$3) RETURNING generation"
        ).bind(compiler.static_identity()).bind(compiled).bind(offer_revisions).fetch_one(&mut **tx).await?;
        sqlx::query("INSERT INTO routing_registry_active(singleton,generation) VALUES(true,$1) ON CONFLICT(singleton) DO UPDATE SET generation=EXCLUDED.generation")
            .bind(generation).execute(&mut **tx).await?;
        sqlx::query("SELECT set_config('niu.registry_dirty','0',true)")
            .execute(&mut **tx)
            .await?;
        Ok(())
    }

    /// All initial imports and static configuration become visible together.
    /// Existing configurations are never overwritten. Replacing static inputs
    /// requires the operator's expected current generation; matching restarts
    /// remain idempotent even when that one-time expectation is still supplied.
    pub async fn bootstrap_route_registry(
        &self,
        seeds: Vec<(crate::VendorInput, Vec<crate::VendorModelInput>)>,
        expected_generation: Option<i64>,
    ) -> Result<(), StoreError> {
        let compiler = self.route_compiler.as_ref().ok_or(StoreError::Conflict)?;
        let mut tx = self.begin_route_publication().await?;
        let active: Option<(i64, String, Value)> = sqlx::query_as(
            "SELECT a.generation,g.static_identity,g.compiled FROM routing_registry_active a JOIN routing_registry_generations g ON g.generation=a.generation"
        ).fetch_optional(&mut *tx).await?;
        if let Some((generation, identity, _)) = &active {
            if identity != compiler.static_identity() && Some(*generation) != expected_generation {
                return Err(StoreError::Conflict);
            }
        } else if expected_generation.is_some() {
            return Err(StoreError::Conflict);
        }
        sqlx::query("SELECT set_config('niu.registry_writer','v1',true)")
            .execute(&mut *tx)
            .await?;
        let mut changed = false;
        for (input, models) in seeds {
            changed |= Self::seed_vendor_in_tx(&mut tx, input, models).await?;
        }
        // One-time backfill for legacy OpenAI-compatible Chat models imported
        // before default-allow Chat capability semantics (niu-lb2h). Runs once
        // inside the published routing-registry transaction so future explicit
        // operator disable overrides are never overwritten on restart.
        // Guard against rolling upgrades where migrations 0457 / 0463 have not
        // applied yet so the backfill never fires `supplier_model_requires_new_review`
        // and invalidates active commercial provider offers.
        let has_backfills_table: Option<String> =
            sqlx::query_scalar("SELECT to_regclass('registry_capability_backfills')::text")
                .fetch_one(&mut *tx)
                .await?;
        let has_backfill_trigger_guard: bool = if has_backfills_table.is_some() {
            sqlx::query_scalar(
                "SELECT CASE \
                     WHEN to_regprocedure('niu_invalidate_supplier_model_qualification()') IS NOT NULL \
                     THEN pg_get_functiondef(to_regprocedure('niu_invalidate_supplier_model_qualification()')) \
                          LIKE '%niu.capability_backfill%' \
                     ELSE FALSE \
                 END",
            )
            .fetch_one(&mut *tx)
            .await?
        } else {
            false
        };
        let backfill_inserted: Option<String> = if has_backfill_trigger_guard {
            sqlx::query_scalar(
                "INSERT INTO registry_capability_backfills(name) \
                 VALUES('openai_chat_default_capabilities_v2') \
                 ON CONFLICT (name) DO NOTHING RETURNING name",
            )
            .fetch_optional(&mut *tx)
            .await?
        } else {
            None
        };
        if backfill_inserted.is_some() {
            sqlx::query("SELECT set_config('niu.capability_backfill', 'v2', true)")
                .execute(&mut *tx)
                .await?;
            let candidates: Vec<(String, String, Value)> = sqlx::query_as(
                "SELECT vm.alias, vm.upstream_model, vm.capabilities \
                 FROM vendor_models vm \
                 JOIN vendors v ON v.id = vm.vendor_id \
                 WHERE v.adapter IN ('openai', 'openrouter') \
                 FOR UPDATE OF vm",
            )
            .fetch_all(&mut *tx)
            .await?;
            for (alias, upstream, mut caps) in candidates {
                if upgrade_legacy_openai_chat_capabilities(&alias, &upstream, &mut caps) {
                    sqlx::query(
                        "UPDATE vendor_models \
                         SET capabilities = $2, revision = revision + 1, updated_at = now() \
                         WHERE alias = $1",
                    )
                    .bind(&alias)
                    .bind(caps)
                    .execute(&mut *tx)
                    .await?;
                    changed = true;
                }
            }
        }
        // One-time backfill for legacy imported OpenRouter Chat routes whose
        // `/v1/models` metadata omitted explicit `responses` / `messages` flags
        // even though OpenRouter natively serves both `/api/v1/responses` and
        // `/api/v1/messages` across text Chat models (niu-e8z1.39).
        let has_v3_backfill_trigger_guard: bool = if has_backfills_table.is_some() {
            sqlx::query_scalar(
                "SELECT CASE \
                     WHEN to_regprocedure('niu_invalidate_supplier_model_qualification()') IS NOT NULL \
                     THEN pg_get_functiondef(to_regprocedure('niu_invalidate_supplier_model_qualification()')) \
                          LIKE '%openrouter_multi_protocol_v3%' \
                     ELSE FALSE \
                 END",
            )
            .fetch_one(&mut *tx)
            .await?
        } else {
            false
        };
        let v3_backfill_inserted: Option<String> = if has_v3_backfill_trigger_guard {
            sqlx::query_scalar(
                "INSERT INTO registry_capability_backfills(name) \
                 VALUES('openrouter_multi_protocol_capabilities_v3') \
                 ON CONFLICT (name) DO NOTHING RETURNING name",
            )
            .fetch_optional(&mut *tx)
            .await?
        } else {
            None
        };
        if v3_backfill_inserted.is_some() {
            sqlx::query(
                "SELECT set_config('niu.capability_backfill', 'openrouter_multi_protocol_v3', true)",
            )
            .execute(&mut *tx)
            .await?;
            let candidates: Vec<(String, String, Value)> = sqlx::query_as(
                "SELECT vm.alias, vm.upstream_model, vm.capabilities \
                 FROM vendor_models vm \
                 JOIN vendors v ON v.id = vm.vendor_id \
                 WHERE v.adapter = 'openrouter' \
                 FOR UPDATE OF vm",
            )
            .fetch_all(&mut *tx)
            .await?;
            for (alias, upstream, mut caps) in candidates {
                if upgrade_legacy_openrouter_multi_protocol_capabilities(
                    &alias, &upstream, &mut caps,
                ) {
                    sqlx::query(
                        "UPDATE vendor_models \
                         SET capabilities = $2, revision = revision + 1, updated_at = now() \
                         WHERE alias = $1",
                    )
                    .bind(&alias)
                    .bind(caps)
                    .execute(&mut *tx)
                    .await?;
                    changed = true;
                }
            }
        }
        // One-time backfill clearing untouched legacy default `max_output_tokens`
        // (4096 / 16384) stored in `vendor_models.pricing` JSONB so routes inherit
        // `catalog.max_completion_tokens` instead of clamping 131K-943K models to 16K
        // while preserving any explicit operator override (niu-e8z1.45).
        let nullable_max_out_backfill: Option<String> = if has_backfills_table.is_some() {
            sqlx::query_scalar(
                "INSERT INTO registry_capability_backfills(name) \
                 VALUES('nullable_route_max_output_tokens_v1') \
                 ON CONFLICT (name) DO NOTHING RETURNING name",
            )
            .fetch_optional(&mut *tx)
            .await?
        } else {
            None
        };
        if nullable_max_out_backfill.is_some() {
            let cleared = sqlx::query(
                "UPDATE vendor_models \
                 SET pricing = pricing - 'max_output_tokens', \
                     revision = revision + 1, \
                     updated_at = now() \
                 WHERE pricing IS NOT NULL \
                   AND pricing ? 'max_output_tokens' \
                   AND (pricing->>'max_output_tokens') IN ('4096', '16384')",
            )
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if cleared > 0 {
                changed = true;
            }
        }
        // Validate before either publication or an idempotent restart succeeds.
        // The pure compiler also validates required static credential references.
        let compiled = compiler.compile(Self::routing_registry_inputs_in_tx(&mut tx).await?)?;
        if changed
            || active.as_ref().is_none_or(|(_, identity, prior)| {
                identity != compiler.static_identity() || prior != &compiled
            })
        {
            Self::publish_compilation(&mut tx, compiler.as_ref(), compiled).await?;
        }
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Persist the selected video generation with its new durable attempt.
    pub async fn prepare_gateway_attempt_with_generation(
        &self,
        scope: crate::TenantScope,
        model: &str,
        task_id: Option<&str>,
        revision: &str,
        generation: Option<i64>,
    ) -> Result<(uuid::Uuid, uuid::Uuid), StoreError> {
        let mut tx = self.begin_tx().await?;
        let operation = uuid::Uuid::new_v4();
        let attempt = uuid::Uuid::new_v4();
        Self::insert_gateway_attempt(
            &mut *tx, scope, operation, attempt, model, task_id, revision,
        )
        .await?;
        Self::insert_route_generation(&mut *tx, attempt, generation).await?;
        crate::commit_tx(tx).await?;
        Ok((operation, attempt))
    }

    pub(crate) async fn insert_route_generation<'e>(
        executor: impl sqlx::Executor<'e, Database = Postgres>,
        attempt: uuid::Uuid,
        generation: Option<i64>,
    ) -> Result<(), StoreError> {
        if let Some(generation) = generation {
            sqlx::query(
                "INSERT INTO attempt_route_generations(attempt_id,generation) VALUES($1,$2)",
            )
            .bind(attempt)
            .bind(generation)
            .execute(executor)
            .await?;
        }
        Ok(())
    }

    pub(crate) async fn validate_published_offer_binding(
        tx: &mut Transaction<'_, Postgres>,
        attempt: uuid::Uuid,
        alias: &str,
    ) -> Result<(), StoreError> {
        let matches: bool = sqlx::query_scalar(
            "SELECT NOT EXISTS(SELECT 1 FROM attempt_route_generations b JOIN routing_registry_generations g ON g.generation=b.generation LEFT JOIN provider_attempt_offers o ON o.attempt_id=b.attempt_id WHERE b.attempt_id=$1 AND (COALESCE(g.offer_revisions, g.compiled->'offers')->$2->>'current_revision') IS DISTINCT FROM o.revision_id::text)"
        ).bind(attempt).bind(alias).fetch_one(&mut **tx).await?;
        if !matches {
            return Err(StoreError::ManagedRouteChanged);
        }
        Ok(())
    }

    pub fn route_registry_static_identity(&self) -> Option<&str> {
        self.route_compiler
            .as_ref()
            .map(|compiler| compiler.static_identity())
    }

    /// Only clock-dependent or revocable exclusions; no route definitions.
    /// A blocked eligibility read must fail closed rather than occupy a catalog
    /// connection indefinitely. Transaction-local bounds do not alter the pool.
    pub async fn route_registry_live_eligibility(
        &self,
    ) -> Result<LiveRouteEligibility, StoreError> {
        let has_model_health = self.has_vendor_model_health_table().await?;
        let health_json_expr = if has_model_health {
            "COALESCE((SELECT jsonb_agg(jsonb_build_object(\
                'vendor_id', mh.vendor_id, \
                'model_alias', mh.model_alias, \
                'status', mh.status, \
                'http_status', mh.http_status, \
                'unhealthy_until', CASE WHEN mh.unhealthy_until IS NOT NULL THEN to_char(mh.unhealthy_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END, \
                'cooling_down', COALESCE(mh.unhealthy_until > statement_timestamp(), FALSE), \
                'awaiting_verification', NOT COALESCE(mh.unhealthy_until > statement_timestamp(), FALSE), \
                'retry_after_seconds', CASE WHEN mh.unhealthy_until > statement_timestamp() THEN GREATEST(1, CEIL(EXTRACT(EPOCH FROM (mh.unhealthy_until - statement_timestamp())))::int) ELSE NULL END, \
                'retry_after_until', CASE WHEN mh.retry_after_until IS NOT NULL THEN to_char(mh.retry_after_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END, \
                'retry_after_remaining_seconds', CASE WHEN mh.retry_after_until > statement_timestamp() THEN GREATEST(1, CEIL(EXTRACT(EPOCH FROM (mh.retry_after_until - statement_timestamp())))::int) ELSE NULL END, \
                'auto_recheck_state', mh.auto_recheck_state, \
                'auto_recheck_blocked_reason', mh.auto_recheck_blocked_reason\
            )) FROM vendor_model_health mh WHERE niu_vendor_model_health_isolated(mh.vendor_id, mh.model_alias)), '[]'::jsonb)"
        } else {
            "'[]'::jsonb"
        };
        let query = format!(
            "SELECT ARRAY(SELECT model_alias FROM provider_offers WHERE NOT niu_supplier_model_route_available(model_alias)), \
                    ARRAY(SELECT v.id FROM vendors v WHERE niu_vendor_cooldown_isolated(v.id)), \
                    COALESCE((SELECT jsonb_agg(jsonb_build_object(\
                        'vendor_id', c.vendor_id, \
                        'remaining', GREATEST(1, CEIL(EXTRACT(EPOCH FROM (GREATEST(COALESCE(c.retry_after_until, '-infinity'::timestamptz), COALESCE(c.cooldown_until, '-infinity'::timestamptz)) - statement_timestamp())))::int)\
                    )) FROM vendor_cooldowns c \
                       WHERE niu_vendor_cooldown_isolated(c.vendor_id) \
                         AND GREATEST(COALESCE(c.retry_after_until, '-infinity'::timestamptz), COALESCE(c.cooldown_until, '-infinity'::timestamptz)) > statement_timestamp()), '[]'::jsonb), \
                    {health_json_expr}, (SELECT generation FROM routing_registry_active)"
        );
        let row: (Vec<String>, Vec<uuid::Uuid>, Value, Value, Option<i64>) =
            sqlx::query_as(&query).fetch_one(&self.pool).await?;
        let mut cooldown_retry_after = std::collections::BTreeMap::new();
        if let Some(entries) = row.2.as_array() {
            for entry in entries {
                if let (Some(vendor_id), Some(rem)) = (
                    entry
                        .get("vendor_id")
                        .and_then(Value::as_str)
                        .and_then(|s| uuid::Uuid::parse_str(s).ok()),
                    entry
                        .get("remaining")
                        .and_then(Value::as_i64)
                        .and_then(|v| i32::try_from(v).ok()),
                ) {
                    cooldown_retry_after.insert(vendor_id, rem);
                }
            }
        }
        let mut unhealthy_models = std::collections::BTreeMap::new();
        if let Some(entries) = row.3.as_array() {
            for entry in entries {
                if let (Some(vendor_id), Some(model_alias), Some(status)) = (
                    entry
                        .get("vendor_id")
                        .and_then(Value::as_str)
                        .and_then(|s| uuid::Uuid::parse_str(s).ok()),
                    entry.get("model_alias").and_then(Value::as_str),
                    entry.get("status").and_then(Value::as_str),
                ) {
                    let http_status = entry
                        .get("http_status")
                        .and_then(Value::as_i64)
                        .and_then(|v| i32::try_from(v).ok());
                    let unhealthy_until = entry
                        .get("unhealthy_until")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let cooling_down = entry
                        .get("cooling_down")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let awaiting_verification = entry
                        .get("awaiting_verification")
                        .and_then(Value::as_bool)
                        .unwrap_or(!cooling_down);
                    let retry_after_seconds = entry
                        .get("retry_after_seconds")
                        .and_then(Value::as_i64)
                        .and_then(|v| i32::try_from(v).ok());
                    let retry_after_until = entry
                        .get("retry_after_until")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let retry_after_remaining_seconds = entry
                        .get("retry_after_remaining_seconds")
                        .and_then(Value::as_i64)
                        .and_then(|v| i32::try_from(v).ok());
                    let auto_recheck_state = entry
                        .get("auto_recheck_state")
                        .and_then(Value::as_str)
                        .unwrap_or("idle")
                        .to_owned();
                    let auto_recheck_blocked_reason = entry
                        .get("auto_recheck_blocked_reason")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    unhealthy_models.insert(
                        (vendor_id, model_alias.to_owned()),
                        crate::ModelHealthExclusion {
                            status: status.to_owned(),
                            http_status,
                            unhealthy_until,
                            cooling_down,
                            awaiting_verification,
                            retry_after_seconds,
                            retry_after_until,
                            retry_after_remaining_seconds,
                            auto_recheck_state,
                            auto_recheck_blocked_reason,
                        },
                    );
                }
            }
        }
        Ok(LiveRouteEligibility {
            generation: row.4,
            unavailable: row.0.into_iter().collect(),
            cooling_down: row.1.into_iter().collect(),
            cooldown_retry_after,
            unhealthy_models,
        })
    }

    /// A batch read for discovery and selection. Never use a catalog listing
    /// or the presence of a configured API key as delivery evidence.
    pub async fn verified_managed_models(
        &self,
        aliases: &[&str],
        excluded: &[uuid::Uuid],
    ) -> Result<std::collections::BTreeMap<String, i64>, StoreError> {
        if aliases.is_empty() {
            return Ok(Default::default());
        }
        let rows: Vec<(String, i64)> = sqlx::query_as(include_str!("managed_route_evidence.sql"))
            .bind(aliases)
            .bind(excluded)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows.into_iter().collect())
    }

    /// Probe only the latest meaningful dispatch for each static alias and revision.
    /// Caller validation failures and throttling do not revoke a previous success.
    pub async fn static_route_evidence(
        &self,
        revisions: &std::collections::BTreeMap<String, String>,
    ) -> Result<std::collections::BTreeMap<String, String>, StoreError> {
        if revisions.is_empty() {
            return Ok(Default::default());
        }
        let rows: Vec<(String, String)> = sqlx::query_as(
            r#"SELECT route.alias, evidence.outcome
               FROM unnest($1::text[], $2::text[]) AS route(alias, revision)
               CROSS JOIN LATERAL (
                   SELECT CASE
                       WHEN f.upstream_http_status = 404 THEN 'upstream_model_not_found'
                       WHEN f.kind = 'upstream_region_unavailable' THEN 'upstream_region_unavailable'
                       WHEN f.kind IS NOT NULL THEN 'upstream_unavailable'
                       ELSE 'verified'
                   END AS outcome
                   FROM attempts a
                   LEFT JOIN request_failures f ON f.attempt_id = a.id
                   WHERE a.resource_id = route.alias AND a.offer_revision = route.revision
                     AND a.dispatched_at IS NOT NULL
                     AND ((a.execution = 'confirmed_completed' AND f.attempt_id IS NULL)
                          OR f.kind IN ('upstream_region_unavailable','upstream_account_restricted',
                                        'upstream_timeout','upstream_connection_error',
                                        'upstream_transport_error','upstream_invalid_response')
                          OR f.upstream_http_status IN (401,403,404)
                          OR f.upstream_http_status >= 500)
                   ORDER BY a.dispatched_at DESC, a.id DESC LIMIT 1
               ) evidence"#,
        )
        .bind(revisions.keys().collect::<Vec<_>>())
        .bind(revisions.values().collect::<Vec<_>>())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    pub async fn record_image_delivery(
        &self,
        scope: crate::TenantScope,
        attempt: uuid::Uuid,
        key: &str,
    ) -> Result<(), StoreError> {
        sqlx::query("INSERT INTO verified_image_deliveries(route_key,attempt_id)
                     SELECT $1,a.id FROM attempts a WHERE a.id=$2 AND a.organization_id=$3 AND a.project_id=$4
                       AND a.execution='confirmed_completed'
                     ON CONFLICT(route_key) DO UPDATE SET attempt_id=EXCLUDED.attempt_id, recorded_at=clock_timestamp()")
            .bind(key).bind(attempt).bind(scope.organization_id).bind(scope.project_id).execute(&self.pool).await?;
        Ok(())
    }

    pub async fn verified_image_routes(
        &self,
        keys: &[String],
    ) -> Result<std::collections::BTreeSet<String>, StoreError> {
        if keys.is_empty() {
            return Ok(Default::default());
        }
        let rows: Vec<String> = sqlx::query_scalar(
            "SELECT route_key FROM verified_image_deliveries WHERE route_key=ANY($1)",
        )
        .bind(keys)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().collect())
    }

    pub async fn route_registry_generation(&self) -> Result<Option<i64>, StoreError> {
        Ok(
            sqlx::query_scalar("SELECT generation FROM routing_registry_active")
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn route_registry_publication(
        &self,
        generation: i64,
    ) -> Result<RouteRegistryPublication, StoreError> {
        let row: (String, Value) = sqlx::query_as(
            "SELECT static_identity,compiled FROM routing_registry_generations WHERE generation=$1",
        )
        .bind(generation)
        .fetch_one(&self.pool)
        .await?;
        Ok(RouteRegistryPublication {
            generation,
            static_identity: row.0,
            compiled: row.1,
        })
    }
}

/// Upgrade a legacy imported OpenAI-compatible Chat route whose capability flags
/// defaulted to `false` when upstream `/v1/models` omitted `supported_parameters`
/// (or declared `tools` / `response_format` / `structured_outputs`).
/// Non-chat modalities, embeddings, and video routes are never modified.
fn upgrade_legacy_openai_chat_capabilities(
    alias: &str,
    upstream_model: &str,
    capabilities: &mut Value,
) -> bool {
    let Some(object) = capabilities.as_object_mut() else {
        return false;
    };
    if object
        .get("supports_embeddings")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || object
            .get("video_schema")
            .is_some_and(|schema| !schema.is_null())
        || niu_media::has_non_chat_modality_token(alias)
        || niu_media::has_non_chat_modality_token(upstream_model)
    {
        return false;
    }
    let catalog = object.get("catalog");
    let non_text_output = catalog
        .and_then(|c| c.get("output_modalities"))
        .and_then(Value::as_array)
        .is_some_and(|modes| {
            !modes.is_empty() && !modes.iter().any(|m| m.as_str() == Some("text"))
        });
    if non_text_output {
        return false;
    }
    // Upstream /v1/models responses often emit partial supported_parameters
    // arrays (e.g. Qiniu advertising only ["tools"] while supporting JSON
    // output). Never infer default-deny for modern OpenAI-compatible Chat
    // routes; operators can still disable individual flags explicitly after
    // the one-time backfill.
    let mut modified = false;
    for key in [
        "supports_tool_calls",
        "supports_streaming_tool_calls",
        "supports_structured_output",
    ] {
        if object.get(key).and_then(Value::as_bool) != Some(true) {
            object.insert(key.into(), Value::Bool(true));
            modified = true;
        }
    }
    modified
}

/// Upgrade a legacy imported OpenRouter Chat route so `/v1/responses` and
/// `/v1/messages` (including streaming and tools) are enabled by default
/// without invalidating commercial provider offers. Operators can still
/// explicitly disable individual flags afterwards.
fn upgrade_legacy_openrouter_multi_protocol_capabilities(
    alias: &str,
    upstream_model: &str,
    capabilities: &mut Value,
) -> bool {
    let Some(object) = capabilities.as_object_mut() else {
        return false;
    };
    if object
        .get("supports_embeddings")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || object
            .get("video_schema")
            .is_some_and(|schema| !schema.is_null())
        || niu_media::has_non_chat_modality_token(alias)
        || niu_media::has_non_chat_modality_token(upstream_model)
    {
        return false;
    }
    let catalog = object.get("catalog");
    let non_text_output = catalog
        .and_then(|c| c.get("output_modalities"))
        .and_then(Value::as_array)
        .is_some_and(|modes| {
            !modes.is_empty() && !modes.iter().any(|m| m.as_str() == Some("text"))
        });
    if non_text_output {
        return false;
    }
    let mut modified = false;
    for key in [
        "supports_responses",
        "supports_messages",
        "supports_messages_streaming",
        "supports_messages_tools",
        "supports_messages_streaming_tools",
    ] {
        if object.get(key).and_then(Value::as_bool) != Some(true) {
            object.insert(key.into(), Value::Bool(true));
            modified = true;
        }
    }
    modified
}
