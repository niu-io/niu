//! Bounded attempt-chain admission. This never authorizes uncertain resubmission.
use crate::{GatewayAdmission, Principal, Store, StoreError};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum GatewayRetryProtocol {
    Chat,
    Responses,
    Messages,
    GenerateContent,
}
impl GatewayRetryProtocol {
    fn revision(self) -> &'static str {
        match self {
            Self::Chat => "gateway-chat-failover-v2",
            Self::Responses => "gateway-responses-failover-v2",
            Self::Messages => "gateway-messages-failover-v2",
            Self::GenerateContent => "gateway-content-failover-v2",
        }
    }
}

#[derive(Clone, Copy)]
pub enum GatewayRetryAdmission {
    /// The gateway qualified the first route as a canonical OpenRouter protocol.
    First {
        protocol: GatewayRetryProtocol,
        /// Original monotonic request deadline, including all preparation waits.
        deadline: std::time::Instant,
    },
    Successor {
        protocol: GatewayRetryProtocol,
        predecessor_id: Uuid,
    },
}

impl Store {
    pub(crate) async fn insert_gateway_retry_attempt(
        tx: &mut Transaction<'_, Postgres>,
        principal: &Principal,
        admission: &GatewayAdmission,
        retry: Option<GatewayRetryAdmission>,
        set_api_key: bool,
    ) -> Result<(), StoreError> {
        let scope = admission.scope;
        let principal_key_opt = principal.api_key_id();
        let session_operator_id = principal.session_auth().and_then(|s| s.operator_id);
        let session_id = principal.session_auth().and_then(|s| s.session_id);
        if let Some(GatewayRetryAdmission::Successor {
            predecessor_id,
            protocol,
        }) = retry
        {
            let route = admission
                .managed_route
                .as_ref()
                .ok_or(StoreError::Conflict)?;
            // Serializing on the parent operation prevents competing successors.
            // Scope/model/task/key (or session) identities and the original deadline persist.
            sqlx::query("SELECT o.id FROM operations o JOIN gateway_retry_policies p ON p.operation_id=o.id WHERE o.id=$1 AND o.organization_id=$2 AND o.project_id=$3 AND o.model_alias=$4 AND o.task_id IS NOT DISTINCT FROM $5 AND p.key_id IS NOT DISTINCT FROM $6 AND p.session_operator_id IS NOT DISTINCT FROM $8 AND p.session_id IS NOT DISTINCT FROM $9 AND p.policy_revision=$7 AND p.deadline>clock_timestamp() FOR UPDATE OF o")
                .bind(admission.operation_id).bind(scope.organization_id).bind(scope.project_id)
                .bind(&admission.model).bind(&admission.task_id).bind(principal_key_opt).bind(protocol.revision())
                .bind(session_operator_id).bind(session_id)
                .fetch_optional(&mut **tx).await?.ok_or(StoreError::Conflict)?;
            let eligible: bool = sqlx::query_scalar(include_str!("gateway_retry_eligible.sql"))
                .bind(predecessor_id)
                .bind(admission.operation_id)
                .bind(route.vendor_id)
                .bind(&route.pool_alias)
                .bind(&route.model_alias)
                .fetch_one(&mut **tx)
                .await?;
            if !eligible {
                return Err(StoreError::Conflict);
            }
            if admission.dispatch_provider.is_empty()
                || admission.dispatch_provider.len() > 200
                || admission.dispatch_provider.chars().any(char::is_control)
            {
                return Err(StoreError::Conflict);
            }
            let session_actor = principal.session_auth().map(|s| s.actor_label.as_str());
            sqlx::query(
                "INSERT INTO attempts(id,organization_id,project_id,operation_id,resource_id,offer_revision,dispatch_provider,api_key_id,session_operator_id,session_id,session_actor) \
                 VALUES($1,$2,$3,$4,$5,$6,$7,(SELECT k.id FROM api_keys k WHERE k.organization_id=$2 AND k.project_id=$3 AND k.id=$8),$9,$10,$11)",
            )
            .bind(admission.attempt_id)
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(admission.operation_id)
            .bind(&admission.model)
            .bind(&admission.revision)
            .bind(&admission.dispatch_provider)
            .bind(set_api_key.then_some(principal_key_opt).flatten())
            .bind(session_operator_id)
            .bind(session_id)
            .bind(session_actor)
            .execute(&mut **tx)
            .await?;
            sqlx::query("INSERT INTO gateway_retry_attempts(attempt_id,operation_id,ordinal,predecessor_id) VALUES($1,$2,2,$3)")
                .bind(admission.attempt_id).bind(admission.operation_id).bind(predecessor_id)
                .execute(&mut **tx).await?;
        } else {
            Self::insert_gateway_attempt_with_dispatch_metadata(
                &mut **tx,
                scope,
                admission.operation_id,
                admission.attempt_id,
                &admission.model,
                admission.task_id.as_deref(),
                &admission.revision,
                Some(&admission.dispatch_provider),
                set_api_key.then_some(principal_key_opt).flatten(),
            )
            .await?;
            if let Some(GatewayRetryAdmission::First { deadline, protocol }) = retry {
                // Preparation and pool waits consume the original request budget.
                // Never start a fresh duration when durable admission finally begins.
                let remaining_ms = deadline
                    .saturating_duration_since(std::time::Instant::now())
                    .as_millis()
                    .min(86_400_000) as i64;
                if remaining_ms == 0 {
                    return Err(StoreError::GatewayRequestDeadlineExceeded);
                }
                let route = admission.managed_route.as_ref();
                let has_retry_alternative = match route {
                    Some(route) if route.pool_alias.is_some() => true,
                    Some(route) => {
                        Self::has_pooled_sibling_vendor_in_tx(
                            tx,
                            &route.model_alias,
                            route.vendor_id,
                        )
                        .await?
                    }
                    None => false,
                };
                if !has_retry_alternative {
                    return Err(StoreError::Conflict);
                }
                sqlx::query("INSERT INTO gateway_retry_policies(operation_id,key_id,session_operator_id,session_id,policy_revision,maximum_attempts,deadline) VALUES($1,$2,$5,$6,$4,2,clock_timestamp()+$3::bigint*interval '1 millisecond')")
                    .bind(admission.operation_id).bind(principal_key_opt).bind(remaining_ms).bind(protocol.revision())
                    .bind(session_operator_id).bind(session_id)
                    .execute(&mut **tx).await?;
                sqlx::query("INSERT INTO gateway_retry_attempts(attempt_id,operation_id,ordinal) VALUES($1,$2,1)")
                    .bind(admission.attempt_id).bind(admission.operation_id).execute(&mut **tx).await?;
            }
        }
        Ok(())
    }
}
