//! Sanitized operational evidence. Caller authorization remains mandatory.
use crate::workspace_events::EVENT_AUTHORITY;
use crate::{Store, StoreError, TenantScope};
use serde_json::{Map, Value, json};
use uuid::Uuid;

/// One row per incident/workspace bridge. The notification object is derived
/// from the current lifecycle event, enabled incident subscriptions, current
/// delegation and durable delivery rows. A missing receiver is never reported
/// as a sent notification.
const INCIDENT_NOTIFICATION_SQL: &str = "\
SELECT jsonb_build_object(
    'incident_id',b.incident_id,
    'state',CASE
        WHEN receivers.configured=0 THEN 'not_configured'
        WHEN receivers.authorized=0 THEN 'authority_inactive'
        WHEN lifecycle.sequence IS NULL THEN 'queued'
        WHEN delivery.sending>0 THEN 'sending'
        WHEN delivery.pending>0 THEN 'queued'
        WHEN delivery.delivered>0 AND delivery.failed+delivery.cancelled>0 THEN 'partial'
        WHEN delivery.delivered>0 THEN 'delivered'
        WHEN delivery.failed+delivery.cancelled>0 THEN 'failed'
        ELSE 'queued' END,
    'event',lifecycle.event,
    'subscribers',receivers.configured,
    'authorized',receivers.authorized,
    'delivered',delivery.delivered,
    'failed',delivery.failed,
    'cancelled',delivery.cancelled,
    'queued',delivery.pending,
    'sending',delivery.sending,
    'last_attempt_at',delivery.last_attempt_at)
FROM incident_workspace_events b
JOIN connection_incidents i ON i.id=b.incident_id
CROSS JOIN LATERAL (
    SELECT CASE WHEN i.resolved_at IS NULL THEN 'opened' ELSE 'resolved' END AS event,
        CASE WHEN i.resolved_at IS NULL THEN b.opened_sequence ELSE b.resolved_sequence END AS sequence,
        CASE WHEN i.resolved_at IS NULL THEN 'incident.opened' ELSE 'incident.resolved' END AS event_type
) lifecycle
CROSS JOIN LATERAL (
    SELECT count(*) AS configured,
        count(*) FILTER (WHERE {AUTHORITY}) AS authorized
    FROM workspace_event_subscriptions s
    WHERE s.organization_id=b.organization_id AND s.project_id=b.project_id
        AND s.configuration->>'enabled'='true'
        AND (s.configuration->'event_types') ? lifecycle.event_type
) receivers
CROSS JOIN LATERAL (
    SELECT count(*) FILTER (WHERE d.state='delivered') AS delivered,
        count(*) FILTER (WHERE d.state='failed') AS failed,
        count(*) FILTER (WHERE d.state='cancelled') AS cancelled,
        count(*) FILTER (WHERE d.state='pending') AS pending,
        count(*) FILTER (WHERE d.state='sending') AS sending,
        max(d.updated_at) AS last_attempt_at
    FROM workspace_event_deliveries d
    JOIN workspace_event_subscriptions s ON s.id=d.subscription_id
    WHERE s.organization_id=b.organization_id AND s.project_id=b.project_id
        AND s.revision=d.subscription_revision
        AND d.event_sequence=lifecycle.sequence
        AND s.configuration->>'enabled'='true'
        AND (s.configuration->'event_types') ? lifecycle.event_type
) delivery
";

fn integer(notification: &Value, key: &str) -> i64 {
    notification[key].as_i64().unwrap_or(0)
}

fn state(notification: &Value) -> &str {
    notification["state"].as_str().unwrap_or("queued")
}

/// Aggregate states for a workspace-facing summary. The summary never turns a
/// missing receiver or a failed delivery into an acknowledgement.
fn workspace_summary(rows: &[Value]) -> Value {
    let mut summary = Map::new();
    let mut configured = 0_i64;
    let mut authorized = 0_i64;
    let mut delivered = 0_i64;
    let mut failed = 0_i64;
    let mut cancelled = 0_i64;
    let mut queued = 0_i64;
    let mut sending = 0_i64;
    let mut not_configured = 0_i64;
    let mut authority_inactive = 0_i64;
    for row in rows {
        configured += integer(row, "subscribers");
        authorized += integer(row, "authorized");
        delivered += integer(row, "delivered");
        failed += integer(row, "failed");
        cancelled += integer(row, "cancelled");
        queued += integer(row, "queued");
        sending += integer(row, "sending");
        match state(row) {
            "not_configured" => not_configured += 1,
            "authority_inactive" => authority_inactive += 1,
            _ => {}
        }
    }
    let overall = if rows.is_empty() {
        "none"
    } else if not_configured == rows.len() as i64 {
        "not_configured"
    } else if not_configured + authority_inactive == rows.len() as i64 {
        "authority_inactive"
    } else if rows
        .iter()
        .any(|row| matches!(state(row), "failed" | "partial"))
    {
        "failed"
    } else if rows.iter().any(|row| state(row) == "sending") {
        "sending"
    } else if rows.iter().any(|row| state(row) == "queued") {
        "queued"
    } else if rows.iter().all(|row| state(row) == "delivered") {
        "delivered"
    } else {
        "queued"
    };
    summary.insert("state".into(), json!(overall));
    summary.insert("incidents".into(), json!(rows.len()));
    summary.insert("subscribers".into(), json!(configured));
    summary.insert("authorized".into(), json!(authorized));
    summary.insert("delivered".into(), json!(delivered));
    summary.insert("failed".into(), json!(failed));
    summary.insert("cancelled".into(), json!(cancelled));
    summary.insert("queued".into(), json!(queued));
    summary.insert("sending".into(), json!(sending));
    summary.insert("not_configured".into(), json!(not_configured));
    summary.insert("authority_inactive".into(), json!(authority_inactive));
    Value::Object(summary)
}

fn platform_summary(rows: &[Value]) -> Value {
    let mut summary = Map::new();
    let mut delivered = 0_i64;
    let mut failed = 0_i64;
    let mut cancelled = 0_i64;
    let mut queued = 0_i64;
    let mut sending = 0_i64;
    let mut not_configured = 0_i64;
    let mut authority_inactive = 0_i64;
    for row in rows {
        delivered += integer(row, "delivered");
        failed += integer(row, "failed");
        cancelled += integer(row, "cancelled");
        queued += integer(row, "queued");
        sending += integer(row, "sending");
        match state(row) {
            "not_configured" => not_configured += 1,
            "authority_inactive" => authority_inactive += 1,
            _ => {}
        }
    }
    let overall = if rows.is_empty() {
        "no_recipients"
    } else if rows.iter().all(|row| state(row) == "delivered") {
        "delivered"
    } else if not_configured > 0 || authority_inactive > 0 {
        "incomplete"
    } else if rows
        .iter()
        .any(|row| matches!(state(row), "failed" | "partial"))
    {
        "failed"
    } else if rows.iter().any(|row| state(row) == "sending") {
        "sending"
    } else {
        "queued"
    };
    summary.insert("state".into(), json!(overall));
    summary.insert("workspaces".into(), json!(rows.len()));
    summary.insert("delivered".into(), json!(delivered));
    summary.insert("failed".into(), json!(failed));
    summary.insert("cancelled".into(), json!(cancelled));
    summary.insert("queued".into(), json!(queued));
    summary.insert("sending".into(), json!(sending));
    summary.insert("not_configured".into(), json!(not_configured));
    summary.insert("authority_inactive".into(), json!(authority_inactive));
    Value::Object(summary)
}

impl Store {
    /// Only incidents with a recorded observation in this exact workspace.
    /// No connection, other tenant, request content or commercial fields leave storage.
    pub async fn workspace_active_incidents(
        &self,
        scope: TenantScope,
    ) -> Result<Value, StoreError> {
        self.workspace_active_incidents_page(scope, None).await
    }

    pub async fn workspace_active_incidents_page(
        &self,
        scope: TenantScope,
        after: Option<(&str, bool)>,
    ) -> Result<Value, StoreError> {
        // AA1 .87 / X1 .80 / AG1 257 / AI1 .99: Only surface an active incident to a workspace
        // if (1) it belongs to the credential's current effective revision (never a
        // retired key) and (2) at least one user operation in this workspace observed
        // by this incident did NOT complete transparently via automatic failover.
        // Emit the workspace-local opaque incident_workspace_events.reference (never
        // the sequential platform incident number) so affected-request links resolve
        // strictly inside TenantScope.
        type WorkspaceIncidentRow = (String, bool, i64, Vec<String>, String, Option<String>);
        let models: Vec<WorkspaceIncidentRow> = sqlx::query_as(
            "SELECT \
                affected.model_alias, \
                affected.owner_funded, \
                affected.incomplete_operations, \
                affected.incident_references, \
                to_char(affected.max_created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS last_observed_at, \
                ( \
                    SELECT to_char(MAX(succ_a.created_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') \
                    FROM attempts succ_a \
                    JOIN operations succ_o ON succ_o.id = succ_a.operation_id \
                    WHERE succ_a.organization_id = $1 \
                      AND succ_a.project_id = $2 \
                      AND succ_a.execution = 'confirmed_completed' \
                      AND succ_a.created_at > affected.max_created_at \
                      AND ( \
                          succ_o.model_alias = affected.model_alias \
                          OR EXISTS ( \
                              SELECT 1 FROM managed_attempt_routes mar2 \
                              JOIN vendor_models vm2 ON vm2.alias = mar2.model_alias \
                              JOIN vendors v2 ON v2.id = vm2.vendor_id \
                              WHERE mar2.attempt_id = succ_a.id \
                                AND COALESCE(niu_public_model_id(v2.api_base, vm2.upstream_model), vm2.canonical_model_id, vm2.alias) = affected.model_alias \
                          ) \
                      ) \
                ) AS latest_success_after_at \
             FROM (\
                SELECT \
                    COALESCE(\
                        CASE WHEN NOT EXISTS(SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id=v.id) \
                             THEN COALESCE(niu_public_model_id(v.api_base, vm.upstream_model), vm.canonical_model_id, \
                                  (SELECT mrp.alias FROM model_route_pools mrp WHERE mrp.provider_managed \
                                   AND mrp.candidates @> jsonb_build_array(jsonb_build_object('alias', i.model_alias)) LIMIT 1)) \
                        END, \
                        i.model_alias\
                    ) AS model_alias, \
                    EXISTS(SELECT 1 FROM personal_vendor_ownership p WHERE p.vendor_id=i.vendor_id AND p.organization_id=a.organization_id) AS owner_funded, \
                    COUNT(DISTINCT a.operation_id) AS incomplete_operations, \
                    ARRAY_AGG(DISTINCT iwe.reference ORDER BY iwe.reference) AS incident_references, \
                    MAX(a.created_at) AS max_created_at \
                FROM connection_incidents i \
                JOIN incident_workspace_events iwe \
                  ON iwe.incident_id = i.id AND iwe.organization_id = $1 AND iwe.project_id = $2 \
                JOIN vendors v ON v.id = i.vendor_id \
                LEFT JOIN vendor_models vm ON vm.alias = i.model_alias \
                JOIN connection_incident_observations o ON o.incident_id=i.id \
                JOIN attempts a ON a.id=o.attempt_id \
                WHERE i.resolved_at IS NULL \
                  AND (i.credential_version IS NULL OR i.credential_version = v.credential_effective_revision) \
                  AND a.organization_id=$1 AND a.project_id=$2 \
                  AND NOT EXISTS ( \
                      SELECT 1 FROM attempts succ \
                      WHERE succ.operation_id = a.operation_id \
                        AND succ.execution = 'confirmed_completed' \
                  ) \
                GROUP BY 1, 2 \
             ) affected \
             WHERE $3::text IS NULL OR (affected.model_alias,affected.owner_funded)>($3,$4::boolean) \
             ORDER BY affected.model_alias,affected.owner_funded LIMIT 51",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(after.map(|key| key.0))
        .bind(after.map(|key| key.1))
        .fetch_all(&self.pool)
        .await?;
        let more = models.len() > 50;
        let notifications = self.workspace_incident_notifications(scope).await?;
        Ok(
            json!({
                "data": models.into_iter().take(50).map(|(model, owner_funded, incomplete_operations, incident_references, last_observed_at, latest_success_after_at)| {
                    let incident_reference = incident_references.join(",");
                    json!({
                        "model": model,
                        "owner_funded": owner_funded,
                        "incomplete_operations": incomplete_operations,
                        "incident_reference": incident_reference,
                        "incident_references": incident_references,
                        "last_observed_at": last_observed_at,
                        "latest_success_after_at": latest_success_after_at,
                    })
                }).collect::<Vec<_>>(),
                "more": more,
                "notifications": notifications,
            }),
        )
    }

    /// Workspace-facing notification state for currently active incidents that
    /// actually left at least one user operation incomplete in this workspace.
    pub async fn workspace_incident_notifications(
        &self,
        scope: TenantScope,
    ) -> Result<Value, StoreError> {
        let sql = format!(
            "{INCIDENT_NOTIFICATION_SQL} \
             JOIN vendors v ON v.id = i.vendor_id \
             WHERE b.organization_id=$1 AND b.project_id=$2 \
               AND i.resolved_at IS NULL \
               AND (i.credential_version IS NULL OR i.credential_version = v.credential_effective_revision) \
               AND EXISTS ( \
                   SELECT 1 FROM connection_incident_observations obs \
                   JOIN attempts a ON a.id = obs.attempt_id \
                   WHERE obs.incident_id = i.id \
                     AND a.organization_id = $1 AND a.project_id = $2 \
                     AND NOT EXISTS ( \
                         SELECT 1 FROM attempts succ \
                         WHERE succ.operation_id = a.operation_id \
                           AND succ.execution = 'confirmed_completed' \
                     ) \
               ) \
             ORDER BY b.created_at,b.incident_id"
        )
        .replace("{AUTHORITY}", EVENT_AUTHORITY);
        let rows: Vec<Value> = sqlx::query_scalar(&sql)
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .fetch_all(&self.pool)
            .await?;
        Ok(workspace_summary(&rows))
    }

    /// Exact-workspace notification state for one incident reference. A missing
    /// workspace bridge is indistinguishable from a foreign reference.
    pub async fn workspace_incident_notification(
        &self,
        scope: TenantScope,
        reference: &str,
    ) -> Result<Option<Value>, StoreError> {
        let sql = format!(
            "{INCIDENT_NOTIFICATION_SQL} WHERE b.organization_id=$1 AND b.project_id=$2 AND b.reference=$3 ORDER BY b.created_at,b.incident_id"
        )
        .replace("{AUTHORITY}", EVENT_AUTHORITY);
        let mut notification: Option<Value> = sqlx::query_scalar(&sql)
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(reference)
            .fetch_optional(&self.pool)
            .await?;
        if let Some(object) = notification.as_mut().and_then(Value::as_object_mut) {
            object.remove("incident_id");
        }
        Ok(notification)
    }

    /// Platform-only callers resolve an incident reference without publishing the
    /// connection UUID in a browser URL or exposing credential material.
    pub async fn incident_connection(&self, incident: i64) -> Result<Option<Uuid>, StoreError> {
        Ok(
            sqlx::query_scalar("SELECT vendor_id FROM connection_incidents WHERE id=$1")
                .bind(incident)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn connection_incidents(
        &self,
        vendor: Uuid,
        before: Option<i64>,
    ) -> Result<Value, StoreError> {
        self.platform_connection_incidents(Some(vendor), None, before)
            .await
    }

    pub async fn platform_connection_incidents(
        &self,
        vendor: Option<Uuid>,
        status: Option<&str>,
        before: Option<i64>,
    ) -> Result<Value, StoreError> {
        let mut rows: Vec<Value> = sqlx::query_scalar(
            r#"
            SELECT jsonb_build_object(
                'incident_id', i.id,
                'reference', i.reference,
                'model', i.model_alias,
                'canonical_model_id', COALESCE(
                    CASE WHEN NOT EXISTS (SELECT 1 FROM personal_vendor_ownership po WHERE po.vendor_id = v.id)
                         THEN COALESCE(
                             niu_public_model_id(v.api_base, vm.upstream_model),
                             vm.canonical_model_id,
                             (
                                 SELECT mrp.alias FROM model_route_pools mrp
                                 WHERE mrp.provider_managed
                                   AND mrp.candidates @> jsonb_build_array(jsonb_build_object('alias', i.model_alias))
                                 LIMIT 1
                             )
                         )
                    END,
                    i.model_alias
                ),
                'vendor_id', v.id,
                'vendor_revision', v.revision,
                'vendor_created_at', v.created_at,
                'cause', i.cause,
                'connection_name', v.name,
                'key_ordinal', v.key_ordinal,
                'credential_hint', COALESCE(
                    (
                        SELECT vcv.credential_hint FROM vendor_credential_versions vcv
                        WHERE vcv.vendor_id = v.id AND vcv.effective_from_revision = i.credential_version
                        LIMIT 1
                    ),
                    CASE WHEN octet_length(v.credential_ciphertext) > 0 THEN v.credential_hint ELSE NULL END
                ),
                'current_credential_hint', CASE WHEN octet_length(v.credential_ciphertext) > 0 THEN v.credential_hint ELSE NULL END,
                'credential_version', i.credential_version,
                'current_credential_version', v.credential_effective_revision,
                'credential_replaced', (
                    (i.credential_version IS NOT NULL AND i.credential_version < v.credential_effective_revision)
                    OR i.resolution_kind = 'credential_replaced'
                ),
                'credential_rotated_at', CASE WHEN v.credential_effective_revision > 1 THEN v.credential_rotated_at ELSE NULL END,
                'resolution_kind', i.resolution_kind,
                'provider', CASE WHEN p.id IS NULL OR p.slug IS NULL THEN NULL ELSE jsonb_build_object('id', p.id, 'name', p.name, 'slug', p.slug) END,
                'status', CASE WHEN i.resolved_at IS NULL THEN 'active' ELSE 'resolved' END,
                'first_observed_at', i.first_observed_at,
                'last_observed_at', i.last_observed_at,
                'observations', i.observations::text,
                'recovered_at', i.resolved_at,
                'revalidation', (
                    SELECT jsonb_build_object(
                        'state', CASE
                            WHEN c.requires_recovery_evidence
                                 AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision
                                 AND c.revalidation_lease_until > statement_timestamp() THEN 'checking'
                            WHEN c.requires_recovery_evidence
                                 AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision
                                 AND c.revalidation_next_check_at IS NOT NULL THEN 'scheduled'
                            WHEN c.last_revalidation_outcome = 'recovered' THEN 'recovered'
                            ELSE 'none'
                        END,
                        'next_check_at', CASE
                            WHEN c.requires_recovery_evidence
                                 AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision
                            THEN c.revalidation_next_check_at
                            ELSE NULL
                        END,
                        'last_checked_at', c.last_revalidation_at,
                        'last_outcome', c.last_revalidation_outcome,
                        'attempts', c.revalidation_attempts
                    )
                    FROM vendor_cooldowns c
                    WHERE c.vendor_id = v.id
                      AND (
                          (
                              c.requires_recovery_evidence
                              AND c.isolated_credential_revision IS NOT DISTINCT FROM v.credential_effective_revision
                          )
                          OR c.last_revalidation_at IS NOT NULL
                      )
                ),
                -- AZ1 .135 (364–365): First confirmed completed customer request dispatched
                -- strictly within THIS incident's recovery interval [i.resolved_at, next_incident.first_observed_at),
                -- on THIS incident's recovered credential version and affected model alias.
                -- Never matches prior rotations, late-finishing pre-recovery calls, fallback routes, or probes,
                -- and preserves history even after a later credential rotation.
                'first_recovered_request_at', (
                    SELECT MIN(a.dispatched_at)
                    FROM managed_attempt_routes mar
                    JOIN attempts a ON a.id = mar.attempt_id
                    WHERE i.resolved_at IS NOT NULL
                      AND mar.vendor_id = v.id
                      AND mar.model_alias = i.model_alias
                      AND a.execution = 'confirmed_completed'
                      AND a.dispatched_at IS NOT NULL
                      AND a.dispatched_at >= i.resolved_at
                      AND a.dispatched_at < COALESCE(
                          (
                              SELECT MIN(next_i.first_observed_at)
                              FROM connection_incidents next_i
                              WHERE next_i.vendor_id = i.vendor_id
                                AND next_i.model_alias = i.model_alias
                                AND next_i.id <> i.id
                                AND next_i.first_observed_at >= i.resolved_at
                          ),
                          'infinity'::timestamptz
                      )
                      AND COALESCE(
                          niu_attempt_credential_version(v.id, mar.vendor_revision),
                          mar.vendor_revision
                      ) = COALESCE(
                          i.resolved_by_credential_revision,
                          i.credential_version,
                          v.credential_effective_revision
                      )
                ),
                'active_healthy_siblings', COALESCE((
                    SELECT jsonb_agg(jsonb_build_object(
                        'vendor_id', sib.id,
                        'provider_id', sib.provider_id,
                        'same_provider', (sib.provider_id IS NOT NULL AND p.id IS NOT NULL AND sib.provider_id = p.id),
                        'provider_name', sib.provider_name,
                        'key_ordinal', sib.key_ordinal,
                        'credential_hint', CASE WHEN octet_length(sib.credential_ciphertext) > 0 THEN sib.credential_hint ELSE NULL END
                    ) ORDER BY (sib.provider_id IS NOT NULL AND p.id IS NOT NULL AND sib.provider_id = p.id) DESC, sib.key_ordinal NULLS LAST, sib.created_at, sib.id)
                    FROM (
                        SELECT DISTINCT alt_v.id, alt_p.id AS provider_id, COALESCE(alt_p.name, alt_v.name) AS provider_name, alt_v.key_ordinal, alt_v.credential_hint, alt_v.credential_ciphertext, alt_v.created_at
                        FROM model_route_pools mrp
                        CROSS JOIN LATERAL jsonb_array_elements(mrp.candidates) AS cand
                        JOIN vendor_models alt_vm ON alt_vm.alias = cand->>'alias'
                        JOIN vendors alt_v ON alt_v.id = alt_vm.vendor_id
                        LEFT JOIN vendor_supplier_ownership alt_own ON alt_own.vendor_id = alt_v.id
                        LEFT JOIN provider_businesses alt_p ON alt_p.id = alt_own.provider_id AND alt_p.deleted_at IS NULL
                        WHERE mrp.enabled
                          AND mrp.candidates @> jsonb_build_array(jsonb_build_object('alias', i.model_alias))
                          AND alt_v.id <> v.id
                          AND alt_v.enabled
                          AND octet_length(alt_v.credential_ciphertext) > 0
                          AND alt_vm.enabled
                          AND NOT niu_vendor_cooldown_active(alt_v.id)
                          AND NOT niu_vendor_model_health_unhealthy(alt_v.id, alt_vm.alias)
                          AND niu_supplier_model_route_available(alt_vm.alias)
                    ) sib
                ), '[]'::jsonb),
                -- AQ1 .113 (310-311): Strictly scope operations to durable incident_observations ->
                -- attempts -> operation_id relationships on this incident & credential version.
                -- NEVER infer membership from a timestamp window, suffix, or ordinal.
                'operation_impact', (
                    WITH incident_ops AS (
                        SELECT DISTINCT a.operation_id, a.organization_id, a.project_id
                        FROM connection_incident_observations obs
                        JOIN attempts a ON a.id = obs.attempt_id
                        WHERE obs.incident_id = i.id
                          AND (
                              i.credential_version IS NULL
                              OR COALESCE(
                                  niu_attempt_credential_version(v.id, obs.vendor_revision),
                                  obs.vendor_revision
                              ) = i.credential_version
                          )
                    ),
                    op_outcomes AS (
                        SELECT
                            io.operation_id,
                            io.organization_id,
                            io.project_id,
                            MIN(a.created_at) AS first_attempt_at,
                            BOOL_OR(a.execution = 'confirmed_completed') AS any_completed,
                            COUNT(*) AS attempt_count
                        FROM incident_ops io
                        JOIN attempts a
                          ON a.organization_id = io.organization_id
                         AND a.project_id = io.project_id
                         AND a.operation_id = io.operation_id
                        GROUP BY io.operation_id, io.organization_id, io.project_id
                    ),
                    op_details AS (
                        SELECT
                            oo.operation_id,
                            to_char(oo.first_attempt_at AT TIME ZONE 'UTC', 'YYYY-MM-DD"T"HH24:MI:SS.US"Z"') AS occurred_at,
                            pr.name AS workspace_name,
                            CASE WHEN oo.any_completed THEN 'switched_succeeded' ELSE 'incomplete' END AS outcome,
                            (
                                SELECT jsonb_build_object(
                                    'provider_name', COALESCE(ps.name, vs.name),
                                    'key_ordinal', vs.key_ordinal,
                                    'credential_hint', CASE WHEN octet_length(vs.credential_ciphertext) > 0 THEN vs.credential_hint ELSE NULL END
                                )
                                FROM attempts sa
                                JOIN managed_attempt_routes smar ON smar.attempt_id = sa.id
                                JOIN vendors vs ON vs.id = smar.vendor_id
                                LEFT JOIN vendor_supplier_ownership sown ON sown.vendor_id = vs.id
                                LEFT JOIN provider_businesses ps ON ps.id = sown.provider_id AND ps.deleted_at IS NULL
                                WHERE sa.organization_id = oo.organization_id
                                  AND sa.project_id = oo.project_id
                                  AND sa.operation_id = oo.operation_id
                                  AND sa.execution = 'confirmed_completed'
                                ORDER BY sa.completed_at DESC NULLS LAST, sa.created_at DESC
                                LIMIT 1
                            ) AS succeeded_leg,
                            COALESCE((
                                SELECT COUNT(DISTINCT cc.attempt_id)
                                FROM customer_charges cc
                                JOIN attempts ca ON ca.id = cc.attempt_id
                                WHERE ca.organization_id = oo.organization_id
                                  AND ca.project_id = oo.project_id
                                  AND ca.operation_id = oo.operation_id
                            ), 0)::bigint AS charge_count,
                            COALESCE((
                                SELECT SUM(cc.amount_nanos)
                                FROM customer_charges cc
                                JOIN attempts ca ON ca.id = cc.attempt_id
                                WHERE ca.organization_id = oo.organization_id
                                  AND ca.project_id = oo.project_id
                                  AND ca.operation_id = oo.operation_id
                            ), 0)::bigint AS charge_nanos,
                            (
                                SELECT MIN(cc.currency)
                                FROM customer_charges cc
                                JOIN attempts ca ON ca.id = cc.attempt_id
                                WHERE ca.organization_id = oo.organization_id
                                  AND ca.project_id = oo.project_id
                                  AND ca.operation_id = oo.operation_id
                            ) AS charge_currency,
                            COALESCE((
                                SELECT SUM(cbr.amount_nanos)
                                FROM customer_balance_reservations cbr
                                JOIN attempts ra ON ra.id = cbr.attempt_id
                                WHERE ra.organization_id = oo.organization_id
                                  AND ra.project_id = oo.project_id
                                  AND ra.operation_id = oo.operation_id
                                  AND cbr.released_at IS NULL
                            ), 0)::bigint AS hold_nanos,
                            COALESCE(
                                (
                                    SELECT cbr.currency
                                    FROM customer_balance_reservations cbr
                                    JOIN attempts ra ON ra.id = cbr.attempt_id
                                    WHERE ra.organization_id = oo.organization_id
                                      AND ra.project_id = oo.project_id
                                      AND ra.operation_id = oo.operation_id
                                    LIMIT 1
                                ),
                                (
                                    SELECT cba.currency
                                    FROM customer_balance_accounts cba
                                    WHERE cba.organization_id = oo.organization_id
                                    ORDER BY cba.created_at ASC
                                    LIMIT 1
                                )
                            ) AS hold_currency,
                            (
                                SELECT jsonb_build_object(
                                    'amount_nanos', SUM(pe.amount_nanos)::text,
                                    'currency', MIN(pe.currency),
                                    'status', CASE
                                        WHEN BOOL_OR(pcr.attempt_id IS NOT NULL) THEN 'pending'
                                        ELSE 'settled'
                                    END
                                )
                                FROM provider_earnings pe
                                JOIN attempts ea ON ea.id = pe.attempt_id
                                LEFT JOIN provider_cost_reconciliations pcr
                                  ON pcr.attempt_id = pe.attempt_id AND pcr.status = 'pending_reconciliation'
                                WHERE ea.organization_id = oo.organization_id
                                  AND ea.project_id = oo.project_id
                                  AND ea.operation_id = oo.operation_id
                                HAVING COUNT(*) > 0
                            ) AS provider_expense
                        FROM op_outcomes oo
                        JOIN projects pr ON pr.organization_id = oo.organization_id AND pr.id = oo.project_id
                    ),
                    charges AS (
                        SELECT
                            COALESCE(SUM(charge_count), 0)::bigint AS charges_count,
                            COALESCE(SUM(charge_nanos), 0)::bigint AS charges_nanos,
                            MIN(charge_currency) AS charges_currency
                        FROM op_details
                    ),
                    holds AS (
                        SELECT COALESCE(SUM(hold_nanos), 0)::bigint AS hold_nanos
                        FROM op_details
                    ),
                    ws_names AS (
                        SELECT COALESCE(jsonb_agg(DISTINCT workspace_name ORDER BY workspace_name), '[]'::jsonb) AS names
                        FROM op_details
                    )
                    SELECT jsonb_build_object(
                        'total_requests', (SELECT COUNT(*) FROM op_outcomes),
                        'direct_succeeded', 0,
                        'switched_succeeded', (SELECT COUNT(*) FROM op_outcomes WHERE any_completed),
                        'incomplete_requests', (SELECT COUNT(*) FROM op_outcomes WHERE NOT any_completed),
                        'actual_charges_count', (SELECT charges_count FROM charges),
                        'actual_charges_nanos', (SELECT charges_nanos::text FROM charges),
                        'actual_charges_currency', (SELECT charges_currency FROM charges),
                        'outstanding_hold_nanos', (SELECT hold_nanos::text FROM holds),
                        'workspace_names', (SELECT names FROM ws_names),
                        'operations', COALESCE((
                            SELECT jsonb_agg(jsonb_build_object(
                                'operation_id', od.operation_id,
                                'occurred_at', od.occurred_at,
                                'workspace_name', od.workspace_name,
                                'outcome', od.outcome,
                                'failed_leg', jsonb_build_object(
                                    'provider_name', COALESCE(p.name, v.name),
                                    'key_ordinal', v.key_ordinal,
                                    'credential_hint', COALESCE(
                                        (
                                            SELECT vcv.credential_hint FROM vendor_credential_versions vcv
                                            WHERE vcv.vendor_id = v.id AND vcv.effective_from_revision = i.credential_version
                                            LIMIT 1
                                        ),
                                        CASE WHEN octet_length(v.credential_ciphertext) > 0 THEN v.credential_hint ELSE NULL END
                                    )
                                ),
                                'succeeded_leg', od.succeeded_leg,
                                'charge_count', od.charge_count,
                                'charge_nanos', od.charge_nanos::text,
                                'charge_currency', od.charge_currency,
                                'outstanding_hold_nanos', od.hold_nanos::text,
                                'outstanding_hold_currency', od.hold_currency,
                                'provider_expense', od.provider_expense
                            ) ORDER BY od.occurred_at DESC, od.operation_id DESC)
                            FROM op_details od
                        ), '[]'::jsonb)
                    )
                )
            )
            FROM connection_incidents i
            JOIN vendors v ON v.id = i.vendor_id
            LEFT JOIN vendor_models vm ON vm.alias = i.model_alias
            LEFT JOIN vendor_supplier_ownership o ON o.vendor_id = v.id
            LEFT JOIN provider_businesses p ON p.id = o.provider_id AND p.deleted_at IS NULL
            WHERE ($1::uuid IS NULL OR i.vendor_id = $1)
              AND ($2::bigint IS NULL OR i.id < $2)
              AND ($3::text IS NULL OR ($3 = 'active' AND i.resolved_at IS NULL) OR ($3 = 'resolved' AND i.resolved_at IS NOT NULL))
            ORDER BY i.id DESC
            LIMIT 51
            "#,
        )
        .bind(vendor)
        .bind(before)
        .bind(status)
        .fetch_all(&self.pool)
        .await?;
        let has_more = rows.len() > 50;
        rows.truncate(50);
        let next = if has_more {
            rows.last()
                .and_then(|row| row["reference"].as_str())
                .map(str::to_owned)
        } else {
            None
        };
        let incident_ids: Vec<i64> = rows
            .iter()
            .filter_map(|row| row["incident_id"].as_i64())
            .collect();
        for row in &mut rows {
            if let Some(object) = row.as_object_mut() {
                object.remove("incident_id");
            }
        }
        // Grouping needs the platform incident id, but returned rows must not
        // contain it. The id is removed from each notification before merging.
        let mut grouped: std::collections::HashMap<i64, Vec<Value>> =
            std::collections::HashMap::new();
        if !incident_ids.is_empty() {
            let sql = format!(
                "{INCIDENT_NOTIFICATION_SQL} WHERE b.incident_id = ANY($1) ORDER BY b.incident_id,b.organization_id,b.project_id"
            )
            .replace("{AUTHORITY}", EVENT_AUTHORITY);
            let grouped_rows: Vec<Value> = sqlx::query_scalar(&sql)
                .bind(&incident_ids)
                .fetch_all(&self.pool)
                .await?;
            for mut notification in grouped_rows {
                let Some(id) = notification["incident_id"].as_i64() else {
                    continue;
                };
                if let Some(object) = notification.as_object_mut() {
                    object.remove("incident_id");
                }
                grouped.entry(id).or_default().push(notification);
            }
        }
        for row in &mut rows {
            let Some(reference) = row["reference"].as_str() else {
                continue;
            };
            let Some(id) = reference
                .strip_prefix("incident-")
                .and_then(|value| value.parse::<i64>().ok())
            else {
                continue;
            };
            let summary = platform_summary(grouped.get(&id).map(Vec::as_slice).unwrap_or(&[]));
            row["notifications"] = summary;
        }
        Ok(
            json!({"data":rows,"next_before":next,"coverage":{"request_observed":true,"proactive_probe":"not_configured"}}),
        )
    }
}
