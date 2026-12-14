//! Durable per-key model discovery receipts, per-model readiness tracking,
//! canonical admin model index, and workspace catalog empty-state queries (J1 / B1 / G1).
//!
//! All read queries in this module are strictly side-effect free: opening a page
//! never performs upstream discovery or mutates credentials.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use uuid::Uuid;

use crate::{Store, StoreError};

/// Validated canonical discovery receipt status persisted in `vendor_discovery_receipts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiscoveryReceiptStatus {
    Unknown,
    Running,
    SucceededNonempty,
    SucceededEmpty,
    Timeout,
    RateLimited,
    RegionRestricted,
    CredentialRejected,
    Unsupported,
    Incomplete,
    TransientError,
}

impl DiscoveryReceiptStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Running => "running",
            Self::SucceededNonempty => "succeeded_nonempty",
            Self::SucceededEmpty => "succeeded_empty",
            Self::Timeout => "timeout",
            Self::RateLimited => "rate_limited",
            Self::RegionRestricted => "region_restricted",
            Self::CredentialRejected => "credential_rejected",
            Self::Unsupported => "unsupported",
            Self::Incomplete => "incomplete",
            Self::TransientError => "transient_error",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "running" => Self::Running,
            "succeeded_nonempty" => Self::SucceededNonempty,
            "succeeded_empty" => Self::SucceededEmpty,
            "timeout" => Self::Timeout,
            "rate_limited" => Self::RateLimited,
            "region_restricted" => Self::RegionRestricted,
            "credential_rejected" => Self::CredentialRejected,
            "unsupported" => Self::Unsupported,
            "incomplete" => Self::Incomplete,
            "transient_error" => Self::TransientError,
            _ => Self::Unknown,
        }
    }
}

/// Validated per-model readiness stage persisted in `vendor_model_readiness`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelReadinessStage {
    Discovered,
    CheckingPricing,
    Verifying,
    Ready,
    PricingRequired,
    Restricted,
    MismatchSuspended,
    VerificationFailed,
    Paused,
}

impl ModelReadinessStage {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Discovered => "discovered",
            Self::CheckingPricing => "checking_pricing",
            Self::Verifying => "verifying",
            Self::Ready => "ready",
            Self::PricingRequired => "pricing_required",
            Self::Restricted => "restricted",
            Self::MismatchSuspended => "mismatch_suspended",
            Self::VerificationFailed => "verification_failed",
            Self::Paused => "paused",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "checking_pricing" => Self::CheckingPricing,
            "verifying" => Self::Verifying,
            "ready" => Self::Ready,
            "pricing_required" => Self::PricingRequired,
            "restricted" => Self::Restricted,
            "mismatch_suspended" => Self::MismatchSuspended,
            "verification_failed" => Self::VerificationFailed,
            "paused" => Self::Paused,
            _ => Self::Discovered,
        }
    }

    pub fn is_preparing(self) -> bool {
        matches!(
            self,
            Self::Discovered | Self::CheckingPricing | Self::Verifying
        )
    }

    pub fn is_unavailable(self) -> bool {
        matches!(
            self,
            Self::PricingRequired
                | Self::Restricted
                | Self::MismatchSuspended
                | Self::VerificationFailed
                | Self::Paused
        )
    }
}

/// Single model returned by an authenticated, complete upstream catalog response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredCatalogModel {
    pub upstream_model: String,
    pub canonical_model_id: String,
    pub display_name: Option<String>,
    pub catalog_metadata: Value,
    /// When the provider exposes an explicit verified pricing basis (or does not
    /// require one, e.g. personal/internal credentials), `default_missing_price_stage`
    /// guides the initial readiness stage if no active route+price exists yet.
    pub initial_unpriced_stage: ModelReadinessStage,
    pub initial_unpriced_error_code: Option<String>,
}

/// Claimed discovery work item handed to the background discovery worker.
#[derive(Debug, Clone)]
pub struct VendorDiscoveryClaim {
    pub vendor_id: Uuid,
    pub provider_id: Uuid,
    pub credential_version: i64,
    pub generation: i64,
    pub attempt_count: i32,
}

/// Result of `list_admin_models`.
#[derive(Debug, Clone, Serialize)]
pub struct AdminModelsResponse {
    pub provider: Option<Value>,
    pub configured_sources: Value,
    pub providers: Vec<Value>,
    pub summary: Value,
    pub data: Vec<Value>,
}

/// Workspace catalog empty-state classification (strictly free of supplier/economic leaks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceCatalogState {
    Ready,
    NoConfiguredSources,
    DiscoveryPending,
    NoGrant,
    NoVisibleModels,
}

impl WorkspaceCatalogState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::NoConfiguredSources => "no_configured_sources",
            Self::DiscoveryPending => "discovery_pending",
            Self::NoGrant => "no_grant",
            Self::NoVisibleModels => "no_visible_models",
        }
    }
}

impl Store {
    /// Enqueue or expedite durable model discovery for a saved vendor credential.
    /// Preserves any prior completed discovery evidence until the new attempt settles.
    pub async fn enqueue_vendor_discovery(&self, vendor_id: Uuid) -> Result<bool, StoreError> {
        let affected = sqlx::query(
            r#"
            INSERT INTO vendor_discovery_receipts (
                vendor_id,
                provider_id,
                credential_version,
                status,
                discovered_count,
                next_check_at
            )
            SELECT
                v.id,
                own.provider_id,
                v.credential_effective_revision,
                'unknown',
                NULL,
                statement_timestamp()
            FROM vendors v
            JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
            JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
            WHERE v.id = $1
              AND v.enabled
              AND octet_length(v.credential_ciphertext) > 0
            ON CONFLICT (vendor_id) DO UPDATE SET
                provider_id = EXCLUDED.provider_id,
                credential_version = EXCLUDED.credential_version,
                generation = CASE
                    WHEN vendor_discovery_receipts.credential_version <> EXCLUDED.credential_version
                      OR vendor_discovery_receipts.provider_id <> EXCLUDED.provider_id
                    THEN vendor_discovery_receipts.generation + 1
                    ELSE vendor_discovery_receipts.generation
                END,
                status = CASE
                    WHEN vendor_discovery_receipts.credential_version <> EXCLUDED.credential_version
                      OR vendor_discovery_receipts.provider_id <> EXCLUDED.provider_id
                    THEN 'unknown'
                    ELSE vendor_discovery_receipts.status
                END,
                discovered_count = CASE
                    WHEN vendor_discovery_receipts.credential_version <> EXCLUDED.credential_version
                      OR vendor_discovery_receipts.provider_id <> EXCLUDED.provider_id
                    THEN NULL
                    ELSE vendor_discovery_receipts.discovered_count
                END,
                lease_owner = CASE
                    WHEN vendor_discovery_receipts.credential_version <> EXCLUDED.credential_version
                      OR vendor_discovery_receipts.provider_id <> EXCLUDED.provider_id
                    THEN NULL
                    ELSE vendor_discovery_receipts.lease_owner
                END,
                lease_expires_at = CASE
                    WHEN vendor_discovery_receipts.credential_version <> EXCLUDED.credential_version
                      OR vendor_discovery_receipts.provider_id <> EXCLUDED.provider_id
                    THEN NULL
                    ELSE vendor_discovery_receipts.lease_expires_at
                END,
                next_check_at = CASE
                    WHEN vendor_discovery_receipts.credential_version = EXCLUDED.credential_version
                     AND vendor_discovery_receipts.provider_id = EXCLUDED.provider_id
                     AND vendor_discovery_receipts.status = 'running'
                     AND vendor_discovery_receipts.lease_expires_at > statement_timestamp()
                    THEN vendor_discovery_receipts.next_check_at
                    ELSE statement_timestamp()
                END,
                updated_at = statement_timestamp()
            "#,
        )
        .bind(vendor_id)
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(affected > 0)
    }

    /// Stop scheduled discovery and invalidate any in-flight lease when a key is
    /// paused or retired, while preserving its historical last lookup outcome & timestamp (.57).
    pub async fn pause_vendor_discovery(&self, vendor_id: Uuid) -> Result<(), StoreError> {
        sqlx::query(
            r#"
            UPDATE vendor_discovery_receipts
            SET
                next_check_at = NULL,
                lease_owner = NULL,
                lease_expires_at = NULL,
                generation = generation + 1,
                status = CASE WHEN status = 'running' THEN 'unknown' ELSE status END,
                updated_at = statement_timestamp()
            WHERE vendor_id = $1
            "#,
        )
        .bind(vendor_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Backfill `vendor_discovery_receipts` (`status = 'unknown'`, due immediately) for
    /// any enabled saved vendor key that does not yet have a receipt (e.g. upgraded installs).
    pub async fn seed_missing_vendor_discovery_receipts(&self) -> Result<u64, StoreError> {
        let affected = sqlx::query(
            r#"
            INSERT INTO vendor_discovery_receipts (
                vendor_id,
                provider_id,
                credential_version,
                status,
                discovered_count,
                next_check_at
            )
            SELECT
                v.id,
                own.provider_id,
                v.credential_effective_revision,
                'unknown',
                NULL,
                statement_timestamp()
            FROM vendors v
            JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
            JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
            WHERE v.enabled
              AND octet_length(v.credential_ciphertext) > 0
              AND NOT EXISTS (
                  SELECT 1 FROM vendor_discovery_receipts r WHERE r.vendor_id = v.id
              )
            ON CONFLICT (vendor_id) DO NOTHING
            "#,
        )
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(affected)
    }

    /// Atomically claim due or lease-expired discovery work for enabled saved vendor keys.
    pub async fn claim_due_vendor_discovery(
        &self,
        lease_owner: &str,
        lease_seconds: i64,
        limit: i64,
    ) -> Result<Vec<VendorDiscoveryClaim>, StoreError> {
        let rows = sqlx::query(
            r#"
            WITH candidates AS (
                SELECT r.vendor_id, own.provider_id AS current_provider_id
                FROM vendor_discovery_receipts r
                JOIN vendors v ON v.id = r.vendor_id
                JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
                JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
                WHERE v.enabled
                  AND octet_length(v.credential_ciphertext) > 0
                  AND (
                      (r.status <> 'running' AND r.next_check_at IS NOT NULL AND r.next_check_at <= statement_timestamp())
                      OR (r.status = 'running' AND r.lease_expires_at IS NOT NULL AND r.lease_expires_at <= statement_timestamp())
                  )
                ORDER BY COALESCE(r.next_check_at, r.lease_expires_at) ASC, r.vendor_id ASC
                LIMIT $3
                FOR UPDATE OF r SKIP LOCKED
            )
            UPDATE vendor_discovery_receipts r
            SET
                provider_id = c.current_provider_id,
                credential_version = v.credential_effective_revision,
                status = 'running',
                discovered_count = NULL,
                lease_owner = $1,
                lease_expires_at = statement_timestamp() + make_interval(secs => $2),
                generation = r.generation + 1,
                attempt_count = r.attempt_count + 1,
                last_attempt_at = statement_timestamp(),
                next_check_at = NULL,
                updated_at = statement_timestamp()
            FROM candidates c
            JOIN vendors v ON v.id = c.vendor_id
            WHERE r.vendor_id = c.vendor_id
              AND v.enabled
              AND octet_length(v.credential_ciphertext) > 0
            RETURNING r.vendor_id, r.provider_id, r.credential_version, r.generation, r.attempt_count
            "#,
        )
        .bind(lease_owner)
        .bind(lease_seconds as f64)
        .bind(limit.clamp(1, 50))
        .fetch_all(&self.pool)
        .await?;

        Ok(rows
            .into_iter()
            .map(|row| VendorDiscoveryClaim {
                vendor_id: row.get("vendor_id"),
                provider_id: row.get("provider_id"),
                credential_version: row.get("credential_version"),
                generation: row.get("generation"),
                attempt_count: row.get("attempt_count"),
            })
            .collect())
    }

    /// Record a complete, authenticated upstream catalog listing receipt and
    /// reconcile per-model readiness without overwriting valid existing supply.
    #[allow(clippy::too_many_arguments)]
    pub async fn record_vendor_discovery_success(
        &self,
        vendor_id: Uuid,
        generation: i64,
        credential_version: i64,
        inventory_scope: &str,
        models: &[DiscoveredCatalogModel],
        next_check_after_seconds: Option<i64>,
    ) -> Result<bool, StoreError> {
        let mut tx = self.pool.begin().await?;
        let status = if models.is_empty() {
            DiscoveryReceiptStatus::SucceededEmpty
        } else {
            DiscoveryReceiptStatus::SucceededNonempty
        };
        let count = i32::try_from(models.len()).unwrap_or(i32::MAX);
        let summary_models: Vec<Value> = models
            .iter()
            .map(|m| {
                json!({
                    "upstream_model": m.upstream_model,
                    "canonical_model_id": m.canonical_model_id,
                    "display_name": m.display_name,
                })
            })
            .collect();

        // Lock the vendor row for key share first so concurrent pause, key rotation,
        // retirement, or ownership rebind serializes cleanly against discovery completion.
        let vendor_row = sqlx::query(
            r#"
            SELECT
                v.enabled,
                v.api_base,
                v.credential_effective_revision,
                octet_length(v.credential_ciphertext) > 0 AS has_credential,
                own.provider_id,
                EXISTS(SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id) AS is_personal
            FROM vendors v
            JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
            JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
            WHERE v.id = $1
            FOR SHARE OF v
            "#,
        )
        .bind(vendor_id)
        .fetch_optional(&mut *tx)
        .await?;

        let Some(vendor_row) = vendor_row else {
            tx.rollback().await?;
            return Ok(false);
        };
        let vendor_enabled: bool = vendor_row.get("enabled");
        let has_credential: bool = vendor_row.get("has_credential");
        let current_effective_rev: i64 = vendor_row.get("credential_effective_revision");
        let current_provider_id: Uuid = vendor_row.get("provider_id");
        let is_personal: bool = vendor_row.get("is_personal");

        if !vendor_enabled || !has_credential || current_effective_rev != credential_version {
            tx.rollback().await?;
            return Ok(false);
        }

        let provider_id_opt: Option<Uuid> = sqlx::query_scalar(
            r#"
            UPDATE vendor_discovery_receipts r
            SET
                provider_id = $9,
                credential_version = $3,
                status = $4,
                discovered_count = $5,
                discovered_models = $6,
                inventory_scope = $7,
                error_code = NULL,
                http_status = NULL,
                attempt_count = 0,
                last_attempt_at = statement_timestamp(),
                last_completed_at = statement_timestamp(),
                next_check_at = CASE
                    WHEN $8::double precision IS NULL THEN NULL
                    ELSE statement_timestamp() + make_interval(secs => $8::double precision)
                END,
                lease_owner = NULL,
                lease_expires_at = NULL,
                updated_at = statement_timestamp()
            WHERE r.vendor_id = $1
              AND r.generation = $2
              AND r.status = 'running'
              AND r.lease_expires_at > statement_timestamp()
              AND r.credential_version = $3
              AND r.provider_id = $9
            RETURNING r.provider_id
            "#,
        )
        .bind(vendor_id)
        .bind(generation)
        .bind(credential_version)
        .bind(status.as_str())
        .bind(count)
        .bind(Value::Array(summary_models))
        .bind(inventory_scope)
        .bind(next_check_after_seconds.map(|s| s.max(1) as f64))
        .bind(current_provider_id)
        .fetch_optional(&mut *tx)
        .await?;

        let Some(provider_id) = provider_id_opt else {
            tx.rollback().await?;
            return Ok(false);
        };

        // Fetch existing routes + current-version execution evidence for this vendor.
        let existing_routes = sqlx::query(
            r#"
            SELECT
                vm.upstream_model,
                vm.alias,
                vm.enabled AS route_enabled,
                COALESCE(
                    CASE WHEN NOT $2 AND NOT (vm.capabilities ? 'video_schema')
                        THEN niu_public_model_id(v.api_base, vm.upstream_model)
                    END,
                    vm.alias
                ) AS canonical_id,
                EXISTS(
                    SELECT 1 FROM provider_offers f
                    WHERE f.vendor_id = vm.vendor_id
                      AND f.model_alias = vm.alias
                      AND f.active
                      AND niu_offer_qualification_current(f.provider_id, f.id, f.current_revision)
                ) AS offer_ready,
                EXISTS(
                    SELECT 1 FROM platform_retail_price_heads pr
                    WHERE pr.model_alias = COALESCE(niu_public_model_id(v.api_base, vm.upstream_model), vm.alias)
                       OR pr.model_alias = vm.alias
                ) AS has_retail_price,
                (
                    EXISTS(
                        SELECT 1 FROM vendor_model_readiness prev
                        WHERE prev.vendor_id = v.id
                          AND prev.provider_id = $3
                          AND prev.upstream_model = vm.upstream_model
                          AND prev.credential_version = v.credential_effective_revision
                          AND prev.last_verified_at IS NOT NULL
                    )
                    OR EXISTS(
                        SELECT 1 FROM provider_credential_job_probes p
                        WHERE p.vendor_id = v.id
                          AND p.model_alias = vm.alias
                          AND p.upstream_model = vm.upstream_model
                          AND p.execution_state = 'confirmed_verified'
                          AND p.probe_kind <> 'catalog_only'
                          AND (
                              (v.credential_fingerprint IS NOT NULL AND p.candidate_fingerprint = v.credential_fingerprint)
                              OR (p.candidate_fingerprint IS NULL AND p.completed_at >= COALESCE(v.credential_rotated_at, v.created_at))
                          )
                    )
                    OR EXISTS(
                        SELECT 1 FROM vendor_model_health mh
                        WHERE mh.vendor_id = v.id
                          AND mh.model_alias = vm.alias
                          AND mh.status = 'healthy'
                          AND mh.last_checked_at >= COALESCE(v.credential_rotated_at, v.created_at)
                    )
                    OR EXISTS(
                        SELECT 1 FROM provider_offers f
                        JOIN provider_offer_qualification_reviews q
                          ON q.provider_id = f.provider_id
                         AND q.offer_id = f.id
                         AND q.id = f.current_qualification_review
                        WHERE f.vendor_id = v.id
                          AND f.model_alias = vm.alias
                          AND f.active
                          AND q.rate_revision = f.current_revision
                          AND q.revoked_at IS NULL
                          AND q.valid_until > statement_timestamp()
                          AND q.reviewed_at >= COALESCE(v.credential_rotated_at, v.created_at)
                          AND NOT EXISTS (
                              SELECT 1 FROM provider_qualification_revocations rev
                              WHERE rev.offer_review_id = q.id
                          )
                    )
                ) AS has_execution_evidence,
                (
                    SELECT mh.status FROM vendor_model_health mh
                    WHERE mh.vendor_id = vm.vendor_id
                      AND mh.model_alias = vm.alias
                      AND mh.status <> 'healthy'
                      AND mh.unhealthy_until > statement_timestamp()
                    LIMIT 1
                ) AS unhealthy_status
            FROM vendor_models vm
            JOIN vendors v ON v.id = vm.vendor_id
            WHERE vm.vendor_id = $1
            "#,
        )
        .bind(vendor_id)
        .bind(is_personal)
        .bind(provider_id)
        .fetch_all(&mut *tx)
        .await?;

        #[derive(Clone)]
        struct ExistingRouteState {
            alias: String,
            route_enabled: bool,
            canonical_id: String,
            offer_ready: bool,
            has_retail_price: bool,
            has_execution_evidence: bool,
            unhealthy_status: Option<String>,
        }

        let mut route_by_upstream: BTreeMap<String, ExistingRouteState> = BTreeMap::new();
        for r in existing_routes {
            route_by_upstream.insert(
                r.get::<String, _>("upstream_model"),
                ExistingRouteState {
                    alias: r.get("alias"),
                    route_enabled: r.get("route_enabled"),
                    canonical_id: r.get("canonical_id"),
                    offer_ready: r.get("offer_ready"),
                    has_retail_price: r.get("has_retail_price"),
                    has_execution_evidence: r.get("has_execution_evidence"),
                    unhealthy_status: r.get("unhealthy_status"),
                },
            );
        }

        for model in models {
            let route = route_by_upstream.get(&model.upstream_model);
            let canonical_id = route
                .map(|r| r.canonical_id.clone())
                .unwrap_or_else(|| model.canonical_model_id.clone());
            let route_alias = route.map(|r| r.alias.as_str());

            let (stage, error_code) = if !vendor_enabled {
                (ModelReadinessStage::Paused, None)
            } else if let Some(r) = route {
                if let Some(ref bad) = r.unhealthy_status {
                    if bad == "region_unavailable" {
                        (
                            ModelReadinessStage::Restricted,
                            Some("region_restricted".to_owned()),
                        )
                    } else {
                        (
                            ModelReadinessStage::VerificationFailed,
                            Some(bad.clone()),
                        )
                    }
                } else if !r.route_enabled {
                    (ModelReadinessStage::Paused, None)
                } else if is_personal || (r.offer_ready && r.has_retail_price) {
                    if r.has_execution_evidence {
                        (ModelReadinessStage::Ready, None)
                    } else {
                        (
                            ModelReadinessStage::Verifying,
                            Some("awaiting_execution_verification".to_owned()),
                        )
                    }
                } else if !r.offer_ready {
                    (
                        model.initial_unpriced_stage,
                        model
                            .initial_unpriced_error_code
                            .clone()
                            .or_else(|| Some("missing_procurement_basis".to_owned())),
                    )
                } else {
                    (
                        ModelReadinessStage::PricingRequired,
                        Some("missing_retail_price".to_owned()),
                    )
                }
            } else if is_personal {
                (ModelReadinessStage::Discovered, None)
            } else {
                (
                    model.initial_unpriced_stage,
                    model.initial_unpriced_error_code.clone(),
                )
            };

            let metadata_obj = if model.catalog_metadata.is_object() {
                model.catalog_metadata.clone()
            } else {
                json!({})
            };

            sqlx::query(
                r#"
                INSERT INTO vendor_model_readiness (
                    vendor_id,
                    provider_id,
                    upstream_model,
                    canonical_model_id,
                    route_alias,
                    display_name,
                    stage,
                    credential_version,
                    error_code,
                    last_checked_at,
                    last_verified_at,
                    next_check_at,
                    catalog_metadata
                )
                VALUES (
                    $1, $2, $3, $4, $5, $6, $7, $8, $9,
                    statement_timestamp(),
                    CASE WHEN $7 = 'ready' THEN statement_timestamp() ELSE NULL END,
                    CASE
                        WHEN $10::double precision IS NULL THEN NULL
                        ELSE statement_timestamp() + make_interval(secs => $10::double precision)
                    END,
                    $11
                )
                ON CONFLICT (vendor_id, upstream_model) DO UPDATE SET
                    provider_id = EXCLUDED.provider_id,
                    canonical_model_id = EXCLUDED.canonical_model_id,
                    route_alias = COALESCE(EXCLUDED.route_alias, vendor_model_readiness.route_alias),
                    display_name = COALESCE(EXCLUDED.display_name, vendor_model_readiness.display_name),
                    stage = CASE
                        WHEN vendor_model_readiness.stage = 'mismatch_suspended'
                             AND vendor_model_readiness.credential_version = EXCLUDED.credential_version
                        THEN vendor_model_readiness.stage
                        ELSE EXCLUDED.stage
                    END,
                    credential_version = EXCLUDED.credential_version,
                    error_code = CASE
                        WHEN vendor_model_readiness.stage = 'mismatch_suspended'
                             AND vendor_model_readiness.credential_version = EXCLUDED.credential_version
                        THEN vendor_model_readiness.error_code
                        ELSE EXCLUDED.error_code
                    END,
                    last_checked_at = statement_timestamp(),
                    last_verified_at = CASE
                        WHEN vendor_model_readiness.credential_version = EXCLUDED.credential_version
                         AND vendor_model_readiness.provider_id = EXCLUDED.provider_id
                        THEN COALESCE(
                            CASE WHEN EXCLUDED.stage = 'ready' THEN statement_timestamp() ELSE NULL END,
                            vendor_model_readiness.last_verified_at
                        )
                        ELSE CASE WHEN EXCLUDED.stage = 'ready' THEN statement_timestamp() ELSE NULL END
                    END,
                    observed_model_version = CASE
                        WHEN vendor_model_readiness.credential_version = EXCLUDED.credential_version
                         AND vendor_model_readiness.provider_id = EXCLUDED.provider_id
                        THEN vendor_model_readiness.observed_model_version
                        ELSE NULL
                    END,
                    previous_attempts = CASE
                        WHEN vendor_model_readiness.credential_version = EXCLUDED.credential_version
                         AND vendor_model_readiness.provider_id = EXCLUDED.provider_id
                        THEN vendor_model_readiness.previous_attempts
                        ELSE '[]'::jsonb
                    END,
                    next_check_at = EXCLUDED.next_check_at,
                    catalog_metadata = EXCLUDED.catalog_metadata,
                    updated_at = statement_timestamp()
                WHERE vendor_model_readiness.credential_version <= EXCLUDED.credential_version
                "#,
            )
            .bind(vendor_id)
            .bind(provider_id)
            .bind(&model.upstream_model)
            .bind(&canonical_id)
            .bind(route_alias)
            .bind(model.display_name.as_deref())
            .bind(stage.as_str())
            .bind(credential_version)
            .bind(error_code.as_deref())
            .bind(if stage.is_preparing() {
                next_check_after_seconds.map(|s| s.max(1) as f64)
            } else {
                None
            })
            .bind(&metadata_obj)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(true)
    }

    /// Record a non-complete discovery attempt (timeout, 429, 451, incomplete, unsupported,
    /// transient error, or listing rejection).
    ///
    /// Strictly enforces:
    /// - `discovered_count = NULL` (never conflated with `0`)
    /// - Preserves `last_completed_at`, `discovered_models`, and previously verified readiness
    /// - Never invalidates `vendors.verification_status` on a listing error
    #[allow(clippy::too_many_arguments)]
    pub async fn record_vendor_discovery_failure(
        &self,
        vendor_id: Uuid,
        generation: i64,
        credential_version: i64,
        status: DiscoveryReceiptStatus,
        error_code: &str,
        http_status: Option<i16>,
        next_check_after_seconds: Option<i64>,
    ) -> Result<bool, StoreError> {
        debug_assert!(!matches!(
            status,
            DiscoveryReceiptStatus::SucceededEmpty
                | DiscoveryReceiptStatus::SucceededNonempty
                | DiscoveryReceiptStatus::Running
        ));
        let affected = sqlx::query(
            r#"
            UPDATE vendor_discovery_receipts r
            SET
                credential_version = $3,
                status = $4,
                discovered_count = NULL,
                error_code = $5,
                http_status = $6,
                last_attempt_at = statement_timestamp(),
                next_check_at = CASE
                    WHEN $7::double precision IS NULL THEN NULL
                    ELSE statement_timestamp() + make_interval(secs => $7::double precision)
                END,
                lease_owner = NULL,
                lease_expires_at = NULL,
                updated_at = statement_timestamp()
            FROM vendors v
            JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
            JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
            WHERE r.vendor_id = $1
              AND v.id = r.vendor_id
              AND r.generation = $2
              AND r.status = 'running'
              AND r.lease_expires_at > statement_timestamp()
              AND r.credential_version = $3
              AND r.provider_id = own.provider_id
              AND v.enabled
              AND octet_length(v.credential_ciphertext) > 0
              AND v.credential_effective_revision = $3
            "#,
        )
        .bind(vendor_id)
        .bind(generation)
        .bind(credential_version)
        .bind(status.as_str())
        .bind(error_code)
        .bind(http_status)
        .bind(next_check_after_seconds.map(|s| s.max(1) as f64))
        .execute(&self.pool)
        .await?
        .rows_affected();
        Ok(affected > 0)
    }

    /// Directly upsert a per-model readiness state (used by live execution verification,
    /// version-mismatch suspension, and automatic offer/price activation).
    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_vendor_model_readiness_stage(
        &self,
        vendor_id: Uuid,
        provider_id: Uuid,
        upstream_model: &str,
        canonical_model_id: &str,
        route_alias: Option<&str>,
        display_name: Option<&str>,
        stage: ModelReadinessStage,
        credential_version: i64,
        observed_model_version: Option<&str>,
        error_code: Option<&str>,
        next_check_after_seconds: Option<i64>,
        attempt_entry: Option<Value>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            r#"
            INSERT INTO vendor_model_readiness (
                vendor_id,
                provider_id,
                upstream_model,
                canonical_model_id,
                route_alias,
                display_name,
                stage,
                credential_version,
                observed_model_version,
                error_code,
                last_checked_at,
                last_verified_at,
                next_check_at,
                attempt_count,
                previous_attempts
            )
            SELECT
                v.id,
                own.provider_id,
                $3, $4, $5, $6, $7, $8, $9, $10,
                statement_timestamp(),
                CASE WHEN $7 = 'ready' THEN statement_timestamp() ELSE NULL END,
                CASE
                    WHEN $11::double precision IS NULL THEN NULL
                    ELSE statement_timestamp() + make_interval(secs => $11::double precision)
                END,
                CASE WHEN $12::jsonb IS NOT NULL THEN 1 ELSE 0 END,
                CASE WHEN $12::jsonb IS NOT NULL THEN jsonb_build_array($12::jsonb) ELSE '[]'::jsonb END
            FROM vendors v
            JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
            JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
            WHERE v.id = $1
              AND own.provider_id = $2
              AND v.enabled
              AND octet_length(v.credential_ciphertext) > 0
              AND v.credential_effective_revision = $8
            ON CONFLICT (vendor_id, upstream_model) DO UPDATE SET
                provider_id = EXCLUDED.provider_id,
                canonical_model_id = EXCLUDED.canonical_model_id,
                route_alias = COALESCE(EXCLUDED.route_alias, vendor_model_readiness.route_alias),
                display_name = COALESCE(EXCLUDED.display_name, vendor_model_readiness.display_name),
                stage = EXCLUDED.stage,
                credential_version = EXCLUDED.credential_version,
                observed_model_version = CASE
                    WHEN vendor_model_readiness.credential_version = EXCLUDED.credential_version
                     AND vendor_model_readiness.provider_id = EXCLUDED.provider_id
                    THEN COALESCE(EXCLUDED.observed_model_version, vendor_model_readiness.observed_model_version)
                    ELSE EXCLUDED.observed_model_version
                END,
                error_code = EXCLUDED.error_code,
                last_checked_at = statement_timestamp(),
                last_verified_at = CASE
                    WHEN EXCLUDED.stage = 'ready' THEN statement_timestamp()
                    WHEN vendor_model_readiness.credential_version = EXCLUDED.credential_version
                     AND vendor_model_readiness.provider_id = EXCLUDED.provider_id
                    THEN vendor_model_readiness.last_verified_at
                    ELSE NULL
                END,
                next_check_at = EXCLUDED.next_check_at,
                attempt_count = CASE
                    WHEN vendor_model_readiness.credential_version = EXCLUDED.credential_version
                     AND vendor_model_readiness.provider_id = EXCLUDED.provider_id
                    THEN vendor_model_readiness.attempt_count + CASE WHEN $12::jsonb IS NOT NULL THEN 1 ELSE 0 END
                    ELSE CASE WHEN $12::jsonb IS NOT NULL THEN 1 ELSE 0 END
                END,
                previous_attempts = CASE
                    WHEN $12::jsonb IS NOT NULL THEN (
                        SELECT COALESCE(jsonb_agg(item), '[]'::jsonb)
                        FROM (
                            SELECT item
                            FROM jsonb_array_elements(
                                jsonb_build_array($12::jsonb) || CASE
                                    WHEN vendor_model_readiness.credential_version = EXCLUDED.credential_version
                                     AND vendor_model_readiness.provider_id = EXCLUDED.provider_id
                                    THEN vendor_model_readiness.previous_attempts
                                    ELSE '[]'::jsonb
                                END
                            ) WITH ORDINALITY AS t(item, ord)
                            WHERE ord <= 5
                            ORDER BY ord ASC
                        ) s
                    )
                    WHEN vendor_model_readiness.credential_version = EXCLUDED.credential_version
                     AND vendor_model_readiness.provider_id = EXCLUDED.provider_id
                    THEN vendor_model_readiness.previous_attempts
                    ELSE '[]'::jsonb
                END,
                updated_at = statement_timestamp()
            WHERE vendor_model_readiness.credential_version <= EXCLUDED.credential_version
            "#,
        )
        .bind(vendor_id)
        .bind(provider_id)
        .bind(upstream_model)
        .bind(canonical_model_id)
        .bind(route_alias)
        .bind(display_name)
        .bind(stage.as_str())
        .bind(credential_version)
        .bind(observed_model_version)
        .bind(error_code)
        .bind(next_check_after_seconds.map(|s| s.max(1) as f64))
        .bind(attempt_entry)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Pure read-only discovery summary map keyed by `provider_id`, merged into
    /// `GET /api/v1/admin/providers` so list and detail views act on truthful receipts.
    pub async fn provider_discovery_summaries(&self) -> Result<BTreeMap<Uuid, Value>, StoreError> {
        let vendor_rows = sqlx::query(
            r#"
            SELECT
                own.provider_id,
                v.id AS vendor_id,
                v.key_ordinal,
                v.credential_hint,
                v.enabled,
                v.verification_status,
                v.credential_effective_revision AS current_credential_version,
                to_char(v.last_verified_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS key_last_verified_at,
                r.status AS receipt_status,
                r.discovered_count,
                r.error_code,
                r.http_status,
                to_char(r.last_attempt_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_attempt_at,
                to_char(r.last_completed_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_completed_at,
                to_char(r.next_check_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS next_check_at
            FROM vendor_supplier_ownership own
            JOIN vendors v ON v.id = own.vendor_id
            JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
            LEFT JOIN vendor_discovery_receipts r
                ON r.vendor_id = v.id
               AND r.provider_id = own.provider_id
               AND r.credential_version = v.credential_effective_revision
            WHERE octet_length(v.credential_ciphertext) > 0
            ORDER BY own.provider_id, v.key_ordinal NULLS LAST, v.created_at ASC, v.id ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;

        // Per-provider canonical model readiness buckets, merging live vendor_models truth
        // with discovered vendor_model_readiness records.
        let model_rows = self.load_admin_model_source_rows().await?;
        let mut by_provider_canonical: BTreeMap<Uuid, BTreeMap<String, ModelReadinessStage>> =
            BTreeMap::new();
        let mut ready_by_vendor: BTreeMap<Uuid, BTreeSet<String>> = BTreeMap::new();
        for src in &model_rows {
            let entry = by_provider_canonical
                .entry(src.provider_id)
                .or_default()
                .entry(src.canonical_model_id.clone())
                .or_insert(src.effective_stage);
            *entry = stronger_stage(*entry, src.effective_stage);
            if src.effective_stage == ModelReadinessStage::Ready {
                ready_by_vendor
                    .entry(src.vendor_id)
                    .or_default()
                    .insert(src.canonical_model_id.clone());
            }
        }

        struct VendorReceiptRow {
            vendor_id: Uuid,
            key_ordinal: Option<i32>,
            credential_hint: Option<String>,
            credential_version: i64,
            enabled: bool,
            verification_status: String,
            key_last_verified_at: Option<String>,
            receipt_status: DiscoveryReceiptStatus,
            discovered_count: Option<i32>,
            error_code: Option<String>,
            http_status: Option<i16>,
            last_attempt_at: Option<String>,
            last_completed_at: Option<String>,
            next_check_at: Option<String>,
        }

        let mut grouped: BTreeMap<Uuid, Vec<VendorReceiptRow>> = BTreeMap::new();
        for row in vendor_rows {
            let provider_id: Uuid = row.get("provider_id");
            let status_raw: Option<String> = row.get("receipt_status");
            grouped.entry(provider_id).or_default().push(VendorReceiptRow {
                vendor_id: row.get("vendor_id"),
                key_ordinal: row.get("key_ordinal"),
                credential_hint: row.get("credential_hint"),
                credential_version: row.get("current_credential_version"),
                enabled: row.get("enabled"),
                verification_status: row.get("verification_status"),
                key_last_verified_at: row.get("key_last_verified_at"),
                receipt_status: status_raw
                    .as_deref()
                    .map(DiscoveryReceiptStatus::from_db)
                    .unwrap_or(DiscoveryReceiptStatus::Unknown),
                discovered_count: row.get("discovered_count"),
                error_code: row.get("error_code"),
                http_status: row.get("http_status"),
                last_attempt_at: row.get("last_attempt_at"),
                last_completed_at: row.get("last_completed_at"),
                next_check_at: row.get("next_check_at"),
            });
        }

        let mut summaries = BTreeMap::new();
        for (provider_id, keys) in grouped {
            let canonical_stages = by_provider_canonical.get(&provider_id);
            let mut ready_models = 0usize;
            let mut checking_pricing_models = 0usize;
            let mut verifying_models = 0usize;
            let mut discovered_pending_models = 0usize;
            let mut unavailable_models = 0usize;

            if let Some(stages) = canonical_stages {
                for stage in stages.values() {
                    match stage {
                        ModelReadinessStage::Ready => ready_models += 1,
                        ModelReadinessStage::CheckingPricing => checking_pricing_models += 1,
                        ModelReadinessStage::Verifying => verifying_models += 1,
                        ModelReadinessStage::Discovered => discovered_pending_models += 1,
                        ModelReadinessStage::PricingRequired
                        | ModelReadinessStage::Restricted
                        | ModelReadinessStage::MismatchSuspended
                        | ModelReadinessStage::VerificationFailed
                        | ModelReadinessStage::Paused => unavailable_models += 1,
                    }
                }
            }
            let preparing_models =
                checking_pricing_models + verifying_models + discovered_pending_models;

            // Paused keys remain recognizable in `receipts[]` with their historical lookup,
            // but NEVER contribute to current active/failure counts or scheduled checks (.57 / M1 140–141).
            let enabled_keys: Vec<&VendorReceiptRow> = keys.iter().filter(|k| k.enabled).collect();
            let all_paused = !keys.is_empty() && enabled_keys.is_empty();

            let rejected_keys = enabled_keys
                .iter()
                .filter(|k| k.receipt_status == DiscoveryReceiptStatus::CredentialRejected)
                .count();
            let timeout_keys = enabled_keys
                .iter()
                .filter(|k| k.receipt_status == DiscoveryReceiptStatus::Timeout)
                .count();
            let rate_limited_keys = enabled_keys
                .iter()
                .filter(|k| k.receipt_status == DiscoveryReceiptStatus::RateLimited)
                .count();
            let region_restricted_keys = enabled_keys
                .iter()
                .filter(|k| k.receipt_status == DiscoveryReceiptStatus::RegionRestricted)
                .count();
            let empty_keys = enabled_keys
                .iter()
                .filter(|k| k.receipt_status == DiscoveryReceiptStatus::SucceededEmpty)
                .count();
            let confirmed_keys = enabled_keys
                .iter()
                .filter(|k| {
                    matches!(
                        k.receipt_status,
                        DiscoveryReceiptStatus::SucceededEmpty
                            | DiscoveryReceiptStatus::SucceededNonempty
                    )
                })
                .count();
            let affected_keys = enabled_keys
                .iter()
                .filter(|k| {
                    matches!(
                        k.receipt_status,
                        DiscoveryReceiptStatus::Timeout
                            | DiscoveryReceiptStatus::RateLimited
                            | DiscoveryReceiptStatus::RegionRestricted
                            | DiscoveryReceiptStatus::CredentialRejected
                            | DiscoveryReceiptStatus::Unsupported
                            | DiscoveryReceiptStatus::Incomplete
                            | DiscoveryReceiptStatus::TransientError
                    )
                })
                .count();

            // Never label the provider as "verified" when every active key failed auth
            // during its latest lookup (L1 136–137). Preserve historical verification per key.
            let credential_status = if keys.is_empty() {
                "none"
            } else if all_paused {
                "paused"
            } else if rejected_keys == enabled_keys.len() {
                "lookup_auth_failed"
            } else if rejected_keys > 0 {
                "mixed"
            } else if enabled_keys
                .iter()
                .all(|k| k.verification_status == "failed")
            {
                "invalid"
            } else if enabled_keys
                .iter()
                .all(|k| k.verification_status == "verified")
            {
                "verified"
            } else {
                "saved"
            };

            // Only report `0` discovered models (`empty`) when EVERY enabled key on this
            // provider holds a confirmed complete authenticated empty receipt. If any
            // enabled key is unknown, running, timed out, rate-limited, restricted,
            // incomplete, or unsupported, never collapse the provider to 0.
            let all_enabled_confirmed_empty = !enabled_keys.is_empty()
                && enabled_keys
                    .iter()
                    .all(|k| k.receipt_status == DiscoveryReceiptStatus::SucceededEmpty);
            let all_enabled_confirmed = !enabled_keys.is_empty()
                && enabled_keys.iter().all(|k| {
                    matches!(
                        k.receipt_status,
                        DiscoveryReceiptStatus::SucceededEmpty
                            | DiscoveryReceiptStatus::SucceededNonempty
                    )
                });
            let canonical_total = canonical_stages.map_or(0usize, BTreeMap::len);
            let discovered_models: Option<i64> = if all_paused {
                None
            } else if all_enabled_confirmed_empty && canonical_total == 0 {
                Some(0)
            } else if all_enabled_confirmed {
                if canonical_total > 0 {
                    Some(canonical_total as i64)
                } else {
                    Some(0)
                }
            } else {
                // Coverage is incomplete across enabled keys -> total discovered count remains unknown.
                None
            };
            let has_confirmed_receipt = all_enabled_confirmed;

            // L1/M1 invariant: NEVER splice one key's timestamp with another key's error or
            // retry schedule, and NEVER surface a paused key's old retry time.
            let single_key = if enabled_keys.len() == 1 {
                Some(enabled_keys[0])
            } else {
                None
            };
            let last_attempt_at = single_key.and_then(|k| k.last_attempt_at.clone());
            let last_completed_at = single_key.and_then(|k| k.last_completed_at.clone());
            let next_check_at = single_key.and_then(|k| k.next_check_at.clone());
            let next_upcoming_check_at = enabled_keys
                .iter()
                .filter_map(|k| k.next_check_at.as_deref())
                .min()
                .map(str::to_owned);
            let top_error_code = single_key.and_then(|k| k.error_code.clone());
            let top_http_status = single_key.and_then(|k| k.http_status);

            let latest_issue = enabled_keys
                .iter()
                .filter(|k| {
                    matches!(
                        k.receipt_status,
                        DiscoveryReceiptStatus::Timeout
                            | DiscoveryReceiptStatus::RateLimited
                            | DiscoveryReceiptStatus::RegionRestricted
                            | DiscoveryReceiptStatus::CredentialRejected
                            | DiscoveryReceiptStatus::Unsupported
                            | DiscoveryReceiptStatus::Incomplete
                            | DiscoveryReceiptStatus::TransientError
                    )
                })
                .max_by_key(|k| k.last_attempt_at.as_deref());

            let status = if ready_models > 0 {
                if preparing_models > 0 || unavailable_models > 0 || affected_keys > 0 {
                    "partial"
                } else {
                    "ready"
                }
            } else if all_paused {
                "paused"
            } else if preparing_models > 0 {
                "preparing"
            } else if unavailable_models > 0 {
                "partial"
            } else if let Some(issue) = latest_issue {
                match issue.receipt_status {
                    DiscoveryReceiptStatus::Timeout => "timeout",
                    DiscoveryReceiptStatus::RateLimited => "rate_limited",
                    DiscoveryReceiptStatus::RegionRestricted => "region_restricted",
                    DiscoveryReceiptStatus::Unsupported => "unsupported",
                    DiscoveryReceiptStatus::Incomplete => "incomplete",
                    DiscoveryReceiptStatus::CredentialRejected => "auth_failed",
                    DiscoveryReceiptStatus::TransientError => "error",
                    _ => "unknown",
                }
            } else if enabled_keys
                .iter()
                .any(|k| k.receipt_status == DiscoveryReceiptStatus::Running)
            {
                "preparing"
            } else if all_enabled_confirmed_empty {
                "empty"
            } else {
                "unknown"
            };

            let receipts_json: Vec<Value> = keys
                .iter()
                .map(|k| {
                    let key_ready_models = ready_by_vendor
                        .get(&k.vendor_id)
                        .map_or(0usize, BTreeSet::len);
                    json!({
                        "vendor_id": k.vendor_id,
                        "key_ordinal": k.key_ordinal,
                        "credential_hint": k.credential_hint,
                        "credential_version": k.credential_version,
                        "enabled": k.enabled,
                        "verification_status": k.verification_status,
                        "last_verified_at": k.key_last_verified_at,
                        "ready_models": key_ready_models,
                        "status": k.receipt_status.as_str(),
                        "discovered_count": k.discovered_count,
                        "error_code": k.error_code,
                        "http_status": k.http_status,
                        "last_attempt_at": k.last_attempt_at,
                        "last_completed_at": k.last_completed_at,
                        "next_check_at": if k.enabled { k.next_check_at.clone() } else { None },
                    })
                })
                .collect();

            summaries.insert(
                provider_id,
                json!({
                    "status": status,
                    "ready_models": ready_models,
                    "preparing_models": preparing_models,
                    "checking_pricing_models": checking_pricing_models,
                    "verifying_models": verifying_models,
                    "unavailable_models": unavailable_models,
                    "discovered_models": discovered_models,
                    "has_confirmed_receipt": has_confirmed_receipt,
                    "credential_status": credential_status,
                    "active_keys": enabled_keys.len(),
                    "affected_keys": affected_keys,
                    "rejected_keys": rejected_keys,
                    "timeout_keys": timeout_keys,
                    "rate_limited_keys": rate_limited_keys,
                    "region_restricted_keys": region_restricted_keys,
                    "empty_keys": empty_keys,
                    "confirmed_keys": confirmed_keys,
                    "last_attempt_at": last_attempt_at,
                    "last_completed_at": last_completed_at,
                    "next_check_at": next_check_at,
                    "next_upcoming_check_at": next_upcoming_check_at,
                    "error_code": top_error_code,
                    "http_status": top_http_status,
                    "receipts": receipts_json,
                }),
            );
        }

        Ok(summaries)
    }

    /// Pure read-only canonical admin models index (`GET /api/v1/admin/models`).
    /// Deduplicates by `canonical_model_id`, supports durable `?provider=<slug|uuid>`
    /// filtering, counts verified ready supply strictly within the requested scope,
    /// and distinguishes global availability (`served_elsewhere`).
    pub async fn list_admin_models(
        &self,
        provider_filter: Option<&str>,
        search_query: Option<&str>,
    ) -> Result<Option<AdminModelsResponse>, StoreError> {
        let mut scoped_provider: Option<(Uuid, String, String)> = None;
        if let Some(raw) = provider_filter.map(str::trim).filter(|s| !s.is_empty()) {
            let parsed_uuid = Uuid::parse_str(raw).ok();
            let row = sqlx::query(
                r#"
                SELECT id, slug, name
                FROM provider_businesses
                WHERE deleted_at IS NULL
                  AND (
                      ($1::uuid IS NOT NULL AND id = $1::uuid)
                      OR lower(slug) = lower($2)
                  )
                LIMIT 1
                "#,
            )
            .bind(parsed_uuid)
            .bind(raw)
            .fetch_optional(&self.pool)
            .await?;

            let Some(row) = row else {
                return Ok(None);
            };
            scoped_provider = Some((row.get("id"), row.get("slug"), row.get("name")));
        }

        let all_sources = self.load_admin_model_source_rows().await?;
        let discovery_map = self.provider_discovery_summaries().await?;

        // Track which providers serve each canonical model as verified ready globally.
        let mut global_ready_providers: BTreeMap<String, BTreeSet<Uuid>> = BTreeMap::new();
        for src in &all_sources {
            if src.effective_stage == ModelReadinessStage::Ready {
                global_ready_providers
                    .entry(src.canonical_model_id.clone())
                    .or_default()
                    .insert(src.provider_id);
            }
        }

        let scope_provider_id = scoped_provider.as_ref().map(|(id, _, _)| *id);

        // Group sources by canonical_model_id within the requested scope.
        let mut grouped: BTreeMap<String, Vec<AdminModelSourceRow>> = BTreeMap::new();
        for src in all_sources {
            if let Some(pid) = scope_provider_id
                && src.provider_id != pid
            {
                continue;
            }
            grouped
                .entry(src.canonical_model_id.clone())
                .or_default()
                .push(src);
        }

        let needle = search_query
            .map(|q| q.trim().to_lowercase())
            .filter(|q| !q.is_empty());

        let mut total_ready = 0usize;
        let mut total_preparing = 0usize;
        let mut total_checking_pricing = 0usize;
        let mut total_verifying = 0usize;
        let mut total_unavailable = 0usize;

        let mut items: Vec<(u8, String, Value)> = Vec::new();
        for (canonical_id, sources) in grouped {
            let display_name = sources
                .iter()
                .filter_map(|s| s.display_name.clone())
                .find(|s| !s.trim().is_empty())
                .unwrap_or_else(|| canonical_id.clone());

            if let Some(ref q) = needle {
                let matches = canonical_id.to_lowercase().contains(q)
                    || display_name.to_lowercase().contains(q)
                    || sources.iter().any(|s| {
                        s.upstream_model.to_lowercase().contains(q)
                            || s.provider_name.to_lowercase().contains(q)
                            || s.provider_slug.to_lowercase().contains(q)
                    });
                if !matches {
                    continue;
                }
            }

            let mut best_stage = sources[0].effective_stage;
            for src in &sources[1..] {
                best_stage = stronger_stage(best_stage, src.effective_stage);
            }

            let ready_on_scope = best_stage == ModelReadinessStage::Ready;
            let ready_providers_globally = global_ready_providers
                .get(&canonical_id)
                .map_or(0usize, BTreeSet::len);
            let served_elsewhere = match scope_provider_id {
                Some(pid) => global_ready_providers
                    .get(&canonical_id)
                    .is_some_and(|set| set.iter().any(|other| *other != pid)),
                None => false,
            };

            match best_stage {
                ModelReadinessStage::Ready => total_ready += 1,
                ModelReadinessStage::CheckingPricing => {
                    total_preparing += 1;
                    total_checking_pricing += 1;
                }
                ModelReadinessStage::Verifying => {
                    total_preparing += 1;
                    total_verifying += 1;
                }
                ModelReadinessStage::Discovered => total_preparing += 1,
                ModelReadinessStage::PricingRequired
                | ModelReadinessStage::Restricted
                | ModelReadinessStage::MismatchSuspended
                | ModelReadinessStage::VerificationFailed
                | ModelReadinessStage::Paused => total_unavailable += 1,
            }

            let distinct_providers: BTreeSet<Uuid> = sources.iter().map(|s| s.provider_id).collect();
            let ready_providers_in_scope: BTreeSet<Uuid> = sources
                .iter()
                .filter(|s| s.effective_stage == ModelReadinessStage::Ready)
                .map(|s| s.provider_id)
                .collect();

            let billing_summary = sources
                .iter()
                .find_map(|s| s.billing_summary.clone())
                .unwrap_or_else(|| {
                    if ready_on_scope {
                        "pay_as_you_go".to_owned()
                    } else {
                        "pricing_pending".to_owned()
                    }
                });
            let retail_currency = sources.iter().find_map(|s| s.retail_currency.clone());
            let capabilities = sources
                .iter()
                .find(|s| s.catalog_metadata.is_object() && !s.catalog_metadata.as_object().is_some_and(|m| m.is_empty()))
                .map(|s| s.catalog_metadata.clone())
                .unwrap_or_else(|| json!({}));

            let sources_json: Vec<Value> = sources
                .iter()
                .map(|s| {
                    json!({
                        "provider_id": s.provider_id,
                        "provider_slug": s.provider_slug,
                        "provider_name": s.provider_name,
                        "vendor_id": s.vendor_id,
                        "key_ordinal": s.key_ordinal,
                        "credential_hint": s.credential_hint,
                        "upstream_model": s.upstream_model,
                        "route_alias": s.route_alias,
                        "observed_model_version": s.observed_model_version,
                        "stage": s.effective_stage.as_str(),
                        "error_code": s.error_code,
                        "last_checked_at": s.last_checked_at,
                        "last_verified_at": s.last_verified_at,
                        "next_check_at": s.next_check_at,
                        "selection_reason": s.selection_reason,
                        "previous_attempts": s.previous_attempts,
                    })
                })
                .collect();

            let sort_rank = match best_stage {
                ModelReadinessStage::Ready => 0,
                ModelReadinessStage::Verifying
                | ModelReadinessStage::CheckingPricing
                | ModelReadinessStage::Discovered => 1,
                ModelReadinessStage::PricingRequired => 2,
                ModelReadinessStage::Restricted | ModelReadinessStage::MismatchSuspended => 3,
                ModelReadinessStage::VerificationFailed => 4,
                ModelReadinessStage::Paused => 5,
            };

            items.push((
                sort_rank,
                display_name.to_lowercase(),
                json!({
                    "canonical_model_id": canonical_id,
                    "display_name": display_name,
                    "stage": best_stage.as_str(),
                    "ready_on_scope": ready_on_scope,
                    "served_elsewhere": served_elsewhere,
                    "ready_providers_globally": ready_providers_globally,
                    "provider_count": distinct_providers.len(),
                    "ready_provider_count": ready_providers_in_scope.len(),
                    "billing_summary": billing_summary,
                    "currency": retail_currency,
                    "capabilities": capabilities,
                    "sources": sources_json,
                }),
            ));
        }

        items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        let data: Vec<Value> = items.into_iter().map(|(_, _, v)| v).collect();

        let provider_json = scoped_provider.map(|(id, slug, name)| {
            let discovery = discovery_map.get(&id).cloned().unwrap_or_else(|| {
                json!({
                    "status": "unknown",
                    "ready_models": 0,
                    "preparing_models": 0,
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
                })
            });
            json!({
                "id": id,
                "slug": slug,
                "name": name,
                "discovery": discovery,
            })
        });

        let configured_provider_rows = sqlx::query(
            r#"
            SELECT p.id, p.slug, p.name
            FROM provider_businesses p
            WHERE p.deleted_at IS NULL
              AND EXISTS (
                  SELECT 1
                  FROM vendor_supplier_ownership own
                  JOIN vendors v ON v.id = own.vendor_id
                  WHERE own.provider_id = p.id
                    AND octet_length(v.credential_ciphertext) > 0
              )
            ORDER BY p.name ASC, p.id ASC
            "#,
        )
        .fetch_all(&self.pool)
        .await?;

        let mut total_configured_keys = 0u64;
        let mut total_active_keys = 0u64;
        let mut total_affected_keys = 0u64;
        let mut total_preparing_keys = 0u64;
        let mut total_empty_keys = 0u64;
        let mut providers_list = Vec::with_capacity(configured_provider_rows.len());
        for prow in configured_provider_rows {
            let pid: Uuid = prow.get("id");
            let slug: String = prow.get("slug");
            let name: String = prow.get("name");
            let discovery = discovery_map.get(&pid).cloned().unwrap_or_else(|| {
                json!({
                    "status": "unknown",
                    "ready_models": 0,
                    "preparing_models": 0,
                    "checking_pricing_models": 0,
                    "verifying_models": 0,
                    "unavailable_models": 0,
                    "discovered_models": null,
                    "has_confirmed_receipt": false,
                    "credential_status": "none",
                    "active_keys": 0,
                    "affected_keys": 0,
                    "rejected_keys": 0,
                    "timeout_keys": 0,
                    "rate_limited_keys": 0,
                    "region_restricted_keys": 0,
                    "empty_keys": 0,
                    "confirmed_keys": 0,
                    "last_attempt_at": null,
                    "last_completed_at": null,
                    "next_check_at": null,
                    "error_code": null,
                    "http_status": null,
                    "receipts": [],
                })
            });
            let receipts_len = discovery
                .get("receipts")
                .and_then(Value::as_array)
                .map_or(0u64, |a| a.len() as u64);
            let active_keys = discovery
                .get("active_keys")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let affected_keys = discovery
                .get("affected_keys")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let empty_keys = discovery
                .get("empty_keys")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let preparing_keys = discovery
                .get("receipts")
                .and_then(Value::as_array)
                .map_or(0u64, |arr| {
                    arr.iter()
                        .filter(|r| {
                            r.get("enabled").and_then(Value::as_bool) == Some(true)
                                && matches!(
                                    r.get("status").and_then(Value::as_str),
                                    Some("unknown" | "running")
                                )
                        })
                        .count() as u64
                });
            total_configured_keys += receipts_len;
            total_active_keys += active_keys;
            total_affected_keys += affected_keys;
            total_preparing_keys += preparing_keys;
            total_empty_keys += empty_keys;

            providers_list.push(json!({
                "id": pid,
                "slug": slug,
                "name": name,
                "discovery": discovery,
            }));
        }

        let configured_sources = json!({
            "configured_providers": providers_list.len(),
            "configured_keys": total_configured_keys,
            "active_keys": total_active_keys,
            "affected_keys": total_affected_keys,
            "preparing_keys": total_preparing_keys,
            "empty_keys": total_empty_keys,
        });

        Ok(Some(AdminModelsResponse {
            provider: provider_json,
            configured_sources,
            providers: providers_list,
            summary: json!({
                "total": data.len(),
                "ready": total_ready,
                "preparing": total_preparing,
                "checking_pricing": total_checking_pricing,
                "verifying": total_verifying,
                "unavailable": total_unavailable,
            }),
            data,
        }))
    }

    /// Classify an empty workspace/catalog response cleanly without exposing provider
    /// economics, names, or secrets to customers.
    pub async fn workspace_catalog_empty_state(
        &self,
        has_project_scope: bool,
        is_platform_admin: bool,
    ) -> Result<WorkspaceCatalogState, StoreError> {
        let row = sqlx::query(
            r#"
            SELECT
                EXISTS(
                    SELECT 1
                    FROM vendors v
                    JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
                    JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
                    WHERE v.enabled
                      AND octet_length(v.credential_ciphertext) > 0
                ) AS has_configured_sources,
                (
                    EXISTS(
                        SELECT 1
                        FROM vendor_discovery_receipts r
                        JOIN vendors v ON v.id = r.vendor_id
                        JOIN vendor_supplier_ownership own
                          ON own.vendor_id = v.id AND own.provider_id = r.provider_id
                        WHERE v.enabled
                          AND octet_length(v.credential_ciphertext) > 0
                          AND r.credential_version = v.credential_effective_revision
                          AND r.status IN ('unknown', 'running', 'timeout', 'rate_limited', 'transient_error')
                    )
                    OR EXISTS(
                        SELECT 1
                        FROM vendor_model_readiness m
                        JOIN vendors v ON v.id = m.vendor_id
                        JOIN vendor_supplier_ownership own
                          ON own.vendor_id = v.id AND own.provider_id = m.provider_id
                        WHERE v.enabled
                          AND octet_length(v.credential_ciphertext) > 0
                          AND m.credential_version = v.credential_effective_revision
                          AND m.stage IN ('discovered', 'checking_pricing', 'verifying')
                    )
                    OR EXISTS(
                        SELECT 1
                        FROM vendors v
                        JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
                        JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
                        WHERE v.enabled
                          AND octet_length(v.credential_ciphertext) > 0
                          AND NOT EXISTS (
                              SELECT 1 FROM vendor_discovery_receipts r
                              WHERE r.vendor_id = v.id
                                AND r.provider_id = own.provider_id
                                AND r.credential_version = v.credential_effective_revision
                          )
                    )
                ) AS has_pending_discovery,
                EXISTS(
                    SELECT 1
                    FROM provider_offers f
                    JOIN vendor_models vm ON vm.alias = f.model_alias AND vm.vendor_id = f.vendor_id
                    JOIN vendors v ON v.id = vm.vendor_id
                    JOIN vendor_supplier_ownership own
                      ON own.vendor_id = v.id AND own.provider_id = f.provider_id
                    WHERE f.active
                      AND vm.enabled
                      AND v.enabled
                      AND octet_length(v.credential_ciphertext) > 0
                      AND niu_model_has_enabled_vendor(vm.alias)
                      AND niu_offer_qualification_current(f.provider_id, f.id, f.current_revision)
                      AND EXISTS (
                          SELECT 1 FROM platform_retail_price_heads pr
                          WHERE pr.model_alias = COALESCE(niu_public_model_id(v.api_base, vm.upstream_model), vm.alias)
                             OR pr.model_alias = vm.alias
                      )
                      AND NOT EXISTS (
                          SELECT 1 FROM vendor_model_health mh
                          WHERE mh.vendor_id = v.id
                            AND mh.model_alias = vm.alias
                            AND mh.status <> 'healthy'
                            AND mh.unhealthy_until > statement_timestamp()
                      )
                      AND (
                          EXISTS (
                              SELECT 1 FROM vendor_model_readiness vmr
                              WHERE vmr.vendor_id = v.id
                                AND vmr.provider_id = own.provider_id
                                AND vmr.upstream_model = vm.upstream_model
                                AND vmr.credential_version = v.credential_effective_revision
                                AND vmr.last_verified_at IS NOT NULL
                          )
                          OR EXISTS (
                              SELECT 1 FROM provider_credential_job_probes prb
                              WHERE prb.vendor_id = v.id
                                AND prb.model_alias = vm.alias
                                AND prb.upstream_model = vm.upstream_model
                                AND prb.execution_state = 'confirmed_verified'
                                AND prb.probe_kind <> 'catalog_only'
                                AND (
                                    (v.credential_fingerprint IS NOT NULL AND prb.candidate_fingerprint = v.credential_fingerprint)
                                    OR (prb.candidate_fingerprint IS NULL AND prb.completed_at >= COALESCE(v.credential_rotated_at, v.created_at))
                                )
                          )
                          OR EXISTS (
                              SELECT 1 FROM vendor_model_health mh
                              WHERE mh.vendor_id = v.id
                                AND mh.model_alias = vm.alias
                                AND mh.status = 'healthy'
                                AND mh.last_checked_at >= COALESCE(v.credential_rotated_at, v.created_at)
                          )
                          OR EXISTS (
                              SELECT 1 FROM provider_offer_qualification_reviews q
                              WHERE q.provider_id = f.provider_id
                                AND q.offer_id = f.id
                                AND q.id = f.current_qualification_review
                                AND q.rate_revision = f.current_revision
                                AND q.revoked_at IS NULL
                                AND q.valid_until > statement_timestamp()
                                AND q.reviewed_at >= COALESCE(v.credential_rotated_at, v.created_at)
                                AND NOT EXISTS (
                                    SELECT 1 FROM provider_qualification_revocations rev
                                    WHERE rev.offer_review_id = q.id
                                )
                          )
                      )
                ) AS has_global_ready_models
            "#,
        )
        .fetch_one(&self.pool)
        .await?;

        let has_configured_sources: bool = row.get("has_configured_sources");
        let has_pending_discovery: bool = row.get("has_pending_discovery");
        let has_global_ready_models: bool = row.get("has_global_ready_models");

        if !has_configured_sources {
            if is_platform_admin {
                return Ok(WorkspaceCatalogState::NoConfiguredSources);
            }
            return Ok(WorkspaceCatalogState::NoVisibleModels);
        }
        if has_pending_discovery {
            return Ok(WorkspaceCatalogState::DiscoveryPending);
        }
        if has_project_scope && has_global_ready_models {
            return Ok(WorkspaceCatalogState::NoGrant);
        }
        Ok(WorkspaceCatalogState::NoVisibleModels)
    }

    async fn load_admin_model_source_rows(&self) -> Result<Vec<AdminModelSourceRow>, StoreError> {
        let rows = sqlx::query(
            r#"
            WITH route_facts AS (
                SELECT
                    own.provider_id,
                    p.slug AS provider_slug,
                    p.name AS provider_name,
                    v.id AS vendor_id,
                    v.key_ordinal,
                    v.credential_hint,
                    v.enabled AS vendor_enabled,
                    vm.upstream_model,
                    vm.alias AS route_alias,
                    vm.enabled AS route_enabled,
                    COALESCE(
                        CASE WHEN NOT EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id)
                                  AND NOT (vm.capabilities ? 'video_schema')
                            THEN niu_public_model_id(v.api_base, vm.upstream_model)
                        END,
                        vm.alias
                    ) AS canonical_model_id,
                    COALESCE(vm.capabilities->'catalog'->>'name', vm.upstream_model) AS display_name,
                    COALESCE(vm.capabilities->'catalog', '{}'::jsonb) AS catalog_metadata,
                    EXISTS(SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id) AS is_personal,
                    EXISTS(
                        SELECT 1 FROM provider_offers f
                        WHERE f.vendor_id = vm.vendor_id
                          AND f.model_alias = vm.alias
                          AND f.active
                          AND niu_offer_qualification_current(f.provider_id, f.id, f.current_revision)
                    ) AS offer_ready,
                    (
                        SELECT pr.currency
                        FROM platform_retail_price_heads pr
                        WHERE pr.model_alias = COALESCE(niu_public_model_id(v.api_base, vm.upstream_model), vm.alias)
                           OR pr.model_alias = vm.alias
                        ORDER BY (pr.rate_kind = 'text') DESC, pr.id ASC
                        LIMIT 1
                    ) AS retail_currency,
                    (
                        SELECT pr.rate_kind
                        FROM platform_retail_price_heads pr
                        WHERE pr.model_alias = COALESCE(niu_public_model_id(v.api_base, vm.upstream_model), vm.alias)
                           OR pr.model_alias = vm.alias
                        ORDER BY (pr.rate_kind = 'text') DESC, pr.id ASC
                        LIMIT 1
                    ) AS retail_rate_kind,
                    (
                        SELECT mh.status
                        FROM vendor_model_health mh
                        WHERE mh.vendor_id = v.id
                          AND mh.model_alias = vm.alias
                          AND mh.status <> 'healthy'
                          AND mh.unhealthy_until > statement_timestamp()
                        LIMIT 1
                    ) AS unhealthy_status,
                    (
                        SELECT to_char(c.cooldown_until AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')
                        FROM vendor_cooldowns c
                        WHERE c.vendor_id = v.id
                          AND c.cooldown_until > statement_timestamp()
                        LIMIT 1
                    ) AS cooldown_until,
                    (
                        (vmr.last_verified_at IS NOT NULL)
                        OR EXISTS(
                            SELECT 1 FROM provider_credential_job_probes prb
                            WHERE prb.vendor_id = v.id
                              AND prb.model_alias = vm.alias
                              AND prb.upstream_model = vm.upstream_model
                              AND prb.execution_state = 'confirmed_verified'
                              AND prb.probe_kind <> 'catalog_only'
                              AND (
                                  (v.credential_fingerprint IS NOT NULL AND prb.candidate_fingerprint = v.credential_fingerprint)
                                  OR (prb.candidate_fingerprint IS NULL AND prb.completed_at >= COALESCE(v.credential_rotated_at, v.created_at))
                              )
                        )
                        OR EXISTS(
                            SELECT 1 FROM vendor_model_health mh
                            WHERE mh.vendor_id = v.id
                              AND mh.model_alias = vm.alias
                              AND mh.status = 'healthy'
                              AND mh.last_checked_at >= COALESCE(v.credential_rotated_at, v.created_at)
                        )
                        OR EXISTS(
                            SELECT 1 FROM provider_offers f
                            JOIN provider_offer_qualification_reviews q
                              ON q.provider_id = f.provider_id
                             AND q.offer_id = f.id
                             AND q.id = f.current_qualification_review
                            WHERE f.vendor_id = v.id
                              AND f.model_alias = vm.alias
                              AND f.active
                              AND q.rate_revision = f.current_revision
                              AND q.revoked_at IS NULL
                              AND q.valid_until > statement_timestamp()
                              AND q.reviewed_at >= COALESCE(v.credential_rotated_at, v.created_at)
                              AND NOT EXISTS (
                                  SELECT 1 FROM provider_qualification_revocations rev
                                  WHERE rev.offer_review_id = q.id
                              )
                        )
                    ) AS has_execution_evidence,
                    vmr.stage AS readiness_stage,
                    vmr.observed_model_version,
                    vmr.error_code AS readiness_error_code,
                    to_char(vmr.last_checked_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_checked_at,
                    to_char(vmr.last_verified_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_verified_at,
                    to_char(vmr.next_check_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS next_check_at,
                    COALESCE(vmr.previous_attempts, '[]'::jsonb) AS previous_attempts
                FROM vendor_models vm
                JOIN vendors v ON v.id = vm.vendor_id
                JOIN vendor_supplier_ownership own ON own.vendor_id = v.id
                JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
                LEFT JOIN vendor_model_readiness vmr
                    ON vmr.vendor_id = vm.vendor_id
                   AND vmr.provider_id = own.provider_id
                   AND vmr.upstream_model = vm.upstream_model
                   AND vmr.credential_version = v.credential_effective_revision
                WHERE octet_length(v.credential_ciphertext) > 0
            ),
            discovered_only AS (
                SELECT
                    vmr.provider_id,
                    p.slug AS provider_slug,
                    p.name AS provider_name,
                    v.id AS vendor_id,
                    v.key_ordinal,
                    v.credential_hint,
                    v.enabled AS vendor_enabled,
                    vmr.upstream_model,
                    vmr.route_alias,
                    FALSE AS route_enabled,
                    vmr.canonical_model_id,
                    COALESCE(vmr.display_name, vmr.upstream_model) AS display_name,
                    COALESCE(vmr.catalog_metadata, '{}'::jsonb) AS catalog_metadata,
                    EXISTS(SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id) AS is_personal,
                    FALSE AS offer_ready,
                    (
                        SELECT pr.currency
                        FROM platform_retail_price_heads pr
                        WHERE pr.model_alias = vmr.canonical_model_id
                        ORDER BY (pr.rate_kind = 'text') DESC, pr.id ASC
                        LIMIT 1
                    ) AS retail_currency,
                    (
                        SELECT pr.rate_kind
                        FROM platform_retail_price_heads pr
                        WHERE pr.model_alias = vmr.canonical_model_id
                        ORDER BY (pr.rate_kind = 'text') DESC, pr.id ASC
                        LIMIT 1
                    ) AS retail_rate_kind,
                    NULL::text AS unhealthy_status,
                    (
                        SELECT to_char(c.cooldown_until AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"')
                        FROM vendor_cooldowns c
                        WHERE c.vendor_id = v.id
                          AND c.cooldown_until > statement_timestamp()
                        LIMIT 1
                    ) AS cooldown_until,
                    (vmr.last_verified_at IS NOT NULL) AS has_execution_evidence,
                    vmr.stage AS readiness_stage,
                    vmr.observed_model_version,
                    vmr.error_code AS readiness_error_code,
                    to_char(vmr.last_checked_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_checked_at,
                    to_char(vmr.last_verified_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS last_verified_at,
                    to_char(vmr.next_check_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS"Z"') AS next_check_at,
                    COALESCE(vmr.previous_attempts, '[]'::jsonb) AS previous_attempts
                FROM vendor_model_readiness vmr
                JOIN vendors v ON v.id = vmr.vendor_id
                JOIN vendor_supplier_ownership own
                  ON own.vendor_id = v.id AND own.provider_id = vmr.provider_id
                JOIN provider_businesses p ON p.id = own.provider_id AND p.deleted_at IS NULL
                WHERE octet_length(v.credential_ciphertext) > 0
                  AND vmr.credential_version = v.credential_effective_revision
                  AND NOT EXISTS (
                      SELECT 1 FROM vendor_models vm
                      WHERE vm.vendor_id = vmr.vendor_id
                        AND vm.upstream_model = vmr.upstream_model
                  )
            )
            SELECT * FROM route_facts
            UNION ALL
            SELECT * FROM discovered_only
            "#,
        )
        .fetch_all(&self.pool)
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let vendor_enabled: bool = row.get("vendor_enabled");
            let route_enabled: bool = row.get("route_enabled");
            let is_personal: bool = row.get("is_personal");
            let offer_ready: bool = row.get("offer_ready");
            let retail_currency: Option<String> = row.get("retail_currency");
            let retail_rate_kind: Option<String> = row.get("retail_rate_kind");
            let unhealthy_status: Option<String> = row.get("unhealthy_status");
            let cooldown_until: Option<String> = row.get("cooldown_until");
            let has_execution_evidence: bool = row.get("has_execution_evidence");
            let readiness_stage_raw: Option<String> = row.get("readiness_stage");
            let readiness_error_code: Option<String> = row.get("readiness_error_code");
            let route_alias: Option<String> = row.get("route_alias");

            let stored_stage = readiness_stage_raw
                .as_deref()
                .map(ModelReadinessStage::from_db);

            // Compute live effective stage strictly from verified backend facts.
            let (effective_stage, error_code, selection_reason) = if !vendor_enabled {
                (ModelReadinessStage::Paused, None, "key_paused")
            } else if stored_stage == Some(ModelReadinessStage::MismatchSuspended) {
                (
                    ModelReadinessStage::MismatchSuspended,
                    readiness_error_code.or_else(|| Some("version_mismatch".to_owned())),
                    "version_mismatch_suspended",
                )
            } else if let Some(ref bad) = unhealthy_status {
                if bad == "region_unavailable" {
                    (
                        ModelReadinessStage::Restricted,
                        Some("region_restricted".to_owned()),
                        "region_restricted",
                    )
                } else {
                    (
                        ModelReadinessStage::VerificationFailed,
                        Some(bad.clone()),
                        "health_excluded",
                    )
                }
            } else if route_alias.is_some() {
                if !route_enabled {
                    (ModelReadinessStage::Paused, None, "route_disabled")
                } else if is_personal || (offer_ready && retail_currency.is_some()) {
                    if cooldown_until.is_some() {
                        (
                            ModelReadinessStage::Verifying,
                            Some("cooling_down".to_owned()),
                            "vendor_cooling_down",
                        )
                    } else if !has_execution_evidence {
                        (
                            ModelReadinessStage::Verifying,
                            Some("awaiting_execution_verification".to_owned()),
                            "awaiting_execution_verification",
                        )
                    } else {
                        (
                            ModelReadinessStage::Ready,
                            None,
                            if is_personal {
                                "owner_funded_verified"
                            } else {
                                "verified_and_priced"
                            },
                        )
                    }
                } else if !offer_ready {
                    (
                        stored_stage
                            .filter(|s| {
                                matches!(
                                    s,
                                    ModelReadinessStage::CheckingPricing
                                        | ModelReadinessStage::PricingRequired
                                )
                            })
                            .unwrap_or(ModelReadinessStage::CheckingPricing),
                        readiness_error_code
                            .or_else(|| Some("missing_procurement_basis".to_owned())),
                        "awaiting_procurement_basis",
                    )
                } else {
                    (
                        ModelReadinessStage::PricingRequired,
                        Some("missing_retail_price".to_owned()),
                        "awaiting_retail_price",
                    )
                }
            } else {
                let stage = match stored_stage.unwrap_or(ModelReadinessStage::Discovered) {
                    // Never surface Ready without an active route and current execution evidence.
                    ModelReadinessStage::Ready => ModelReadinessStage::Verifying,
                    other => other,
                };
                let reason = match stage {
                    ModelReadinessStage::CheckingPricing => "checking_pricing",
                    ModelReadinessStage::PricingRequired => "awaiting_pricing",
                    ModelReadinessStage::Verifying => "verifying_live_call",
                    ModelReadinessStage::Restricted => "region_restricted",
                    ModelReadinessStage::VerificationFailed => "verification_failed",
                    ModelReadinessStage::Paused => "key_paused",
                    ModelReadinessStage::Ready => "verified_and_priced",
                    ModelReadinessStage::MismatchSuspended => "version_mismatch_suspended",
                    ModelReadinessStage::Discovered => "discovered_preparing",
                };
                (stage, readiness_error_code, reason)
            };

            let billing_summary = if effective_stage == ModelReadinessStage::Ready {
                if is_personal {
                    Some("own_key".to_owned())
                } else if retail_rate_kind.as_deref() == Some("media") {
                    Some("per_request".to_owned())
                } else {
                    Some("pay_as_you_go".to_owned())
                }
            } else {
                None
            };

            out.push(AdminModelSourceRow {
                provider_id: row.get("provider_id"),
                provider_slug: row.get("provider_slug"),
                provider_name: row.get("provider_name"),
                vendor_id: row.get("vendor_id"),
                key_ordinal: row.get("key_ordinal"),
                credential_hint: row.get("credential_hint"),
                upstream_model: row.get("upstream_model"),
                route_alias,
                canonical_model_id: row.get("canonical_model_id"),
                display_name: row.get("display_name"),
                catalog_metadata: row.get("catalog_metadata"),
                effective_stage,
                observed_model_version: row.get("observed_model_version"),
                error_code,
                last_checked_at: row.get("last_checked_at"),
                last_verified_at: row.get("last_verified_at"),
                next_check_at: row.get::<Option<String>, _>("next_check_at").or(cooldown_until),
                previous_attempts: row.get("previous_attempts"),
                billing_summary,
                retail_currency,
                selection_reason: selection_reason.to_owned(),
            });
        }
        Ok(out)
    }

    /// Return the G1-verified concrete executed model bound to `(vendor_id, upstream_model)`
    /// for its currently active credential version, if any.
    pub async fn verified_observed_model_version(
        &self,
        vendor_id: Uuid,
        upstream_model: &str,
    ) -> Result<Option<String>, StoreError> {
        let observed: Option<String> = sqlx::query_scalar(
            r#"
            SELECT r.observed_model_version
            FROM vendor_model_readiness r
            JOIN vendors v ON v.id = r.vendor_id
            WHERE r.vendor_id = $1
              AND r.upstream_model = $2
              AND r.credential_version = v.credential_effective_revision
              AND r.observed_model_version IS NOT NULL
              AND r.last_verified_at IS NOT NULL
              AND r.stage = 'ready'
            LIMIT 1
            "#,
        )
        .bind(vendor_id)
        .bind(upstream_model)
        .fetch_optional(&self.pool)
        .await?
        .flatten();
        Ok(observed)
    }
}

struct AdminModelSourceRow {
    provider_id: Uuid,
    provider_slug: String,
    provider_name: String,
    vendor_id: Uuid,
    key_ordinal: Option<i32>,
    credential_hint: Option<String>,
    upstream_model: String,
    route_alias: Option<String>,
    canonical_model_id: String,
    display_name: Option<String>,
    catalog_metadata: Value,
    effective_stage: ModelReadinessStage,
    observed_model_version: Option<String>,
    error_code: Option<String>,
    last_checked_at: Option<String>,
    last_verified_at: Option<String>,
    next_check_at: Option<String>,
    previous_attempts: Value,
    billing_summary: Option<String>,
    retail_currency: Option<String>,
    selection_reason: String,
}

/// When multiple keys serve the same canonical model on a provider (or globally),
/// pick the strongest customer-facing readiness stage (Ready > Verifying > CheckingPricing > ...).
fn stronger_stage(a: ModelReadinessStage, b: ModelReadinessStage) -> ModelReadinessStage {
    fn rank(s: ModelReadinessStage) -> u8 {
        match s {
            ModelReadinessStage::Ready => 9,
            ModelReadinessStage::Verifying => 8,
            ModelReadinessStage::CheckingPricing => 7,
            ModelReadinessStage::Discovered => 6,
            ModelReadinessStage::PricingRequired => 5,
            ModelReadinessStage::Restricted => 4,
            ModelReadinessStage::MismatchSuspended => 3,
            ModelReadinessStage::VerificationFailed => 2,
            ModelReadinessStage::Paused => 1,
        }
    }
    if rank(b) > rank(a) { b } else { a }
}
