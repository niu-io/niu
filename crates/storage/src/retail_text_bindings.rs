//! Explicit workspace text enrollment and admission-time concrete retail prices.
//! Existing operation prices win before current configuration is consulted.
use crate::{
    OperatorAuditActor, RetailSchedule, Store, StoreError, TenantScope, TextRetailSchedule,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RetailTextEnrollmentPublication {
    pub model_alias: String,
    /// None explicitly restores legacy workspace tariff selection for future operations.
    #[serde(deserialize_with = "crate::retail_publication::required_optional_uuid")]
    pub price_id: Option<Uuid>,
    pub expected_version: String,
    pub idempotency_key: Uuid,
    pub reason: String,
}

impl Store {
    /// An explicit compatibility enrollment wins, including an explicit null
    /// selecting legacy prices. New workspaces inherit the published platform
    /// price in the installation's configured currency without enrollment.
    /// If a legacy explicit enrollment points to a head whose currency no longer
    /// matches the configured platform currency, ignore the stale head and fall
    /// back to the configured platform-currency price so inference never trips
    /// the platform-currency guard.
    pub(crate) async fn retail_text_price_in_tx(
        tx: &mut Transaction<'_, Postgres>,
        scope: TenantScope,
        model: &str,
    ) -> Result<Option<Uuid>, StoreError> {
        let row: (bool, Option<Uuid>, Option<Uuid>) = sqlx::query_as(
            "WITH explicit_enrollment AS (\
                SELECT e.price_id, \
                       CASE \
                         WHEN e.price_id IS NULL THEN TRUE \
                         ELSE EXISTS (\
                           SELECT 1 FROM platform_retail_price_heads h \
                           WHERE h.id = e.price_id \
                             AND (\
                               NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                               OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = h.currency)\
                             )\
                         ) \
                       END AS currency_valid \
                FROM retail_text_enrollments e \
                WHERE e.organization_id = $1 AND e.project_id = $2 AND e.model_alias = $3\
             ) \
             SELECT COALESCE((SELECT currency_valid FROM explicit_enrollment LIMIT 1), FALSE) AS has_valid_explicit, \
                    (SELECT price_id FROM explicit_enrollment LIMIT 1) AS explicit_price_id, \
                    (SELECT h.id FROM platform_retail_price_heads h \
                     JOIN platform_currency c ON c.singleton AND c.currency = h.currency \
                     WHERE h.model_alias = $3 AND h.rate_kind = 'text' AND h.current_revision IS NOT NULL \
                     LIMIT 1) AS default_price_id",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(model)
        .fetch_one(&mut **tx)
        .await?;
        if row.0 {
            return Ok(row.1);
        }
        Ok(row.2)
    }

    /// Own workspace configuration only; no other-customer promotion history.
    pub async fn retail_text_enrollment(
        &self,
        scope: TenantScope,
        model: &str,
    ) -> Result<Value, StoreError> {
        if model.is_empty()
            || model.len() > 200
            || model != model.trim()
            || model.chars().any(char::is_control)
        {
            return Err(StoreError::InvalidPrice);
        }
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM projects WHERE organization_id=$1 AND id=$2 FOR SHARE")
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        let mut configuration:Value=sqlx::query_scalar("SELECT jsonb_build_object('model_alias',$3::text,'price_id',e.price_id,'version',COALESCE(e.version,0)::text,'pricing_source',CASE WHEN e.price_id IS NULL THEN 'workspace' ELSE 'platform' END) FROM projects p LEFT JOIN retail_text_enrollments e ON e.organization_id=p.organization_id AND e.project_id=p.id AND e.model_alias=$3 WHERE p.organization_id=$1 AND p.id=$2")
            .bind(scope.organization_id).bind(scope.project_id).bind(model).fetch_one(&mut *tx).await?;
        let head = Self::retail_text_price_in_tx(&mut tx, scope, model).await?;
        configuration["price_id"] = json!(head);
        configuration["pricing_source"] = json!(if head.is_some() {
            "platform"
        } else {
            "workspace"
        });
        let selected = if let Some(head) = head {
            Some(Self::select_retail_price_in_tx(&mut tx, head, scope.organization_id).await?)
        } else {
            None
        };
        configuration["effective_price"] = json!(selected);
        crate::commit_tx(tx).await?;
        Ok(configuration)
    }

    /// Platform financial administration must be authorized by the caller.
    /// Enrollment selects a published price identity, not Provider readiness.
    pub async fn publish_retail_text_enrollment(
        &self,
        scope: TenantScope,
        input: &RetailTextEnrollmentPublication,
        actor: OperatorAuditActor,
    ) -> Result<Value, StoreError> {
        if input.model_alias.is_empty()
            || input.model_alias.len() > 200
            || input.model_alias != input.model_alias.trim()
            || input.model_alias.chars().any(char::is_control)
            || input.reason.is_empty()
            || input.reason != input.reason.trim()
            || input.reason.chars().count() > 500
            || input.reason.chars().any(char::is_control)
            || input.expected_version.is_empty()
            || !input.expected_version.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(StoreError::InvalidPrice);
        }
        let expected = input
            .expected_version
            .parse::<i64>()
            .map_err(|_| StoreError::InvalidPrice)?;
        let next = expected.checked_add(1).ok_or(StoreError::InvalidPrice)?;
        let intent = json!({"model_alias":input.model_alias,"price_id":input.price_id,
            "expected_version":expected.to_string(),"reason":input.reason});
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM projects WHERE organization_id=$1 AND id=$2 FOR UPDATE")
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;
        let prior: Option<(Uuid, i64, Value)> = sqlx::query_as(
            "SELECT id,version,intent FROM retail_text_enrollment_changes \
             WHERE organization_id=$1 AND project_id=$2 AND idempotency_key=$3",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(input.idempotency_key)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((id, version, saved)) = prior {
            return if saved == intent {
                crate::commit_tx(tx).await?;
                Ok(json!({"revision":id,"version":version.to_string(),
                    "model_alias":input.model_alias,"price_id":input.price_id}))
            } else {
                Err(StoreError::Conflict)
            };
        }
        if let Some(head) = input.price_id {
            // Identity is immutable. Do not acquire an exclusive price lock
            // while holding the workspace lock; publications never fan out here.
            let valid:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM platform_retail_price_heads h JOIN customer_balance_accounts account ON account.currency=h.currency AND account.organization_id=$3 WHERE h.id=$1 AND h.model_alias=$2 AND h.rate_kind='text' AND h.current_revision IS NOT NULL)")
                .bind(head).bind(&input.model_alias).bind(scope.organization_id).fetch_one(&mut *tx).await?;
            if !valid {
                return Err(StoreError::Conflict);
            }
        }
        sqlx::query("INSERT INTO retail_text_enrollments(organization_id,project_id,model_alias) VALUES($1,$2,$3) ON CONFLICT DO NOTHING")
            .bind(scope.organization_id).bind(scope.project_id).bind(&input.model_alias).execute(&mut *tx).await?;
        let version:i64=sqlx::query_scalar("SELECT version FROM retail_text_enrollments WHERE organization_id=$1 AND project_id=$2 AND model_alias=$3")
            .bind(scope.organization_id).bind(scope.project_id).bind(&input.model_alias).fetch_one(&mut *tx).await?;
        if version != expected {
            return Err(StoreError::Conflict);
        }
        let id = Uuid::new_v4();
        let (kind, operator) = actor.kind_and_id();
        sqlx::query("INSERT INTO retail_text_enrollment_changes(id,organization_id,project_id,model_alias,price_id,version,idempotency_key,intent,reason,actor_kind,actor_operator_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)")
            .bind(id).bind(scope.organization_id).bind(scope.project_id).bind(&input.model_alias)
            .bind(input.price_id).bind(next).bind(input.idempotency_key).bind(intent).bind(&input.reason)
            .bind(kind).bind(operator).execute(&mut *tx).await?;
        sqlx::query("UPDATE retail_text_enrollments SET price_id=$4,version=$5 WHERE organization_id=$1 AND project_id=$2 AND model_alias=$3")
            .bind(scope.organization_id).bind(scope.project_id).bind(&input.model_alias)
            .bind(input.price_id).bind(next).execute(&mut *tx).await?;
        crate::commit_tx(tx).await?;
        Ok(
            json!({"revision":id,"version":next.to_string(),"model_alias":input.model_alias,"price_id":input.price_id}),
        )
    }

    /// Ensure `(scope, model_alias)` explicitly resolves its workspace-level
    /// `customer_tariffs` (such as an authorized `$0.00` workspace waiver or
    /// workspace selling policy) instead of silently falling back to a global
    /// `platform_retail_price_heads` standard price.
    pub async fn opt_out_workspace_retail_text_enrollment(
        &self,
        scope: TenantScope,
        model_alias: &str,
        reason: &str,
        actor: OperatorAuditActor,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM projects WHERE organization_id=$1 AND id=$2 FOR UPDATE)",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            return Err(StoreError::Conflict);
        }
        let existing: Option<(Option<Uuid>, i64)> = sqlx::query_as(
            "SELECT price_id, version FROM retail_text_enrollments \
             WHERE organization_id=$1 AND project_id=$2 AND model_alias=$3",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(model_alias)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((None, _)) = existing {
            // Already explicitly opted out to workspace-level tariff.
            crate::commit_tx(tx).await?;
            return Ok(());
        }
        let next = existing.map(|(_, v)| v).unwrap_or(0) + 1;
        sqlx::query(
            "INSERT INTO retail_text_enrollments(organization_id,project_id,model_alias) \
             VALUES($1,$2,$3) ON CONFLICT DO NOTHING",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(model_alias)
        .execute(&mut *tx)
        .await?;
        let change_id = Uuid::new_v4();
        let (kind, operator) = actor.kind_and_id();
        let intent = json!({
            "action": "retail_text_enrollment_set",
            "model_alias": model_alias,
            "price_id": null,
            "reason": reason,
        });
        sqlx::query(
            "INSERT INTO retail_text_enrollment_changes(\
                 id,organization_id,project_id,model_alias,price_id,version,\
                 idempotency_key,intent,reason,actor_kind,actor_operator_id\
             ) VALUES($1,$2,$3,$4,NULL,$5,$6,$7,$8,$9,$10)",
        )
        .bind(change_id)
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(model_alias)
        .bind(next)
        .bind(change_id)
        .bind(intent)
        .bind(reason)
        .bind(kind)
        .bind(operator)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE retail_text_enrollments SET price_id=NULL, version=$4 \
             WHERE organization_id=$1 AND project_id=$2 AND model_alias=$3",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(model_alias)
        .bind(next)
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Select the workspace's effective platform retail text head, evaluate any
    /// active promotions under a SHARE lock on the head, and look up an existing
    /// immutable materialization — all in one database round-trip.
    async fn select_retail_text_materialization_in_tx(
        tx: &mut Transaction<'_, Postgres>,
        scope: TenantScope,
        model: &str,
    ) -> Result<Option<(crate::RetailSelection, Option<Uuid>)>, StoreError> {
        #[derive(sqlx::FromRow)]
        struct CombinedRow {
            head_id: Option<Uuid>,
            model_alias: Option<String>,
            currency: Option<String>,
            version: Option<i64>,
            current_revision: Option<Uuid>,
            schedule: Option<Value>,
            selected_at: Option<i64>,
            promotions_json: Option<Value>,
            existing_revision: Option<Uuid>,
        }
        #[derive(serde::Deserialize)]
        struct PromotionJson {
            id: Uuid,
            baseline_revision: Uuid,
            customer_organization_id: Option<Uuid>,
            schedule: Value,
        }
        let row: CombinedRow = sqlx::query_as(
            "WITH explicit_enrollment AS (\
                SELECT e.price_id, \
                       CASE \
                         WHEN e.price_id IS NULL THEN TRUE \
                         ELSE EXISTS (\
                           SELECT 1 FROM platform_retail_price_heads h \
                           WHERE h.id = e.price_id \
                             AND (\
                               NOT EXISTS (SELECT 1 FROM platform_currency WHERE singleton) \
                               OR EXISTS (SELECT 1 FROM platform_currency c WHERE c.singleton AND c.currency = h.currency)\
                             )\
                         ) \
                       END AS currency_valid \
                FROM retail_text_enrollments e \
                WHERE e.organization_id = $1 AND e.project_id = $2 AND e.model_alias = $3\
             ), chosen_head AS (\
                SELECT CASE \
                         WHEN COALESCE((SELECT currency_valid FROM explicit_enrollment LIMIT 1), FALSE) \
                           THEN (SELECT price_id FROM explicit_enrollment LIMIT 1) \
                         ELSE (SELECT h.id FROM platform_retail_price_heads h \
                               JOIN platform_currency c ON c.singleton AND c.currency = h.currency \
                               WHERE h.model_alias = $3 AND h.rate_kind = 'text' AND h.current_revision IS NOT NULL \
                               LIMIT 1) \
                       END AS head_id\
             ), locked_head AS MATERIALIZED (\
                SELECT h.id, h.model_alias, h.currency, h.version, h.current_revision, s.schedule \
                FROM chosen_head ch \
                JOIN platform_retail_price_heads h ON h.id = ch.head_id \
                JOIN platform_retail_standard_revisions s ON s.id = h.current_revision \
                FOR SHARE OF h\
             ), ts AS MATERIALIZED (\
                SELECT floor(extract(epoch FROM clock_timestamp()))::bigint AS selected_at \
                FROM locked_head\
             ), active_promos AS MATERIALIZED (\
                SELECT p.id, p.baseline_revision, p.customer_organization_id, p.schedule \
                FROM locked_head lh \
                CROSS JOIN ts \
                JOIN platform_retail_promotions p ON p.head_id = lh.id \
                LEFT JOIN platform_retail_promotion_retirements r ON r.promotion_id = p.id \
                WHERE (p.customer_organization_id IS NULL OR p.customer_organization_id = $1) \
                  AND p.effective_from <= ts.selected_at \
                  AND LEAST(p.effective_until, COALESCE(r.effective_until, p.effective_until)) > ts.selected_at \
                ORDER BY (p.customer_organization_id IS NOT NULL) DESC \
                LIMIT 3\
             ), top_promo AS (\
                SELECT id, baseline_revision FROM active_promos LIMIT 1\
             ) \
             SELECT ch.head_id, \
                    lh.model_alias, \
                    lh.currency, \
                    lh.version, \
                    lh.current_revision, \
                    lh.schedule, \
                    ts.selected_at, \
                    CASE WHEN lh.id IS NULL THEN NULL ELSE COALESCE((\
                        SELECT jsonb_agg(jsonb_build_object(\
                            'id', ap.id, \
                            'baseline_revision', ap.baseline_revision, \
                            'customer_organization_id', ap.customer_organization_id, \
                            'schedule', ap.schedule\
                        ) ORDER BY (ap.customer_organization_id IS NOT NULL) DESC) \
                        FROM active_promos ap\
                    ), '[]'::jsonb) END AS promotions_json, \
                    m.revision_id AS existing_revision \
             FROM chosen_head ch \
             LEFT JOIN locked_head lh ON lh.id = ch.head_id \
             LEFT JOIN ts ON lh.id IS NOT NULL \
             LEFT JOIN top_promo tp ON lh.id IS NOT NULL \
             LEFT JOIN customer_tariffs t \
               ON lh.id IS NOT NULL AND t.organization_id = $1 AND t.project_id = $2 AND t.model_alias = $3 \
             LEFT JOIN retail_text_materializations m \
               ON t.id IS NOT NULL \
              AND m.tariff_id = t.id \
              AND m.price_id = lh.id \
              AND m.standard_revision = COALESCE(tp.baseline_revision, lh.current_revision) \
              AND m.promotion_revision IS NOT DISTINCT FROM tp.id",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(model)
        .fetch_one(&mut **tx)
        .await?;
        let Some(head) = row.head_id else {
            return Ok(None);
        };
        let (
            Some(model_alias),
            Some(currency),
            Some(version),
            Some(current_revision),
            Some(base_schedule),
            Some(selected_at),
            Some(promotions_json),
        ) = (
            row.model_alias,
            row.currency,
            row.version,
            row.current_revision,
            row.schedule,
            row.selected_at,
            row.promotions_json,
        )
        else {
            return Err(StoreError::Conflict);
        };
        let promotions: Vec<PromotionJson> =
            serde_json::from_value(promotions_json).map_err(|_| StoreError::InvalidPrice)?;
        if promotions
            .iter()
            .filter(|p| p.customer_organization_id.is_some())
            .count()
            > 1
            || promotions
                .iter()
                .filter(|p| p.customer_organization_id.is_none())
                .count()
                > 1
        {
            return Err(StoreError::Conflict);
        }
        let (baseline_revision, promotion_revision, promotion_scope, schedule_val) =
            if let Some(selected) = promotions.into_iter().next() {
                (
                    selected.baseline_revision,
                    Some(selected.id),
                    Some(if selected.customer_organization_id.is_some() {
                        "customer"
                    } else {
                        "global"
                    }),
                    selected.schedule,
                )
            } else {
                (current_revision, None, None, base_schedule)
            };
        let schedule: RetailSchedule =
            serde_json::from_value(schedule_val).map_err(|_| StoreError::InvalidPrice)?;
        schedule.validate()?;
        Ok(Some((
            crate::RetailSelection {
                price_id: head,
                model_alias,
                currency,
                version: version.to_string(),
                current_standard_revision: current_revision,
                baseline_revision,
                promotion_revision,
                promotion_scope,
                selected_at: selected_at.to_string(),
                schedule,
            },
            row.existing_revision,
        )))
    }

    /// Optimized variant for fresh non-retry admission where `operation_id` was
    /// just inserted in this transaction (already exclusively locked and cannot
    /// have a prior `customer_operation_tariffs` row).
    /// Returns `(matched_platform_retail, bound_balance_account)`.
    pub(crate) async fn bind_platform_retail_text_with_hint_in_tx(
        tx: &mut Transaction<'_, Postgres>,
        scope: TenantScope,
        attempt: Uuid,
        operation_alias: &str,
        tariff_alias: &str,
        new_operation_id: Option<Uuid>,
    ) -> Result<(bool, bool), StoreError> {
        let operation = if let Some(op_id) = new_operation_id {
            op_id
        } else {
            let op_id: Uuid = sqlx::query_scalar("SELECT o.id FROM operations o JOIN attempts a ON a.operation_id=o.id WHERE a.id=$1 AND a.organization_id=$2 AND a.project_id=$3 AND a.resource_id=$4 AND a.execution='not_sent' AND o.organization_id=a.organization_id AND o.project_id=a.project_id AND o.model_alias=$4 FOR UPDATE OF o")
                .bind(attempt).bind(scope.organization_id).bind(scope.project_id).bind(operation_alias)
                .fetch_optional(&mut **tx).await?.ok_or(StoreError::Conflict)?;
            let pinned: Option<Uuid> = sqlx::query_scalar(
                "SELECT revision_id FROM customer_operation_tariffs WHERE operation_id=$1",
            )
            .bind(op_id)
            .fetch_optional(&mut **tx)
            .await?;
            if let Some(revision) = pinned {
                let valid: bool = sqlx::query_scalar(
                    "SELECT EXISTS( \
                         SELECT 1 FROM customer_tariff_revisions r \
                         JOIN customer_tariffs t ON t.id=r.tariff_id \
                         WHERE r.id=$1 AND t.organization_id=$2 AND t.project_id=$3 \
                           AND ( \
                               t.model_alias=$4 \
                               OR EXISTS ( \
                                   SELECT 1 FROM model_route_pools pool \
                                   WHERE pool.alias=$5 \
                                     AND pool.billing_mode='candidate_tariff' \
                                     AND EXISTS ( \
                                         SELECT 1 FROM jsonb_array_elements(pool.candidates) c \
                                         WHERE c->>'alias'=t.model_alias \
                                     ) \
                               ) \
                           ) \
                     )",
                )
                .bind(revision)
                .bind(scope.organization_id)
                .bind(scope.project_id)
                .bind(tariff_alias)
                .bind(operation_alias)
                .fetch_one(&mut **tx)
                .await?;
                if !valid {
                    return Err(StoreError::Conflict);
                }
                bind_revision(tx, attempt, revision).await?;
                return Ok((true, false));
            }
            op_id
        };
        let Some((selected, existing_revision)) =
            Self::select_retail_text_materialization_in_tx(tx, scope, tariff_alias).await?
        else {
            return Ok((false, false));
        };
        let head = selected.price_id;
        if selected.model_alias != tariff_alias {
            return Err(StoreError::Conflict);
        }
        let RetailSchedule::Text(ref result) = selected.schedule else {
            return Err(StoreError::InvalidPrice);
        };
        let revision = if let Some(revision) = existing_revision {
            revision
        } else {
            // A scoped tariff hosts immutable materializations but its legacy
            // current revision remains unchanged, including an initially null head.
            sqlx::query("INSERT INTO customer_tariffs(id,organization_id,project_id,model_alias) VALUES($1,$2,$3,$4) ON CONFLICT(organization_id,project_id,model_alias) DO NOTHING")
                .bind(Uuid::new_v4()).bind(scope.organization_id).bind(scope.project_id).bind(tariff_alias)
                .execute(&mut **tx).await?;
            let tariff:Uuid=sqlx::query_scalar("SELECT id FROM customer_tariffs WHERE organization_id=$1 AND project_id=$2 AND model_alias=$3 FOR NO KEY UPDATE")
                .bind(scope.organization_id).bind(scope.project_id).bind(tariff_alias).fetch_one(&mut **tx).await?;
            let baseline_document: Value = sqlx::query_scalar(
                "SELECT schedule FROM platform_retail_standard_revisions WHERE head_id=$1 AND id=$2",
            )
            .bind(head)
            .bind(selected.baseline_revision)
            .fetch_one(&mut **tx)
            .await?;
            let baseline: RetailSchedule =
                serde_json::from_value(baseline_document).map_err(|_| StoreError::InvalidPrice)?;
            let RetailSchedule::Text(baseline) = baseline else {
                return Err(StoreError::InvalidPrice);
            };
            let baseline_revision = materialize(
                tx,
                Materialization {
                    tariff,
                    head,
                    standard: selected.baseline_revision,
                    promotion: None,
                    currency: &selected.currency,
                    schedule: &baseline,
                    baseline: None,
                },
            )
            .await?;
            if let Some(promotion) = selected.promotion_revision {
                result.validate_discount_from(&baseline)?;
                materialize(
                    tx,
                    Materialization {
                        tariff,
                        head,
                        standard: selected.baseline_revision,
                        promotion: Some(promotion),
                        currency: &selected.currency,
                        schedule: result,
                        baseline: Some(baseline_revision),
                    },
                )
                .await?
            } else {
                baseline_revision
            }
        };
        let selected_at = selected
            .selected_at
            .parse::<i64>()
            .map_err(|_| StoreError::InvalidPrice)?;
        let bound_balance = if new_operation_id.is_some() {
            // Fresh attempt: bind tariff and balance account in one writable-CTE round-trip.
            let inserted: bool = sqlx::query_scalar(
                "WITH t_ins AS (\
                    INSERT INTO customer_attempt_tariffs(attempt_id, revision_id) \
                    VALUES ($1, $2) \
                    ON CONFLICT(attempt_id) DO NOTHING \
                    RETURNING attempt_id\
                 ), b_ins AS (\
                    INSERT INTO customer_attempt_balance_accounts(attempt_id, organization_id, project_id, account_id, currency) \
                    SELECT $1, $3, $4, c.id, c.currency \
                    FROM customer_balance_accounts c \
                    WHERE c.organization_id = $3 AND c.currency = $5 \
                      AND EXISTS (SELECT 1 FROM t_ins) \
                    ON CONFLICT(attempt_id) DO NOTHING \
                    RETURNING attempt_id\
                 ) \
                 SELECT EXISTS (SELECT 1 FROM t_ins)",
            )
            .bind(attempt)
            .bind(revision)
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(&selected.currency)
            .fetch_one(&mut **tx)
            .await?;
            if !inserted {
                let saved: Uuid = sqlx::query_scalar(
                    "SELECT revision_id FROM customer_attempt_tariffs WHERE attempt_id=$1",
                )
                .bind(attempt)
                .fetch_one(&mut **tx)
                .await?;
                if saved != revision {
                    return Err(StoreError::Conflict);
                }
                false
            } else {
                true
            }
        } else {
            bind_revision(tx, attempt, revision).await?;
            false
        };
        sqlx::query("INSERT INTO retail_text_operation_prices(operation_id,organization_id,project_id,revision_id,selected_at,promotion_scope) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(operation).bind(scope.organization_id).bind(scope.project_id).bind(revision)
            .bind(selected_at).bind(selected.promotion_scope).execute(&mut **tx).await?;
        Ok((true, bound_balance))
    }
}

async fn bind_revision(
    tx: &mut Transaction<'_, Postgres>,
    attempt: Uuid,
    revision: Uuid,
) -> Result<(), StoreError> {
    let inserted = sqlx::query(
        "INSERT INTO customer_attempt_tariffs(attempt_id,revision_id) VALUES($1,$2) ON CONFLICT(attempt_id) DO NOTHING",
    )
    .bind(attempt)
    .bind(revision)
    .execute(&mut **tx)
    .await?
    .rows_affected();
    if inserted == 1 {
        return Ok(());
    }
    let saved: Uuid =
        sqlx::query_scalar("SELECT revision_id FROM customer_attempt_tariffs WHERE attempt_id=$1")
            .bind(attempt)
            .fetch_one(&mut **tx)
            .await?;
    if saved != revision {
        return Err(StoreError::Conflict);
    }
    Ok(())
}

struct Materialization<'a> {
    tariff: Uuid,
    head: Uuid,
    standard: Uuid,
    promotion: Option<Uuid>,
    currency: &'a str,
    schedule: &'a TextRetailSchedule,
    baseline: Option<Uuid>,
}

async fn materialize(
    tx: &mut Transaction<'_, Postgres>,
    record: Materialization<'_>,
) -> Result<Uuid, StoreError> {
    let Materialization {
        tariff,
        head,
        standard,
        promotion,
        currency,
        schedule,
        baseline,
    } = record;
    let prior:Option<Uuid>=sqlx::query_scalar("SELECT revision_id FROM retail_text_materializations WHERE tariff_id=$1 AND standard_revision=$2 AND promotion_revision IS NOT DISTINCT FROM $3")
        .bind(tariff).bind(standard).bind(promotion).fetch_optional(&mut **tx).await?;
    if let Some(id) = prior {
        return Ok(id);
    }
    let rates = schedule.normalized_rates()?;
    let mut canonical = schedule.clone();
    canonical.canonicalize()?;
    let tiers =
        serde_json::to_value(canonical.context_tiers).map_err(|_| StoreError::InvalidPrice)?;
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO customer_tariff_revisions(id,tariff_id,currency,prompt_rate,completion_rate,cached_prompt_rate,minimum_charge_nanos,request_fee_nanos,reasoning_completion_rate,cache_write_prompt_rate,context_tiers,discount_baseline_revision) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)")
        .bind(id).bind(tariff).bind(currency).bind(rates.ordinary.prompt).bind(rates.ordinary.completion)
        .bind(rates.cached_prompt).bind(rates.minimum_charge_nanos).bind(rates.request_fee_nanos)
        .bind(rates.reasoning_completion).bind(rates.cache_write_prompt).bind(tiers).bind(baseline)
        .execute(&mut **tx).await?;
    sqlx::query("INSERT INTO retail_text_materializations(revision_id,tariff_id,price_id,standard_revision,promotion_revision) VALUES($1,$2,$3,$4,$5)")
        .bind(id).bind(tariff).bind(head).bind(standard).bind(promotion).execute(&mut **tx).await?;
    Ok(id)
}
