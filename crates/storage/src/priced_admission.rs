//! Atomic pre-dispatch state for a priced inference attempt.
use crate::{GatewayAdmission, GatewayReservation, Principal, Store, StoreError};
use uuid::Uuid;

impl Store {
    /// Commit every binding and the reservation with dispatch intent. A policy
    /// denial commits its evidence; an uncertain commit must never be retried
    /// as another upstream submission or treated as permission to free a hold.
    pub async fn admit_priced_gateway(
        &self,
        principal: &Principal,
        admission: GatewayAdmission,
        reservation: &GatewayReservation,
    ) -> Result<(Uuid, Uuid), StoreError> {
        self.admit_priced_gateway_with_retry(principal, admission, reservation, None)
            .await
    }

    pub async fn admit_priced_gateway_with_retry(
        &self,
        principal: &Principal,
        admission: GatewayAdmission,
        reservation: &GatewayReservation,
        retry: Option<crate::GatewayRetryAdmission>,
    ) -> Result<(Uuid, Uuid), StoreError> {
        let scope = principal.scope();
        if admission.scope.organization_id != scope.organization_id
            || admission.scope.project_id != scope.project_id
            || admission.key_id != principal.key_id()
            || admission.model != reservation.resource_id
            || admission.revision != reservation.offer_revision
        {
            return Err(StoreError::Conflict);
        }
        let attempt = admission.attempt_id;
        let is_retry_successor =
            matches!(retry, Some(crate::GatewayRetryAdmission::Successor { .. }));
        if retry.is_none()
            && admission.evaluation.is_none()
            && let Some(route) = admission.managed_route.as_ref()
            && route.pool_alias.is_none()
        {
            if admission.dispatch_provider.is_empty()
                || admission.dispatch_provider.len() > 200
                || admission.dispatch_provider.chars().any(char::is_control)
            {
                return Err(StoreError::Conflict);
            }
            let guardrails = admission.inspected_guardrails.as_ref();
            let empty_decisions: Vec<Uuid> = Vec::new();
            let usage = reservation.token_usage;
            let status: String = sqlx::query_scalar(
                "SELECT niu_admit_priced_gateway_fast(\
                    $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,\
                    $11,$12,$13,$14,$15,$16,$17,$18,$19,$20,\
                    $21,$22,$23,$24,$25,$26,$27,$28,$29,$30,$31\
                 )",
            )
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(principal.key_id())
            .bind(admission.operation_id)
            .bind(attempt)
            .bind(&admission.model)
            .bind(admission.task_id.as_deref())
            .bind(&admission.revision)
            .bind(&admission.dispatch_provider)
            .bind(admission.route_generation)
            .bind(route.vendor_id)
            .bind(route.model_alias.as_str())
            .bind(route.vendor_revision)
            .bind(route.model_revision)
            .bind(&admission.upstream_model)
            .bind(admission.api_base.as_deref())
            .bind(admission.token_bound)
            .bind(admission.token_bound_estimator.as_str())
            .bind(guardrails.is_some())
            .bind(guardrails.and_then(|s| s.workspace_revision))
            .bind(guardrails.and_then(|s| s.key_policy_revision))
            .bind(guardrails.and_then(|s| s.key_assignment_revision))
            .bind(guardrails.and_then(|s| s.input_outcome.as_deref()))
            .bind(guardrails.and_then(|s| s.input_elapsed_ms))
            .bind(guardrails.map_or(&empty_decisions, |s| &s.input_detector_decision_ids))
            .bind(reservation.price_revision_id)
            .bind(reservation.prompt_bound)
            .bind(reservation.completion_bound)
            .bind(usage.reasoning_output)
            .bind(usage.cached_input)
            .bind(usage.cache_write_input)
            .fetch_one(&self.pool)
            .await
            .map_err(|err| {
                let mapped = crate::accounting::map_gateway_admission_error(err);
                if matches!(mapped, StoreError::Unauthorized) {
                    self.hot_cache.invalidate_auth_key(principal.key_id());
                    self.hot_cache
                        .invalidate_guardrail_key(scope, principal.key_id());
                }
                mapped
            })?;
            match status.as_str() {
                "dispatched" => return Ok((admission.operation_id, attempt)),
                "guardrail_conflict" => {
                    self.hot_cache
                        .invalidate_guardrail_key(scope, principal.key_id());
                    return Err(StoreError::GuardrailAdmissionConflict);
                }
                "rate_disabled" => return Err(StoreError::KeyRequestRateDisabled),
                "rate_exceeded" => return Err(StoreError::KeyRequestRateExceeded),
                "fallback" => {}
                _ => return Err(StoreError::Conflict),
            }
        }
        let mut tx = self.begin_bounded_recording().await?;
        // Acquire shared locks in canonical order (customer_unit_configuration ->
        // organizations -> projects) in a single round-trip, verify both org and
        // workspace are active, and reuse `billing_mode`.
        let (billing_mode, org_deactivated, proj_deactivated): (String, bool, bool) = sqlx::query_as(
            "SELECT c.billing_mode, (o.deactivated_at IS NOT NULL), (p.deactivated_at IS NOT NULL) \
             FROM customer_unit_configuration c \
             JOIN organizations o ON o.id = $1 \
             JOIN projects p ON p.organization_id = $1 AND p.id = $2 \
             WHERE c.singleton \
             FOR SHARE OF c, o, p",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Conflict)?;
        if org_deactivated || proj_deactivated {
            self.hot_cache.invalidate_auth_key(principal.key_id());
            self.hot_cache
                .invalidate_guardrail_key(scope, principal.key_id());
            return Err(StoreError::Unauthorized);
        }
        Self::insert_gateway_retry_attempt(&mut tx, &admission, retry, true).await?;
        // Batch route generation, managed route, key token bound, and inspected
        // guardrail bindings into one writable-CTE round-trip.
        let managed_route = admission.managed_route.as_ref();
        let guardrails = admission.inspected_guardrails.as_ref();
        let empty_decisions: Vec<Uuid> = Vec::new();
        let managed_route_inserted: bool = sqlx::query_scalar(
            "WITH rg_ins AS (\
                INSERT INTO attempt_route_generations(attempt_id, generation) \
                SELECT $1, $2 \
                WHERE $2::bigint IS NOT NULL \
                RETURNING 1\
             ), mr_ins AS (\
                INSERT INTO managed_attempt_routes(\
                    attempt_id, vendor_id, model_alias, vendor_revision, model_revision, \
                    pool_alias, pool_revision, nonexecution_policy\
                ) \
                SELECT $1, $3, $4, $5, $6, $7, $8, \
                       CASE WHEN adapter='openrouter' AND rtrim(api_base,'/')='https://openrouter.ai/api/v1' \
                            THEN 'openrouter-text-auth-rejection-v1' \
                            ELSE 'gateway-safe-preexecution-v2' END \
                FROM vendors \
                WHERE $3::uuid IS NOT NULL AND id = $3 AND revision = $5 \
                RETURNING 1\
             ), tb_ins AS (\
                INSERT INTO key_attempt_token_bounds(attempt_id, token_bound, estimator) \
                SELECT id, $11, $12 \
                FROM attempts \
                WHERE $11::bigint IS NOT NULL \
                  AND organization_id = $9 AND project_id = $10 AND id = $1 AND dispatched_at IS NULL \
                RETURNING 1\
             ), g_ins AS (\
                INSERT INTO inspected_guardrail_bindings(\
                    organization_id, project_id, attempt_id, key_id, \
                    workspace_revision, key_policy_revision, key_assignment_revision, \
                    input_outcome, input_elapsed_ms, input_detector_decision_ids\
                ) \
                SELECT $9, $10, $1, $14, $15, $16, $17, $18, $19, $20 \
                WHERE $13::boolean \
                RETURNING 1\
             ) \
             SELECT EXISTS(SELECT 1 FROM mr_ins)",
        )
        .bind(attempt)
        .bind(admission.route_generation)
        .bind(managed_route.map(|r| r.vendor_id))
        .bind(managed_route.map(|r| r.model_alias.as_str()))
        .bind(managed_route.map(|r| r.vendor_revision))
        .bind(managed_route.map(|r| r.model_revision))
        .bind(managed_route.and_then(|r| r.pool_alias.as_deref()))
        .bind(managed_route.and_then(|r| r.pool_revision))
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(admission.token_bound)
        .bind(admission.token_bound_estimator.as_str())
        .bind(guardrails.is_some())
        .bind(principal.key_id())
        .bind(guardrails.and_then(|s| s.workspace_revision))
        .bind(guardrails.and_then(|s| s.key_policy_revision))
        .bind(guardrails.and_then(|s| s.key_assignment_revision))
        .bind(guardrails.and_then(|s| s.input_outcome.as_deref()))
        .bind(guardrails.and_then(|s| s.input_elapsed_ms))
        .bind(guardrails.map_or(&empty_decisions, |s| &s.input_detector_decision_ids))
        .fetch_one(&mut *tx)
        .await
        .map_err(crate::accounting::map_gateway_admission_error)?;
        if managed_route.is_some() && !managed_route_inserted {
            return Err(StoreError::ManagedRouteChanged);
        }
        if let Some(binding) = &admission.evaluation {
            Self::insert_evaluation_binding_in_tx(
                &mut tx,
                scope,
                principal.key_id(),
                attempt,
                binding,
            )
            .await?;
        }
        let new_operation_id = (!is_retry_successor).then_some(admission.operation_id);
        let check_pool_candidate = managed_route.is_some_and(|r| r.pool_alias.is_some());
        Self::bind_customer_tariff_prelocked_in_tx(
            &mut tx,
            scope,
            attempt,
            &admission.model,
            &billing_mode,
            new_operation_id,
            check_pool_candidate,
        )
        .await?;
        let offer_alias = admission
            .managed_route
            .as_ref()
            .map_or(admission.model.as_str(), |route| route.model_alias.as_str());
        // Verify selling-price binding and lock+bind provider offer in one round-trip.
        Self::bind_provider_offer_fast_in_tx(
            &mut tx,
            scope,
            attempt,
            offer_alias,
            &admission.upstream_model,
            admission.api_base.as_deref(),
            true,
            false,
            true,
        )
        .await?;
        // Combine published-offer check, zero-customer-on-paid-route check,
        // unsupported token-category pricing check, workspace guardrail advisory lock,
        // prepaid account presence, and prepaid tariff rates into one round-trip.
        #[derive(sqlx::FromRow)]
        struct PostBindingCheckRow {
            published_offer_matches: bool,
            zero_customer_on_paid_route: bool,
            unsupported_token_pricing: bool,
            prepaid: bool,
            prompt_rate: Option<i64>,
            completion_rate: Option<i64>,
            cached_prompt_rate: Option<i64>,
            cache_write_prompt_rate: Option<i64>,
            reasoning_completion_rate: Option<i64>,
            minimum_charge_nanos: Option<i64>,
            request_fee_nanos: Option<i64>,
            context_tiers: Option<serde_json::Value>,
        }
        let usage = reservation.token_usage;
        let check_unsupported =
            !usage.cached_input || !usage.cache_write_input || !usage.reasoning_output;
        let post: PostBindingCheckRow = sqlx::query_as(
            "WITH advisory_lock AS MATERIALIZED (\
                SELECT pg_advisory_xact_lock(\
                    hashtextextended('niu-guardrails:' || $3::text || ':' || $4::text, 0)\
                )\
             ) \
             SELECT \
                NOT EXISTS(\
                    SELECT 1 FROM attempt_route_generations b \
                    JOIN routing_registry_generations g ON g.generation = b.generation \
                    LEFT JOIN provider_attempt_offers o ON o.attempt_id = b.attempt_id \
                    WHERE b.attempt_id = $1 \
                      AND (COALESCE(g.offer_revisions, g.compiled->'offers')->$2->>'current_revision') \
                          IS DISTINCT FROM o.revision_id::text\
                ) AS published_offer_matches, \
                (EXISTS (\
                    SELECT 1 \
                    FROM customer_attempt_tariffs b \
                    JOIN customer_tariff_revisions r ON r.id = b.revision_id \
                    WHERE b.attempt_id = $1 \
                      AND r.prompt_rate = 0 \
                      AND r.completion_rate = 0 \
                      AND COALESCE(r.cached_prompt_rate, 0) = 0 \
                      AND COALESCE(r.reasoning_completion_rate, 0) = 0 \
                      AND COALESCE(r.cache_write_prompt_rate, 0) = 0 \
                      AND r.minimum_charge_nanos = 0 \
                      AND r.request_fee_nanos = 0 \
                      AND NOT EXISTS (\
                          SELECT 1 FROM jsonb_array_elements(r.context_tiers) tier \
                          WHERE (tier->>'prompt_rate')::bigint > 0 \
                             OR (tier->>'completion_rate')::bigint > 0 \
                             OR COALESCE((tier->>'cached_prompt_rate')::bigint, 0) > 0 \
                             OR COALESCE((tier->>'cache_write_prompt_rate')::bigint, 0) > 0 \
                             OR COALESCE((tier->>'reasoning_completion_rate')::bigint, 0) > 0\
                      )\
                ) AND (\
                    EXISTS (\
                        SELECT 1 FROM price_revisions p \
                        WHERE p.id = $5 \
                          AND (p.cash_prompt_rate > 1 OR p.cash_completion_rate > 1 \
                               OR p.api_prompt_rate > 1 OR p.api_completion_rate > 1)\
                    ) OR EXISTS (\
                        SELECT 1 FROM provider_attempt_offers po \
                        JOIN provider_offer_revisions pr ON pr.id = po.revision_id \
                        WHERE po.attempt_id = $1 \
                          AND pr.rate_kind = 'text' \
                          AND (pr.purchase_request_fee_nanos > 0 OR pr.prompt_rate > 1 OR pr.completion_rate > 1 \
                               OR COALESCE(pr.cached_prompt_rate, 0) > 1 \
                               OR COALESCE(pr.reasoning_completion_rate, 0) > 1 \
                               OR COALESCE(pr.cache_write_prompt_rate, 0) > 1)\
                    )\
                )) AS zero_customer_on_paid_route, \
                ($6::boolean AND EXISTS (\
                    SELECT 1 FROM (\
                        SELECT r.reasoning_completion_rate, r.cached_prompt_rate, r.cache_write_prompt_rate, r.context_tiers \
                        FROM customer_attempt_tariffs b \
                        JOIN customer_tariff_revisions r ON r.id = b.revision_id \
                        WHERE b.attempt_id = $1 \
                        UNION ALL \
                        SELECT r.reasoning_completion_rate, r.cached_prompt_rate, r.cache_write_prompt_rate, r.context_tiers \
                        FROM provider_attempt_offers b \
                        JOIN provider_offer_revisions r ON r.id = b.revision_id \
                        WHERE b.attempt_id = $1 AND r.rate_kind = 'text'\
                    ) rates \
                    WHERE (NOT $8 AND reasoning_completion_rate IS NOT NULL) \
                       OR (NOT $9 AND cached_prompt_rate IS NOT NULL) \
                       OR (NOT $10 AND cache_write_prompt_rate IS NOT NULL) \
                       OR EXISTS (\
                           SELECT 1 FROM jsonb_array_elements(context_tiers) tier \
                           WHERE (tier->>'minimum_input_tokens')::bigint <= $7 \
                             AND ((NOT $8 AND tier->>'reasoning_completion_rate' IS NOT NULL) \
                               OR (NOT $9 AND tier->>'cached_prompt_rate' IS NOT NULL) \
                               OR (NOT $10 AND tier->>'cache_write_prompt_rate' IS NOT NULL))\
                       )\
                )) AS unsupported_token_pricing, \
                EXISTS(SELECT 1 FROM customer_balance_accounts WHERE organization_id = $3) AS prepaid, \
                pr.prompt_rate, \
                pr.completion_rate, \
                pr.cached_prompt_rate, \
                pr.cache_write_prompt_rate, \
                pr.reasoning_completion_rate, \
                pr.minimum_charge_nanos, \
                pr.request_fee_nanos, \
                pr.context_tiers \
             FROM advisory_lock \
             LEFT JOIN LATERAL (\
                SELECT r.prompt_rate, r.completion_rate, r.cached_prompt_rate, \
                       r.cache_write_prompt_rate, r.reasoning_completion_rate, \
                       r.minimum_charge_nanos, r.request_fee_nanos, r.context_tiers \
                FROM customer_attempt_tariffs b \
                JOIN customer_tariff_revisions r ON r.id = b.revision_id \
                JOIN customer_attempt_balance_accounts a \
                  ON a.attempt_id = b.attempt_id AND a.currency = r.currency \
                WHERE b.attempt_id = $1 AND a.organization_id = $3 AND a.project_id = $4 \
                LIMIT 1\
             ) pr ON true",
        )
        .bind(attempt)
        .bind(offer_alias)
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(reservation.price_revision_id)
        .bind(check_unsupported)
        .bind(reservation.prompt_bound)
        .bind(usage.reasoning_output)
        .bind(usage.cached_input)
        .bind(usage.cache_write_input)
        .fetch_one(&mut *tx)
        .await?;
        if !post.published_offer_matches {
            return Err(StoreError::ManagedRouteChanged);
        }
        if post.zero_customer_on_paid_route {
            return Err(StoreError::ProcurementUnavailable);
        }
        if post.unsupported_token_pricing {
            return Err(StoreError::UnsupportedTokenPricing);
        }
        let prepaid_rates = match (
            post.prompt_rate,
            post.completion_rate,
            post.minimum_charge_nanos,
            post.request_fee_nanos,
            post.context_tiers,
        ) {
            (Some(p), Some(c), Some(min), Some(fee), Some(tiers)) => Some((
                p,
                c,
                post.cached_prompt_rate,
                post.cache_write_prompt_rate,
                post.reasoning_completion_rate,
                min,
                fee,
                tiers,
            )),
            _ => None,
        };
        let dispatched = match Self::reserve_and_dispatch_gateway_prelocked_in_tx(
            &mut tx,
            principal,
            attempt,
            reservation,
            &billing_mode,
            post.prepaid,
            prepaid_rates,
        )
        .await
        {
            Ok(dispatched) => dispatched,
            Err(
                err @ (StoreError::KeyRequestRateDisabled | StoreError::KeyRequestRateExceeded),
            ) => {
                let _ = crate::commit_tx(tx).await;
                return Err(err);
            }
            Err(err) => {
                if matches!(err, StoreError::Unauthorized) {
                    self.hot_cache.invalidate_auth_key(principal.key_id());
                    self.hot_cache
                        .invalidate_guardrail_key(scope, principal.key_id());
                }
                return Err(err);
            }
        };
        crate::commit_tx(tx).await?;
        if dispatched {
            Ok((admission.operation_id, attempt))
        } else {
            self.hot_cache
                .invalidate_guardrail_key(scope, principal.key_id());
            // False is returned only after the audited Guardrail denial.
            Err(StoreError::GuardrailAdmissionConflict)
        }
    }
}
