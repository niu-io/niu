//! Durable storage for operator-configured external filter/shadow sidecars,
//! workspace consent/fingerprint bindings (`niu-imj`), and per-workspace
//! `niu-guardrails-basic` mode overrides.

use crate::{Store, StoreError, TenantScope};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ExternalFilterRecord {
    pub id: String,
    pub display_name: String,
    pub provider_kind: String,
    pub endpoint: String,
    pub api_key_env: Option<String>,
    pub default_mode: String,
    pub failure_mode: String,
    pub enabled: bool,
    pub timeout_ms: i32,
    pub max_concurrency: i32,
    pub max_request_bytes: i32,
    pub max_response_bytes: i32,
    pub configuration_fingerprint: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct WorkspaceFilterBindingRecord {
    pub organization_id: Uuid,
    pub project_id: Uuid,
    pub filter_id: String,
    pub mode: String,
    pub configuration_fingerprint: String,
    pub consent_to_external_processing: bool,
    pub consented_by: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct WorkspaceBasicModeRecord {
    pub organization_id: Uuid,
    pub project_id: Uuid,
    pub mode: String,
}

impl Store {
    pub async fn filter_revision(&self) -> Result<i64, StoreError> {
        Ok(
            sqlx::query_scalar("SELECT revision FROM filter_runtime_revision WHERE singleton")
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Hold a shared lock on the exact consent through dispatch. A concurrent
    /// revoke must serialize with sends, including queued shadow observations.
    pub async fn lock_filter_consent(
        &self,
        scope: TenantScope,
        filter: &str,
        fingerprint: &str,
        revision: i64,
    ) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "SELECT 1 FROM workspace_external_filter_bindings b
                     JOIN external_filters f ON f.id=b.filter_id
                     WHERE b.organization_id=$1 AND b.project_id=$2 AND b.filter_id=$3
                       AND b.configuration_fingerprint=$4 AND f.configuration_fingerprint=$4
                       AND b.consent_to_external_processing AND f.enabled
                       AND (SELECT revision FROM filter_runtime_revision WHERE singleton)=$5
                     FOR SHARE OF b,f",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(filter)
        .bind(fingerprint)
        .bind(revision)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(StoreError::Unauthorized)?;
        Ok(tx)
    }

    pub async fn list_external_filters(&self) -> Result<Vec<ExternalFilterRecord>, StoreError> {
        let rows = sqlx::query_as::<_, (String, String, String, String, Option<String>, String, String, bool, i32, i32, i32, i32, String)>(
            "SELECT id, display_name, provider_kind, endpoint, api_key_env, default_mode, failure_mode, enabled, timeout_ms, max_concurrency, max_request_bytes, max_response_bytes, configuration_fingerprint
             FROM external_filters
             ORDER BY id ASC",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    id,
                    display_name,
                    provider_kind,
                    endpoint,
                    api_key_env,
                    default_mode,
                    failure_mode,
                    enabled,
                    timeout_ms,
                    max_concurrency,
                    max_request_bytes,
                    max_response_bytes,
                    configuration_fingerprint,
                )| ExternalFilterRecord {
                    id,
                    display_name,
                    provider_kind,
                    endpoint,
                    api_key_env,
                    default_mode,
                    failure_mode,
                    enabled,
                    timeout_ms,
                    max_concurrency,
                    max_request_bytes,
                    max_response_bytes,
                    configuration_fingerprint,
                },
            )
            .collect())
    }

    pub async fn get_external_filter(
        &self,
        id: &str,
    ) -> Result<Option<ExternalFilterRecord>, StoreError> {
        let row = sqlx::query_as::<_, (String, String, String, String, Option<String>, String, String, bool, i32, i32, i32, i32, String)>(
            "SELECT id, display_name, provider_kind, endpoint, api_key_env, default_mode, failure_mode, enabled, timeout_ms, max_concurrency, max_request_bytes, max_response_bytes, configuration_fingerprint
             FROM external_filters
             WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(
            |(
                id,
                display_name,
                provider_kind,
                endpoint,
                api_key_env,
                default_mode,
                failure_mode,
                enabled,
                timeout_ms,
                max_concurrency,
                max_request_bytes,
                max_response_bytes,
                configuration_fingerprint,
            )| ExternalFilterRecord {
                id,
                display_name,
                provider_kind,
                endpoint,
                api_key_env,
                default_mode,
                failure_mode,
                enabled,
                timeout_ms,
                max_concurrency,
                max_request_bytes,
                max_response_bytes,
                configuration_fingerprint,
            },
        ))
    }

    pub async fn upsert_external_filter(
        &self,
        record: &ExternalFilterRecord,
    ) -> Result<ExternalFilterRecord, StoreError> {
        sqlx::query(
            "INSERT INTO external_filters (
                id, display_name, provider_kind, endpoint, api_key_env, default_mode,
                failure_mode, enabled, timeout_ms, max_concurrency, max_request_bytes,
                max_response_bytes, configuration_fingerprint, updated_at
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,now())
             ON CONFLICT (id) DO UPDATE SET
                display_name = EXCLUDED.display_name,
                provider_kind = EXCLUDED.provider_kind,
                endpoint = EXCLUDED.endpoint,
                api_key_env = EXCLUDED.api_key_env,
                default_mode = EXCLUDED.default_mode,
                failure_mode = EXCLUDED.failure_mode,
                enabled = EXCLUDED.enabled,
                timeout_ms = EXCLUDED.timeout_ms,
                max_concurrency = EXCLUDED.max_concurrency,
                max_request_bytes = EXCLUDED.max_request_bytes,
                max_response_bytes = EXCLUDED.max_response_bytes,
                configuration_fingerprint = EXCLUDED.configuration_fingerprint,
                updated_at = now()",
        )
        .bind(&record.id)
        .bind(&record.display_name)
        .bind(&record.provider_kind)
        .bind(&record.endpoint)
        .bind(&record.api_key_env)
        .bind(&record.default_mode)
        .bind(&record.failure_mode)
        .bind(record.enabled)
        .bind(record.timeout_ms)
        .bind(record.max_concurrency)
        .bind(record.max_request_bytes)
        .bind(record.max_response_bytes)
        .bind(&record.configuration_fingerprint)
        .execute(&self.pool)
        .await?;
        Ok(record.clone())
    }

    pub async fn delete_external_filter(&self, id: &str) -> Result<bool, StoreError> {
        let done = sqlx::query("DELETE FROM external_filters WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn list_workspace_filter_bindings(
        &self,
        scope: TenantScope,
    ) -> Result<Vec<WorkspaceFilterBindingRecord>, StoreError> {
        let rows = sqlx::query_as::<_, (Uuid, Uuid, String, String, String, bool, String)>(
            "SELECT organization_id, project_id, filter_id, mode, configuration_fingerprint, consent_to_external_processing, consented_by
             FROM workspace_external_filter_bindings
             WHERE organization_id = $1 AND project_id = $2
             ORDER BY filter_id ASC",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    organization_id,
                    project_id,
                    filter_id,
                    mode,
                    configuration_fingerprint,
                    consent_to_external_processing,
                    consented_by,
                )| WorkspaceFilterBindingRecord {
                    organization_id,
                    project_id,
                    filter_id,
                    mode,
                    configuration_fingerprint,
                    consent_to_external_processing,
                    consented_by,
                },
            )
            .collect())
    }

    pub async fn upsert_workspace_filter_binding(
        &self,
        record: &WorkspaceFilterBindingRecord,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO workspace_external_filter_bindings (
                organization_id, project_id, filter_id, mode, configuration_fingerprint,
                consent_to_external_processing, consented_by, updated_at
             ) VALUES ($1,$2,$3,$4,$5,$6,$7,now())
             ON CONFLICT (project_id, filter_id) DO UPDATE SET
                mode = EXCLUDED.mode,
                configuration_fingerprint = EXCLUDED.configuration_fingerprint,
                consent_to_external_processing = EXCLUDED.consent_to_external_processing,
                consented_by = EXCLUDED.consented_by,
                updated_at = now()
             WHERE workspace_external_filter_bindings.organization_id = EXCLUDED.organization_id",
        )
        .bind(record.organization_id)
        .bind(record.project_id)
        .bind(&record.filter_id)
        .bind(&record.mode)
        .bind(&record.configuration_fingerprint)
        .bind(record.consent_to_external_processing)
        .bind(&record.consented_by)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_workspace_filter_binding(
        &self,
        scope: TenantScope,
        filter_id: &str,
    ) -> Result<bool, StoreError> {
        let done = sqlx::query(
            "DELETE FROM workspace_external_filter_bindings
             WHERE organization_id = $1 AND project_id = $2 AND filter_id = $3",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(filter_id)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn list_all_workspace_filter_bindings(
        &self,
    ) -> Result<Vec<WorkspaceFilterBindingRecord>, StoreError> {
        let rows = sqlx::query_as::<_, (Uuid, Uuid, String, String, String, bool, String)>(
            "SELECT organization_id, project_id, filter_id, mode, configuration_fingerprint, consent_to_external_processing, consented_by
             FROM workspace_external_filter_bindings
             ORDER BY project_id, filter_id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(
                    organization_id,
                    project_id,
                    filter_id,
                    mode,
                    configuration_fingerprint,
                    consent_to_external_processing,
                    consented_by,
                )| WorkspaceFilterBindingRecord {
                    organization_id,
                    project_id,
                    filter_id,
                    mode,
                    configuration_fingerprint,
                    consent_to_external_processing,
                    consented_by,
                },
            )
            .collect())
    }

    pub async fn platform_basic_guardrail_mode(&self) -> Result<String, StoreError> {
        Ok(sqlx::query_scalar::<_, String>(
            "SELECT mode FROM platform_basic_guardrail_mode WHERE singleton",
        )
        .fetch_one(&self.pool)
        .await?)
    }

    pub async fn set_platform_basic_guardrail_mode(&self, mode: &str) -> Result<(), StoreError> {
        sqlx::query("UPDATE platform_basic_guardrail_mode SET mode = $1 WHERE singleton")
            .bind(mode)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_workspace_basic_guardrail_mode(
        &self,
        scope: TenantScope,
    ) -> Result<Option<String>, StoreError> {
        Ok(sqlx::query_scalar::<_, String>(
            "SELECT mode FROM workspace_basic_guardrail_modes
             WHERE organization_id = $1 AND project_id = $2",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn set_workspace_basic_guardrail_mode(
        &self,
        scope: TenantScope,
        mode: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO workspace_basic_guardrail_modes (project_id, organization_id, mode, updated_at)
             VALUES ($1, $2, $3, now())
             ON CONFLICT (project_id) DO UPDATE SET
                mode = EXCLUDED.mode,
                updated_at = now()
             WHERE workspace_basic_guardrail_modes.organization_id = EXCLUDED.organization_id",
        )
        .bind(scope.project_id)
        .bind(scope.organization_id)
        .bind(mode)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn list_all_workspace_basic_guardrail_modes(
        &self,
    ) -> Result<Vec<WorkspaceBasicModeRecord>, StoreError> {
        let rows = sqlx::query_as::<_, (Uuid, Uuid, String)>(
            "SELECT organization_id, project_id, mode FROM workspace_basic_guardrail_modes",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(
                |(organization_id, project_id, mode)| WorkspaceBasicModeRecord {
                    organization_id,
                    project_id,
                    mode,
                },
            )
            .collect())
    }
}
