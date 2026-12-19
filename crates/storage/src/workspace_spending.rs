//! Customer retail limits; never derived from procurement prices.
use crate::{OperatorAuditActor, Store, StoreError, TenantScope};
use serde_json::Value;
use uuid::Uuid;

/// Actor authority for writing a customer workspace spending limit.
/// Platform administrators are authorized and audited distinctly without ever
/// receiving or impersonating customer organization membership.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceLimitActor {
    Installation,
    Member(Uuid),
    PlatformAdmin(Uuid),
}

/// Update payload for cumulative and/or monthly workspace spending limits.
/// When an optional cap is `None` on an update (`expected_revision > 0`), the
/// existing cap in that dimension is preserved unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceLimitUpdate {
    pub limit_nanos: Option<i64>,
    pub monthly_limit_nanos: Option<i64>,
    pub monthly_timezone: Option<String>,
    pub expected_revision: i64,
}

impl Store {
    /// Account currencies and this workspace's retail commitments only.
    /// Company funds and other workspaces' usage never enter this projection.
    pub async fn customer_workspace_spending_limits(
        &self,
        scope: TenantScope,
    ) -> Result<Vec<Value>, StoreError> {
        self.customer_workspace_spending_limits_in_timezone(scope, None)
            .await
    }

    /// Account currencies and this workspace's retail commitments, evaluating
    /// unconfigured monthly period boundaries in `default_timezone` (validated
    /// against `pg_timezone_names`, falling back to `'UTC'`). Configured rows
    /// always use their persisted `monthly_timezone`.
    pub async fn customer_workspace_spending_limits_in_timezone(
        &self,
        scope: TenantScope,
        default_timezone: Option<&str>,
    ) -> Result<Vec<Value>, StoreError> {
        let fallback_tz = match default_timezone
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 64)
        {
            Some(tz) if tz != "UTC" => {
                let valid: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_timezone_names WHERE name = $1)",
                )
                .bind(tz)
                .fetch_one(&self.pool)
                .await?;
                if valid {
                    tz.to_owned()
                } else {
                    "UTC".to_owned()
                }
            }
            _ => "UTC".to_owned(),
        };
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'currency', a.currency,
                'limit_nanos', l.limit_nanos::text,
                'monthly_limit_nanos', l.monthly_limit_nanos::text,
                'monthly_timezone', COALESCE(l.monthly_timezone, $3),
                'monthly_period_start', niu_workspace_month_start(COALESCE(l.monthly_timezone, $3)),
                'monthly_resets_at', niu_workspace_month_next(COALESCE(l.monthly_timezone, $3)),
                'revision', l.revision::text,
                'committed_nanos', niu_customer_workspace_committed(a.organization_id, p.id, a.id)::text,
                'monthly_committed_nanos', niu_customer_workspace_monthly_committed(
                    a.organization_id, p.id, a.id, COALESCE(l.monthly_timezone, $3)
                )::text
             )
             FROM projects p
             JOIN customer_balance_accounts a ON a.organization_id = p.organization_id
             LEFT JOIN customer_workspace_spending_limits l
               ON l.organization_id = p.organization_id
              AND l.project_id = p.id
              AND l.account_id = a.id
             WHERE p.organization_id = $1 AND p.id = $2
             ORDER BY a.currency",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(&fallback_tz)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Scoped revision keyset. Baseline timestamps remain unknown on upgrade.
    pub async fn customer_workspace_spending_limit_history(
        &self,
        scope: TenantScope,
        currency: &str,
        before_revision: Option<i64>,
        limit: i64,
    ) -> Result<Vec<Value>, StoreError> {
        if !(1..=100).contains(&limit) || before_revision.is_some_and(|v| v <= 0) {
            return Err(StoreError::Conflict);
        }
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'currency', currency,
                'revision', revision::text,
                'limit_nanos', limit_nanos::text,
                'monthly_limit_nanos', monthly_limit_nanos::text,
                'monthly_timezone', monthly_timezone,
                'recorded_at', recorded_at,
                'source', source,
                'actor_kind', actor_kind,
                'actor_name', actor_name
             )
             FROM customer_workspace_limit_history
             WHERE organization_id = $1 AND project_id = $2 AND currency = $3
               AND ($4::bigint IS NULL OR revision < $4)
             ORDER BY revision DESC
             LIMIT $5",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(currency)
        .bind(before_revision)
        .bind(limit)
        .fetch_all(&self.pool)
        .await?)
    }

    /// Optimistic, account-serialized configuration of the cumulative workspace limit.
    /// Existing paid liability cannot be invalidated by lowering a limit.
    pub async fn set_customer_workspace_spending_limit(
        &self,
        scope: TenantScope,
        currency: &str,
        limit_nanos: i64,
        expected_revision: i64,
    ) -> Result<i64, StoreError> {
        self.set_workspace_limit_v2(
            scope,
            currency,
            WorkspaceLimitUpdate {
                limit_nanos: Some(limit_nanos),
                monthly_limit_nanos: None,
                monthly_timezone: None,
                expected_revision,
            },
            None,
        )
        .await
    }

    pub async fn set_customer_workspace_spending_limit_audited(
        &self,
        scope: TenantScope,
        currency: &str,
        limit_nanos: i64,
        expected_revision: i64,
        actor: OperatorAuditActor,
    ) -> Result<i64, StoreError> {
        let mapped_actor = match actor {
            OperatorAuditActor::Installation => WorkspaceLimitActor::Installation,
            OperatorAuditActor::Operator(id) => WorkspaceLimitActor::Member(id),
        };
        self.set_workspace_limit_v2(
            scope,
            currency,
            WorkspaceLimitUpdate {
                limit_nanos: Some(limit_nanos),
                monthly_limit_nanos: None,
                monthly_timezone: None,
                expected_revision,
            },
            Some(mapped_actor),
        )
        .await
    }

    /// Set cumulative and/or monthly workspace spending limits with explicit actor
    /// distinction (`Member`, `PlatformAdmin`, or `Installation`). Preserves any
    /// existing cumulative constraint when updating only the monthly cap and vice versa.
    pub async fn set_customer_workspace_spending_limit_v2(
        &self,
        scope: TenantScope,
        currency: &str,
        update: WorkspaceLimitUpdate,
        actor: WorkspaceLimitActor,
    ) -> Result<i64, StoreError> {
        self.set_workspace_limit_v2(scope, currency, update, Some(actor))
            .await
    }

    async fn set_workspace_limit_v2(
        &self,
        scope: TenantScope,
        currency: &str,
        update: WorkspaceLimitUpdate,
        actor: Option<WorkspaceLimitActor>,
    ) -> Result<i64, StoreError> {
        let mut tx = self.begin_tx().await?;
        let next_revision =
            Self::set_workspace_limit_v2_in_tx(&mut tx, scope, currency, update, actor).await?;
        crate::commit_tx(tx).await?;
        Ok(next_revision)
    }

    pub(crate) async fn set_workspace_limit_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        currency: &str,
        limit_nanos: i64,
        expected_revision: i64,
        actor: Option<OperatorAuditActor>,
    ) -> Result<(), StoreError> {
        let mapped = actor.map(|a| match a {
            OperatorAuditActor::Installation => WorkspaceLimitActor::Installation,
            OperatorAuditActor::Operator(id) => WorkspaceLimitActor::Member(id),
        });
        Self::set_workspace_limit_v2_in_tx(
            tx,
            scope,
            currency,
            WorkspaceLimitUpdate {
                limit_nanos: Some(limit_nanos),
                monthly_limit_nanos: None,
                monthly_timezone: None,
                expected_revision,
            },
            mapped,
        )
        .await
        .map(|_| ())
    }

    pub(crate) async fn set_workspace_limit_v2_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        currency: &str,
        update: WorkspaceLimitUpdate,
        actor: Option<WorkspaceLimitActor>,
    ) -> Result<i64, StoreError> {
        if update.limit_nanos.is_none() && update.monthly_limit_nanos.is_none() {
            return Err(StoreError::InvalidPrice);
        }
        if update.limit_nanos.is_some_and(|v| v < 0)
            || update.monthly_limit_nanos.is_some_and(|v| v < 0)
            || update.expected_revision < 0
            || update.expected_revision == i64::MAX
        {
            return Err(StoreError::InvalidPrice);
        }
        if let Some(ref tz) = update.monthly_timezone {
            let trimmed = tz.trim();
            if trimmed.is_empty() || trimmed.len() > 64 {
                return Err(StoreError::InvalidPrice);
            }
            if trimmed != "UTC" {
                let valid_tz: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_timezone_names WHERE name = $1)",
                )
                .bind(trimmed)
                .fetch_one(&mut **tx)
                .await?;
                if !valid_tz {
                    return Err(StoreError::InvalidPrice);
                }
            }
        }
        let actor_value = match actor {
            None => String::new(),
            Some(WorkspaceLimitActor::Installation) => "installation".into(),
            Some(WorkspaceLimitActor::Member(id)) => {
                sqlx::query(
                    "SELECT id FROM admin_operators
                     WHERE id = $1 AND role = 'owner' AND revoked_at IS NULL
                       AND organization_id = $2
                       AND (project_id IS NULL OR project_id = $3)
                     FOR SHARE",
                )
                .bind(id)
                .bind(scope.organization_id)
                .bind(scope.project_id)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or(StoreError::Unauthorized)?;
                id.to_string()
            }
            Some(WorkspaceLimitActor::PlatformAdmin(id)) => {
                sqlx::query(
                    "SELECT id FROM admin_operators
                     WHERE id = $1 AND platform_admin = TRUE AND revoked_at IS NULL
                     FOR SHARE",
                )
                .bind(id)
                .fetch_optional(&mut **tx)
                .await?
                .ok_or(StoreError::Unauthorized)?;
                format!("platform_admin:{id}")
            }
        };
        sqlx::query("SELECT set_config('niu.workspace_limit_actor', $1, true)")
            .bind(actor_value)
            .execute(&mut **tx)
            .await?;
        let account: Uuid = sqlx::query_scalar(
            "SELECT a.id
             FROM customer_balance_accounts a
             JOIN projects p ON p.organization_id = a.organization_id
             WHERE a.organization_id = $1 AND a.currency = $2 AND p.id = $3
             FOR NO KEY UPDATE OF a",
        )
        .bind(scope.organization_id)
        .bind(currency)
        .bind(scope.project_id)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or(StoreError::Conflict)?;

        let existing: Option<(Option<i64>, Option<i64>, String, i64)> = sqlx::query_as(
            "SELECT limit_nanos, monthly_limit_nanos, monthly_timezone, revision
             FROM customer_workspace_spending_limits
             WHERE organization_id = $1 AND project_id = $2
               AND account_id = $3 AND currency = $4
             FOR UPDATE",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(account)
        .bind(currency)
        .fetch_optional(&mut **tx)
        .await?;

        let (final_limit, final_monthly_limit, final_timezone) = match existing {
            None => {
                if update.expected_revision != 0 {
                    return Err(StoreError::Conflict);
                }
                let tz = update
                    .monthly_timezone
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("UTC")
                    .to_owned();
                (update.limit_nanos, update.monthly_limit_nanos, tz)
            }
            Some((prev_limit, prev_monthly, prev_tz, prev_rev)) => {
                if prev_rev != update.expected_revision {
                    return Err(StoreError::Conflict);
                }
                let tz = update
                    .monthly_timezone
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .unwrap_or(prev_tz);
                (
                    update.limit_nanos.or(prev_limit),
                    update.monthly_limit_nanos.or(prev_monthly),
                    tz,
                )
            }
        };

        if final_limit.is_none() && final_monthly_limit.is_none() {
            return Err(StoreError::InvalidPrice);
        }

        if let Some(cap) = final_limit {
            let exceeded: bool =
                sqlx::query_scalar("SELECT niu_customer_workspace_committed($1, $2, $3) > $4")
                    .bind(scope.organization_id)
                    .bind(scope.project_id)
                    .bind(account)
                    .bind(cap)
                    .fetch_one(&mut **tx)
                    .await?;
            if exceeded {
                return Err(StoreError::BudgetExceeded);
            }
        }
        if let Some(monthly_cap) = final_monthly_limit {
            let exceeded: bool = sqlx::query_scalar(
                "SELECT niu_customer_workspace_monthly_committed($1, $2, $3, $4) > $5",
            )
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(account)
            .bind(&final_timezone)
            .bind(monthly_cap)
            .fetch_one(&mut **tx)
            .await?;
            if exceeded {
                return Err(StoreError::BudgetExceeded);
            }
        }

        let changed = if update.expected_revision == 0 {
            sqlx::query(
                "INSERT INTO customer_workspace_spending_limits(
                    organization_id, project_id, account_id, currency,
                    limit_nanos, monthly_limit_nanos, monthly_timezone, revision
                 ) VALUES ($1, $2, $3, $4, $5, $6, $7, 1)
                 ON CONFLICT DO NOTHING",
            )
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(account)
            .bind(currency)
            .bind(final_limit)
            .bind(final_monthly_limit)
            .bind(&final_timezone)
            .execute(&mut **tx)
            .await?
            .rows_affected()
        } else {
            sqlx::query(
                "UPDATE customer_workspace_spending_limits
                 SET limit_nanos = $5,
                     monthly_limit_nanos = $6,
                     monthly_timezone = $7,
                     revision = revision + 1
                 WHERE organization_id = $1 AND project_id = $2
                   AND account_id = $3 AND currency = $4 AND revision = $8",
            )
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(account)
            .bind(currency)
            .bind(final_limit)
            .bind(final_monthly_limit)
            .bind(&final_timezone)
            .bind(update.expected_revision)
            .execute(&mut **tx)
            .await?
            .rows_affected()
        };
        if changed != 1 {
            return Err(StoreError::Conflict);
        }
        Ok(update.expected_revision + 1)
    }

    pub async fn customer_workspace_spending_limit(
        &self,
        scope: TenantScope,
        currency: &str,
    ) -> Result<Option<Value>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT jsonb_build_object(
                'currency', currency,
                'limit_nanos', limit_nanos::text,
                'monthly_limit_nanos', monthly_limit_nanos::text,
                'monthly_timezone', monthly_timezone,
                'monthly_period_start', niu_workspace_month_start(monthly_timezone),
                'monthly_resets_at', niu_workspace_month_next(monthly_timezone),
                'revision', revision::text,
                'committed_nanos', niu_customer_workspace_committed(organization_id, project_id, account_id)::text,
                'monthly_committed_nanos', niu_customer_workspace_monthly_committed(
                    organization_id, project_id, account_id, monthly_timezone
                )::text
             )
             FROM customer_workspace_spending_limits
             WHERE organization_id = $1 AND project_id = $2 AND currency = $3",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(currency)
        .fetch_optional(&self.pool)
        .await?)
    }
}
