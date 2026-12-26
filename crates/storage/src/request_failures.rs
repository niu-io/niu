use crate::{Store, StoreError, TenantScope};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Gateway classifications only: no upstream messages, URLs or response bodies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestFailureKind {
    UpstreamHttpError,
    UpstreamRegionUnavailable,
    UpstreamAccountRestricted,
    UpstreamTimeout,
    UpstreamConnectionError,
    UpstreamTransportError,
    UpstreamInvalidResponse,
    ResponseStreamCancelled,
}

impl RequestFailureKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UpstreamHttpError => "upstream_http_error",
            Self::UpstreamRegionUnavailable => "upstream_region_unavailable",
            Self::UpstreamAccountRestricted => "upstream_account_restricted",
            Self::UpstreamTimeout => "upstream_timeout",
            Self::UpstreamConnectionError => "upstream_connection_error",
            Self::UpstreamTransportError => "upstream_transport_error",
            Self::UpstreamInvalidResponse => "upstream_invalid_response",
            Self::ResponseStreamCancelled => "response_stream_cancelled",
        }
    }
}

/// Observed transport phase, not a claim that the upstream did not execute.
/// Missing historical observations remain unknown and must not be inferred.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestTransportPhase {
    Connection,
    Request,
}
impl RequestTransportPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connection => "connection",
            Self::Request => "request",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestFailure {
    pub kind: RequestFailureKind,
    pub upstream_http_status: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport_phase: Option<RequestTransportPhase>,
}

impl RequestFailure {
    /// Transport evidence for an immediate refusal. A proxy 5xx or an idle
    /// timeout can follow execution, even if the client saw no response bytes.
    pub fn permits_successor(self) -> bool {
        use RequestFailureKind::*;
        match self.kind {
            UpstreamHttpError => matches!(self.upstream_http_status, Some(401 | 403 | 404 | 429)),
            UpstreamConnectionError | UpstreamAccountRestricted => true,
            UpstreamTimeout => self.transport_phase == Some(RequestTransportPhase::Connection),
            _ => false,
        }
    }

    fn confirms_nonexecution(self) -> bool {
        self.permits_successor()
            || self.kind == RequestFailureKind::UpstreamRegionUnavailable
            || (self.kind == RequestFailureKind::UpstreamHttpError
                && matches!(
                    self.upstream_http_status,
                    Some(400 | 402 | 405 | 413 | 422 | 451)
                ))
    }
}

impl Store {
    /// Renew only on observed upstream activity. The row lock orders renewals
    /// with recovery and completion without changing the immutable attempt.
    pub async fn record_stream_activity(
        &self,
        scope: TenantScope,
        attempt: Uuid,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO text_stream_activity(attempt_id, last_seen)
             SELECT a.id, clock_timestamp() FROM attempts a
             WHERE a.id=$1 AND a.organization_id=$2 AND a.project_id=$3
               AND a.execution='may_have_executed' AND a.completed_at IS NULL
               AND NOT EXISTS (SELECT FROM request_failures f WHERE f.attempt_id=a.id)
             FOR UPDATE OF a
             ON CONFLICT (attempt_id) DO UPDATE SET last_seen=EXCLUDED.last_seen",
        )
        .bind(attempt)
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// First immutable observation for this scoped, dispatched attempt. Identical
    /// retries are idempotent; conflicting classifications cannot overwrite it.
    /// Deterministic non-executing upstream rejections (HTTP 400/401/402/403/404/
    /// 405/413/422/429, region/account 403 restrictions, and pre-request
    /// connection/DNS/TLS errors or connection-phase timeouts) confirm nonexecution
    /// and immediately release reservations across all text Providers. Client stream
    /// cancellations without provider-reported usage also release reservations
    /// immediately while keeping execution truthful. Async media retains uncertainty.
    pub async fn save_request_failure(
        &self,
        scope: TenantScope,
        attempt: Uuid,
        failure: RequestFailure,
    ) -> Result<(), StoreError> {
        use RequestFailureKind::*;
        let valid = match failure.kind {
            UpstreamRegionUnavailable => {
                matches!(failure.upstream_http_status, Some(403 | 451))
            }
            UpstreamAccountRestricted => failure.upstream_http_status == Some(403),
            UpstreamHttpError => failure.upstream_http_status.is_some_and(|status| {
                (100..=599).contains(&status) && !(200..=299).contains(&status)
            }),
            _ => failure.upstream_http_status.is_none(),
        };
        let valid_phase = match failure.kind {
            UpstreamTimeout => true,
            UpstreamConnectionError => failure
                .transport_phase
                .is_none_or(|phase| phase == RequestTransportPhase::Connection),
            _ => failure.transport_phase.is_none(),
        };
        if !valid || !valid_phase {
            return Err(StoreError::InvalidObservation);
        }
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT id FROM attempts WHERE id=$1 AND organization_id=$2 AND project_id=$3 AND dispatched_at IS NOT NULL FOR UPDATE")
            .bind(attempt).bind(scope.organization_id).bind(scope.project_id)
            .fetch_optional(&mut *tx).await?.ok_or(StoreError::Conflict)?;
        let result = sqlx::query(
            "INSERT INTO request_failures (attempt_id,kind,upstream_http_status,transport_phase) \
             SELECT a.id,$4,$5,$6 FROM attempts a \
             WHERE a.id=$1 AND a.organization_id=$2 AND a.project_id=$3 \
             AND a.dispatched_at IS NOT NULL \
             ON CONFLICT (attempt_id) DO UPDATE SET attempt_id=EXCLUDED.attempt_id \
             WHERE request_failures.kind=EXCLUDED.kind \
             AND request_failures.upstream_http_status IS NOT DISTINCT FROM EXCLUDED.upstream_http_status \
             AND request_failures.transport_phase IS NOT DISTINCT FROM EXCLUDED.transport_phase",
        )
        .bind(attempt)
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(failure.kind.as_str())
        .bind(failure.upstream_http_status.map(|status| status as i16))
        .bind(failure.transport_phase.map(RequestTransportPhase::as_str))
        .execute(&mut *tx)
        .await?;
        if result.rows_affected() != 1 {
            return Err(StoreError::Conflict);
        }
        let confirmed = if failure.confirms_nonexecution() {
            sqlx::query(
                "UPDATE attempts a \
                 SET execution='confirmed_not_executed',completed_at=COALESCE(completed_at,clock_timestamp()) \
                 WHERE a.id=$1 AND a.organization_id=$2 AND a.project_id=$3 \
                   AND a.execution='may_have_executed' AND a.usage_confidence='unknown' \
                   AND NOT EXISTS(SELECT 1 FROM media_recovery_routes m WHERE m.attempt_id=a.id) \
                   AND NOT EXISTS(SELECT 1 FROM customer_media_attempt_pricing mp WHERE mp.attempt_id=a.id) \
                   AND NOT EXISTS(SELECT 1 FROM customer_unit_media_attempt_tariffs um WHERE um.attempt_id=a.id)",
            )
            .bind(attempt)
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .execute(&mut *tx)
            .await?
            .rows_affected()
                == 1
        } else {
            false
        };
        let cancelled_releasable = if !confirmed && failure.kind == ResponseStreamCancelled {
            sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS( \
                     SELECT 1 FROM attempts a \
                     WHERE a.id=$1 AND a.organization_id=$2 AND a.project_id=$3 \
                       AND a.execution='may_have_executed' AND a.usage_confidence='unknown' \
                       AND a.completed_at IS NULL \
                       AND NOT EXISTS(SELECT 1 FROM media_recovery_routes m WHERE m.attempt_id=a.id) \
                       AND NOT EXISTS(SELECT 1 FROM customer_media_attempt_pricing mp WHERE mp.attempt_id=a.id) \
                       AND NOT EXISTS(SELECT 1 FROM customer_unit_media_attempt_tariffs um WHERE um.attempt_id=a.id) \
                 )",
            )
            .bind(attempt)
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .fetch_one(&mut *tx)
            .await?
        } else {
            false
        };
        if confirmed {
            // Commit the new safe-failure observation and cooldown together.
            // Replayed classifications and uncertain attempts never reach this branch.
            sqlx::query("SELECT niu_record_vendor_safe_failure($1)")
                .bind(attempt)
                .execute(&mut *tx)
                .await?;
        }
        // Operational evidence commits with the classification. This neither
        // authorizes a retry nor changes execution, settlement or route policy.
        sqlx::query("SELECT niu_record_connection_incident($1)")
            .bind(attempt)
            .execute(&mut *tx)
            .await?;
        crate::commit_tx(tx).await?;
        if confirmed || cancelled_releasable {
            // Independent transactions keep customer and procurement recovery
            // from starving each other. Durable nonexecution / cancellation also
            // lets the background worker finish releases after a crash or fault.
            let customer: Result<(), StoreError> = async {
                let held: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM customer_balance_reservations WHERE attempt_id=$1 AND released_at IS NULL) \
                     OR EXISTS(SELECT 1 FROM customer_unit_reservations r WHERE r.attempt_id=$1 AND NOT EXISTS(SELECT 1 FROM customer_unit_resolutions c WHERE c.attempt_id=r.attempt_id))",
                )
                .bind(attempt)
                .fetch_one(&self.pool)
                .await?;
                if held {
                    match self.release_nonexecuted_customer_balance(scope, attempt).await {
                        Ok(()) => {}
                        Err(StoreError::Unresolved) if cancelled_releasable && !confirmed => {}
                        Err(err) => return Err(err),
                    }
                }
                Ok(())
            }.await;
            let procurement: Result<(), StoreError> = async {
                let held: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM cost_reservations WHERE attempt_id=$1 AND state='held')")
                    .bind(attempt).fetch_one(&self.pool).await?;
                if held {
                    match self.release_nonexecuted_cost(scope, attempt).await {
                        Ok(()) => {}
                        Err(StoreError::Unresolved) if cancelled_releasable && !confirmed => {}
                        Err(err) => return Err(err),
                    }
                }
                Ok(())
            }.await;
            customer.and(procurement)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod execution_evidence {
    use super::*;

    #[test]
    fn a_gateway_error_never_proves_nonexecution() {
        for status in 500..=599 {
            let failure = RequestFailure {
                kind: RequestFailureKind::UpstreamHttpError,
                upstream_http_status: Some(status),
                transport_phase: None,
            };
            assert!(!failure.permits_successor());
            assert!(!failure.confirms_nonexecution());
        }
    }

    #[test]
    fn only_connection_phase_timeouts_can_start_a_successor() {
        for phase in [
            None,
            Some(RequestTransportPhase::Request),
            Some(RequestTransportPhase::Connection),
        ] {
            let failure = RequestFailure {
                kind: RequestFailureKind::UpstreamTimeout,
                upstream_http_status: None,
                transport_phase: phase,
            };
            assert_eq!(
                failure.permits_successor(),
                phase == Some(RequestTransportPhase::Connection)
            );
        }
    }
}
