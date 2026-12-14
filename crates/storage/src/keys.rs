use sha2::{Digest, Sha256};
use sqlx::Row;
use uuid::Uuid;

use crate::{Store, StoreError, TenantScope};

#[derive(sqlx::FromRow, serde::Serialize)]
pub struct KeyView {
    pub id: Uuid,
    pub slug: String,
    pub revision: i64,
    pub name: String,
    pub allowed_models: Vec<String>,
    pub invocation_allowed: bool,
    pub invocation_protocols: Vec<String>,
    pub expires_at_ms: Option<i64>,
    /// Latest durable dispatch intent; absent does not establish that a key was never authenticated.
    pub last_used_at_ms: Option<i64>,
    pub revoked: bool,
    pub expired: bool,
}

/// The secret is returned exactly once. Deliberately no Debug/Serialize impl.
pub struct IssuedKey {
    pub id: Uuid,
    pub token: String,
}

/// A repeated request returns its durable outcome, never the original secret.
/// Callers must distinguish a recovered outcome from a newly delivered key.
pub struct KeyMutationResult {
    pub id: Uuid,
    pub token: Option<String>,
}

#[derive(sqlx::FromRow, serde::Serialize)]
pub struct KeyMutationStatus {
    pub key_id: Uuid,
    pub action: String,
}

/// Authenticated session actor for direct workspace-session inference without
/// creating or minting any long-lived workspace API key (P0 .79).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionInvocationAuth {
    pub operator_id: Option<Uuid>,
    pub session_id: Option<Uuid>,
    pub actor_label: String,
}

/// Constructed only by successful database authentication. Every dispatch
/// revalidates expiry, revocation and model permission in its transaction.
#[derive(Clone)]
pub struct Principal {
    key_id: Uuid,
    session_auth: Option<SessionInvocationAuth>,
    scope: TenantScope,
    allowed_models: Vec<String>,
    invocation_allowed: bool,
    invocation_protocols: Vec<String>,
}

impl Principal {
    /// Construct a principal backed by an authenticated workspace session rather
    /// than a workspace API key (`key_id = Uuid::nil()`, `attempts.api_key_id = NULL`).
    /// Transactional dispatch re-verifies workspace existence, operator role/scope,
    /// and session liveness before authorizing upstream execution.
    pub fn for_workspace_session(
        scope: TenantScope,
        session_auth: SessionInvocationAuth,
    ) -> Self {
        Self {
            key_id: Uuid::nil(),
            session_auth: Some(session_auth),
            scope,
            allowed_models: vec!["*".to_owned()],
            invocation_allowed: true,
            invocation_protocols: vec![
                "chat".to_owned(),
                "responses".to_owned(),
                "messages".to_owned(),
                "content".to_owned(),
            ],
        }
    }

    pub fn is_session(&self) -> bool {
        self.session_auth.is_some()
    }

    pub fn session_auth(&self) -> Option<&SessionInvocationAuth> {
        self.session_auth.as_ref()
    }

    pub fn api_key_id(&self) -> Option<Uuid> {
        if self.session_auth.is_some() || self.key_id.is_nil() {
            None
        } else {
            Some(self.key_id)
        }
    }

    pub fn invocation_allowed(&self) -> bool {
        self.invocation_allowed
    }

    /// Both the paid-execution switch and the exact interface grant must allow
    /// the request. A protocol added after approval is never implicitly
    /// authorized, including a protocol that did not exist at approval time.
    pub fn allows_invocation_protocol(&self, protocol: &str) -> bool {
        self.invocation_allowed
            && self
                .invocation_protocols
                .iter()
                .any(|allowed| allowed == protocol)
    }

    pub fn invocation_protocols(&self) -> &[String] {
        &self.invocation_protocols
    }

    pub fn allows_model(&self, model: &str) -> bool {
        self.allowed_models
            .iter()
            .any(|allowed| allowed == "*" || allowed == model)
    }

    pub fn allowed_models(&self) -> &[String] {
        &self.allowed_models
    }

    pub fn scope(&self) -> TenantScope {
        self.scope
    }
    pub fn key_id(&self) -> Uuid {
        self.key_id
    }
}

#[derive(serde::Serialize)]
pub struct KeySpendingLimitUpdate {
    pub currency: String,
    pub amount: Option<i64>,
    pub expected_revision: i64,
}

#[derive(Default, serde::Serialize)]
pub struct UnifiedKeyPoliciesInput {
    pub spending_limit: Option<KeySpendingLimitUpdate>,
    pub request_rate_limit: Option<(Option<i64>, i64)>,
    pub token_rate_limit: Option<(Option<i64>, i64)>,
    pub concurrency_limit: Option<(Option<i64>, i64)>,
    pub ip_policy: Option<(Option<Vec<String>>, i64)>,
}

pub struct KeyMetadataUpdate<'a> {
    pub name: &'a str,
    pub models: &'a [String],
    pub expected_revision: i64,
    pub actor: &'a str,
}

pub type KeySecretSealer<'a> = dyn Fn(Uuid, &str) -> Result<Vec<u8>, StoreError> + Send + Sync + 'a;

impl Store {
    pub async fn issue_key(
        &self,
        scope: TenantScope,
        name: &str,
        models: &[String],
        ttl_seconds: i64,
    ) -> Result<IssuedKey, StoreError> {
        self.issue_key_with_expiry(scope, name, models, Some(ttl_seconds))
            .await
    }

    /// An explicit absent lifetime means no automatic expiration. Revocation,
    /// grants and shared lineage policies still apply to every request.
    pub async fn issue_key_with_expiry(
        &self,
        scope: TenantScope,
        name: &str,
        models: &[String],
        ttl_seconds: Option<i64>,
    ) -> Result<IssuedKey, StoreError> {
        self.issue_key_with_expiry_and_sealer(scope, name, models, ttl_seconds, None)
            .await
    }

    pub async fn issue_key_with_expiry_and_sealer(
        &self,
        scope: TenantScope,
        name: &str,
        models: &[String],
        ttl_seconds: Option<i64>,
        sealer: Option<&KeySecretSealer<'_>>,
    ) -> Result<IssuedKey, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let issued =
            Self::issue_key_with_expiry_in_tx(&mut tx, scope, name, models, ttl_seconds, sealer)
                .await?;
        crate::commit_tx(tx).await?;
        Ok(issued)
    }

    pub async fn issue_key_with_policies(
        &self,
        scope: TenantScope,
        name: &str,
        models: &[String],
        ttl_seconds: Option<i64>,
        policies: UnifiedKeyPoliciesInput,
        actor: crate::OperatorAuditActor,
    ) -> Result<IssuedKey, StoreError> {
        self.issue_key_with_policies_and_sealer(
            scope,
            name,
            models,
            ttl_seconds,
            policies,
            actor,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn issue_key_with_policies_and_sealer(
        &self,
        scope: TenantScope,
        name: &str,
        models: &[String],
        ttl_seconds: Option<i64>,
        policies: UnifiedKeyPoliciesInput,
        actor: crate::OperatorAuditActor,
        sealer: Option<&KeySecretSealer<'_>>,
    ) -> Result<IssuedKey, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let issued =
            Self::issue_key_with_expiry_in_tx(&mut tx, scope, name, models, ttl_seconds, sealer)
                .await?;
        Self::apply_key_policies_in_tx(&mut tx, scope, issued.id, policies, actor).await?;
        crate::commit_tx(tx).await?;
        Ok(issued)
    }

    /// Idempotent issuance for clients that must recover from a lost response.
    /// Request identity is scoped to a workspace; the intent digest prevents
    /// reusing it with changed input.
    #[allow(clippy::too_many_arguments)]
    pub async fn issue_key_request(
        &self,
        scope: TenantScope,
        request: Uuid,
        name: &str,
        models: &[String],
        ttl_seconds: Option<i64>,
        policies: UnifiedKeyPoliciesInput,
        actor: crate::OperatorAuditActor,
    ) -> Result<KeyMutationResult, StoreError> {
        self.issue_key_request_with_sealer(
            scope,
            request,
            name,
            models,
            ttl_seconds,
            policies,
            actor,
            None,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn issue_key_request_with_sealer(
        &self,
        scope: TenantScope,
        request: Uuid,
        name: &str,
        models: &[String],
        ttl_seconds: Option<i64>,
        policies: UnifiedKeyPoliciesInput,
        actor: crate::OperatorAuditActor,
        sealer: Option<&KeySecretSealer<'_>>,
    ) -> Result<KeyMutationResult, StoreError> {
        let intent = serde_json::json!({"action":"create","name":name,"models":models,"ttl_seconds":ttl_seconds,"policies":policies});
        let digest = Sha256::digest(intent.to_string().as_bytes()).to_vec();
        let mut tx = self.begin_bounded_recording().await?;
        if let Some(id) = Self::recover_key_request_in_tx(&mut tx, scope, request, &digest).await? {
            crate::commit_tx(tx).await?;
            return Ok(KeyMutationResult { id, token: None });
        }
        let issued =
            Self::issue_key_with_expiry_in_tx(&mut tx, scope, name, models, ttl_seconds, sealer)
                .await?;
        Self::apply_key_policies_in_tx(&mut tx, scope, issued.id, policies, actor).await?;
        Self::record_key_request_in_tx(&mut tx, scope, request, "create", &digest, issued.id)
            .await?;
        crate::commit_tx(tx).await?;
        Ok(KeyMutationResult {
            id: issued.id,
            token: Some(issued.token),
        })
    }

    pub async fn rotate_key_request(
        &self,
        scope: TenantScope,
        request: Uuid,
        old: Uuid,
    ) -> Result<KeyMutationResult, StoreError> {
        self.rotate_key_request_with_sealer(scope, request, old, None)
            .await
    }

    pub async fn rotate_key_request_with_sealer(
        &self,
        scope: TenantScope,
        request: Uuid,
        old: Uuid,
        sealer: Option<&KeySecretSealer<'_>>,
    ) -> Result<KeyMutationResult, StoreError> {
        let digest = Sha256::digest(format!("rotate:{old}").as_bytes()).to_vec();
        let mut tx = self.begin_bounded_recording().await?;
        if let Some(id) = Self::recover_key_request_in_tx(&mut tx, scope, request, &digest).await? {
            crate::commit_tx(tx).await?;
            return Ok(KeyMutationResult { id, token: None });
        }
        let issued = Self::rotate_key_in_tx(&mut tx, scope, old, sealer).await?;
        Self::record_key_request_in_tx(&mut tx, scope, request, "rotate", &digest, issued.id)
            .await?;
        crate::commit_tx(tx).await?;
        self.hot_cache.invalidate_auth_key(old);
        self.hot_cache.invalidate_guardrail_key(scope, old);
        Ok(KeyMutationResult {
            id: issued.id,
            token: Some(issued.token),
        })
    }

    /// Absence means no committed outcome was observed, not proof that an
    /// in-flight writer cannot still commit. Retry only the same request id.
    pub async fn key_request_status(
        &self,
        scope: TenantScope,
        request: Uuid,
    ) -> Result<Option<KeyMutationStatus>, StoreError> {
        Ok(sqlx::query_as("SELECT key_id,action FROM key_mutation_requests WHERE organization_id=$1 AND project_id=$2 AND request_id=$3")
            .bind(scope.organization_id).bind(scope.project_id).bind(request).fetch_optional(&self.pool).await?)
    }

    async fn recover_key_request_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        request: Uuid,
        digest: &[u8],
    ) -> Result<Option<Uuid>, StoreError> {
        // Serialize retries before any credential or policy mutation.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,108))")
            .bind(format!(
                "{}:{}:{}",
                scope.organization_id, scope.project_id, request
            ))
            .execute(&mut **tx)
            .await?;
        let saved: Option<(Uuid,Vec<u8>)> = sqlx::query_as("SELECT key_id,intent_hash FROM key_mutation_requests WHERE organization_id=$1 AND project_id=$2 AND request_id=$3")
            .bind(scope.organization_id).bind(scope.project_id).bind(request).fetch_optional(&mut **tx).await?;
        match saved {
            Some((id, hash)) if hash == digest => Ok(Some(id)),
            Some(_) => Err(StoreError::Conflict),
            None => Ok(None),
        }
    }

    async fn record_key_request_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        request: Uuid,
        action: &str,
        digest: &[u8],
        key: Uuid,
    ) -> Result<(), StoreError> {
        sqlx::query("INSERT INTO key_mutation_requests(organization_id,project_id,request_id,action,intent_hash,key_id) VALUES($1,$2,$3,$4,$5,$6)")
            .bind(scope.organization_id).bind(scope.project_id).bind(request).bind(action).bind(digest).bind(key).execute(&mut **tx).await?;
        Ok(())
    }

    pub async fn update_key_with_policies(
        &self,
        scope: TenantScope,
        id: Uuid,
        metadata: Option<KeyMetadataUpdate<'_>>,
        policies: UnifiedKeyPoliciesInput,
        actor: crate::OperatorAuditActor,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        if let Some(meta) = metadata {
            Self::update_key_metadata_in_tx(
                &mut tx,
                scope,
                id,
                meta.name,
                meta.models,
                meta.expected_revision,
                meta.actor,
            )
            .await?;
        }
        Self::apply_key_policies_in_tx(&mut tx, scope, id, policies, actor).await?;
        crate::commit_tx(tx).await?;
        self.hot_cache.invalidate_auth_scope(scope);
        Ok(())
    }

    async fn apply_key_policies_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        key: Uuid,
        policies: UnifiedKeyPoliciesInput,
        actor: crate::OperatorAuditActor,
    ) -> Result<(), StoreError> {
        if let Some(spending) = policies.spending_limit {
            Self::set_customer_key_spending_limit_in_tx(
                tx,
                scope,
                key,
                &spending.currency,
                spending.amount,
                spending.expected_revision,
                actor,
            )
            .await?;
        }
        if let Some((rpm, expected)) = policies.request_rate_limit {
            Self::set_key_request_rate_policy_in_tx(tx, scope, key, rpm, expected, actor).await?;
        }
        if let Some((tpm, expected)) = policies.token_rate_limit {
            Self::set_key_token_rate_policy_in_tx(tx, scope, key, tpm, expected, actor).await?;
        }
        if let Some((conc, expected)) = policies.concurrency_limit {
            Self::set_key_concurrency_policy_in_tx(tx, scope, key, conc, expected, actor).await?;
        }
        if let Some((networks, expected)) = policies.ip_policy {
            Self::set_key_ip_policy_in_tx(tx, scope, key, networks, expected, actor).await?;
        }
        Ok(())
    }

    pub(crate) async fn issue_key_with_expiry_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        name: &str,
        models: &[String],
        ttl_seconds: Option<i64>,
        sealer: Option<&KeySecretSealer<'_>>,
    ) -> Result<IssuedKey, StoreError> {
        if name.trim().is_empty()
            || name.len() > 200
            || models.is_empty()
            || (models.iter().any(|m| m == "*") && models.len() != 1)
            || models.iter().any(|m| m.is_empty() || m.len() > 200)
            || ttl_seconds.is_some_and(|ttl| !(1..=31_536_000).contains(&ttl))
        {
            return Err(StoreError::InvalidKey);
        }
        let id = Uuid::new_v4();
        // Two independent random UUIDs provide 244 random bits. The key id is
        // separate from the secret and is safe to expose for administration.
        let token = format!("niu_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let hash = Sha256::digest(token.as_bytes()).to_vec();
        let ciphertext = sealer.map(|seal| seal(id, &token)).transpose()?;
        // Issuance and its audit record commit together; bound contention on
        // either write so a failed request never leaves an undisclosed key.
        sqlx::query("INSERT INTO api_keys (id, organization_id, project_id, name, token_hash, token_secret_ciphertext, allowed_models, expires_at, slug) VALUES ($1,$2,$3,$4,$5,$6,$7,CASE WHEN $8::double precision IS NULL THEN 'infinity'::timestamptz ELSE clock_timestamp() + $8 * interval '1 second' END,$9)")
            .bind(id).bind(scope.organization_id).bind(scope.project_id).bind(name).bind(hash).bind(ciphertext).bind(models).bind(ttl_seconds.map(|ttl| ttl as f64)).bind(crate::workspace_creation::workspace_slug_from_name(name))
            .execute(&mut **tx).await?;
        sqlx::query("INSERT INTO key_audit_events (id,organization_id,project_id,key_id,action) VALUES ($1,$2,$3,$4,'issued')")
            .bind(Uuid::new_v4()).bind(scope.organization_id).bind(scope.project_id).bind(id).execute(&mut **tx).await?;
        Ok(IssuedKey { id, token })
    }

    pub async fn authenticate(&self, token: &str) -> Result<Principal, StoreError> {
        if token.len() != 68 || !token.starts_with("niu_") {
            return Err(StoreError::Unauthorized);
        }
        let hash = Sha256::digest(token.as_bytes()).to_vec();
        // Single-statement indexed lookup executes under its own PostgreSQL MVCC
        // statement snapshot without paying BEGIN/set_config/COMMIT round-trips.
        let row = sqlx::query("SELECT id, organization_id, project_id, allowed_models, invocation_allowed, invocation_protocols FROM api_keys WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > clock_timestamp()")
            .bind(hash)
            .fetch_optional(&self.pool)
            .await?;
        let row = row.ok_or(StoreError::Unauthorized)?;
        Ok(Principal {
            allowed_models: row.get("allowed_models"),
            invocation_allowed: row.get("invocation_allowed"),
            invocation_protocols: row.get("invocation_protocols"),
            key_id: row.get("id"),
            session_auth: None,
            scope: TenantScope {
                organization_id: row.get("organization_id"),
                project_id: row.get("project_id"),
            },
        })
    }

    pub async fn authenticate_with_ip(
        &self,
        token: &str,
        source: Option<std::net::IpAddr>,
    ) -> Result<Principal, StoreError> {
        if token.len() != 68 || !token.starts_with("niu_") {
            return Err(StoreError::Unauthorized);
        }
        let hash_bytes: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        if let Some(principal) = self.hot_cache.get_auth(hash_bytes, source) {
            return Ok(principal);
        }
        let row = sqlx::query(
            "SELECT k.id, k.organization_id, k.project_id, k.allowed_models, k.invocation_allowed, k.invocation_protocols, \
             CASE WHEN k.expires_at = 'infinity'::timestamptz THEN NULL \
                  ELSE floor(EXTRACT(EPOCH FROM k.expires_at) * 1000.0)::bigint \
             END AS expires_at_ms, \
             CASE WHEN p.revision IS NULL OR p.allowed_cidrs IS NULL THEN true \
                  WHEN $2::text IS NULL THEN false \
                  ELSE EXISTS(SELECT 1 FROM unnest(p.allowed_cidrs) n WHERE $2::text::inet <<= n::cidr) \
             END AS ip_allowed \
             FROM api_keys k \
             LEFT JOIN key_ip_policies p ON p.spending_root_id = k.spending_root_id \
             WHERE k.token_hash = $1 AND k.revoked_at IS NULL AND k.expires_at > clock_timestamp()",
        )
        .bind(hash_bytes.as_slice())
        .bind(source.map(|ip| ip.to_string()))
        .fetch_optional(&self.pool)
        .await?;
        let row = row.ok_or(StoreError::Unauthorized)?;
        let ip_allowed: bool = row.get("ip_allowed");
        if !ip_allowed {
            return Err(StoreError::KeyIpDenied);
        }
        let expires_at_ms: Option<i64> = row.get("expires_at_ms");
        let principal = Principal {
            allowed_models: row.get("allowed_models"),
            invocation_allowed: row.get("invocation_allowed"),
            invocation_protocols: row.get("invocation_protocols"),
            key_id: row.get("id"),
            session_auth: None,
            scope: TenantScope {
                organization_id: row.get("organization_id"),
                project_id: row.get("project_id"),
            },
        };
        self.hot_cache
            .put_auth(hash_bytes, source, principal.clone(), expires_at_ms);
        Ok(principal)
    }

    /// Resolve a selected key only after the caller authorizes administrative
    /// access to this exact tenant. Write access is required for inference; reads
    /// may use read access. Inference still revalidates at dispatch.
    pub async fn dashboard_key(
        &self,
        scope: TenantScope,
        id: Uuid,
    ) -> Result<Principal, StoreError> {
        let row = sqlx::query("SELECT allowed_models,invocation_allowed,invocation_protocols FROM api_keys WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND revoked_at IS NULL AND expires_at > clock_timestamp()")
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(id)
            .fetch_optional(&self.pool)
            .await?;
        let row = row.ok_or(StoreError::Unauthorized)?;
        Ok(Principal {
            key_id: id,
            session_auth: None,
            scope,
            allowed_models: row.get("allowed_models"),
            invocation_allowed: row.get("invocation_allowed"),
            invocation_protocols: row.get("invocation_protocols"),
        })
    }

    pub async fn dashboard_key_with_ip(
        &self,
        scope: TenantScope,
        id: Uuid,
        source: Option<std::net::IpAddr>,
    ) -> Result<Principal, StoreError> {
        let row = sqlx::query(
            "SELECT k.allowed_models, k.invocation_allowed, k.invocation_protocols, \
             CASE WHEN p.revision IS NULL OR p.allowed_cidrs IS NULL THEN true \
                  WHEN $4::text IS NULL THEN false \
                  ELSE EXISTS(SELECT 1 FROM unnest(p.allowed_cidrs) n WHERE $4::text::inet <<= n::cidr) \
             END AS ip_allowed \
             FROM api_keys k \
             LEFT JOIN key_ip_policies p ON p.spending_root_id = k.spending_root_id \
             WHERE k.organization_id=$1 AND k.project_id=$2 AND k.id=$3 AND k.revoked_at IS NULL AND k.expires_at > clock_timestamp()",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(id)
        .bind(source.map(|ip| ip.to_string()))
        .fetch_optional(&self.pool)
        .await?;
        let row = row.ok_or(StoreError::Unauthorized)?;
        let ip_allowed: bool = row.get("ip_allowed");
        if !ip_allowed {
            return Err(StoreError::KeyIpDenied);
        }
        Ok(Principal {
            key_id: id,
            session_auth: None,
            scope,
            allowed_models: row.get("allowed_models"),
            invocation_allowed: row.get("invocation_allowed"),
            invocation_protocols: row.get("invocation_protocols"),
        })
    }

    /// Look up an active key by its ID so a console session passing `X-Niu-Key-Id`
    /// on `/v1/*` can resolve the key's workspace scope before checking operator permissions.
    pub async fn dashboard_key_by_id(&self, id: Uuid) -> Result<Principal, StoreError> {
        let (principal, _) = self.dashboard_key_by_id_with_ip(id, None).await?;
        Ok(principal)
    }

    pub async fn dashboard_key_by_id_with_ip(
        &self,
        id: Uuid,
        source: Option<std::net::IpAddr>,
    ) -> Result<(Principal, bool), StoreError> {
        let row = sqlx::query(
            "SELECT k.organization_id, k.project_id, k.allowed_models, k.invocation_allowed, k.invocation_protocols, \
             CASE WHEN p.revision IS NULL OR p.allowed_cidrs IS NULL THEN true \
                  WHEN $2::text IS NULL THEN false \
                  ELSE EXISTS(SELECT 1 FROM unnest(p.allowed_cidrs) n WHERE $2::text::inet <<= n::cidr) \
             END AS ip_allowed \
             FROM api_keys k \
             LEFT JOIN key_ip_policies p ON p.spending_root_id = k.spending_root_id \
             WHERE k.id=$1 AND k.revoked_at IS NULL AND k.expires_at > clock_timestamp()",
        )
        .bind(id)
        .bind(source.map(|ip| ip.to_string()))
        .fetch_optional(&self.pool)
        .await?;
        let row = row.ok_or(StoreError::Unauthorized)?;
        let ip_allowed: bool = row.get("ip_allowed");
        Ok((
            Principal {
                key_id: id,
                session_auth: None,
                scope: TenantScope {
                    organization_id: row.get("organization_id"),
                    project_id: row.get("project_id"),
                },
                allowed_models: row.get("allowed_models"),
                invocation_allowed: row.get("invocation_allowed"),
                invocation_protocols: row.get("invocation_protocols"),
            },
            ip_allowed,
        ))
    }

    /// Resolve a workspace ID to its tenant scope so a logged-in member session
    /// can invoke models in that workspace without minting an API key (P0 .79).
    pub async fn workspace_scope_by_id(
        &self,
        workspace_id: Uuid,
    ) -> Result<Option<TenantScope>, StoreError> {
        let row: Option<(Uuid, Uuid)> =
            sqlx::query_as("SELECT organization_id, id FROM projects WHERE id = $1")
                .bind(workspace_id)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(organization_id, project_id)| TenantScope {
            organization_id,
            project_id,
        }))
    }

    /// Self-introspection for `GET /v1/key`. Exposes key label, model grants,
    /// expiration, spending limits, and rate/concurrency limits without internal UUIDs.
    pub async fn key_introspection(
        &self,
        principal: &Principal,
    ) -> Result<serde_json::Value, StoreError> {
        let scope = principal.scope;
        let id = principal.key_id;
        let key: KeyView = sqlx::query_as(
            "SELECT k.id,k.slug,k.revision,k.name,k.allowed_models,k.invocation_allowed,k.invocation_protocols,CASE WHEN isfinite(k.expires_at) THEN floor(extract(epoch FROM k.expires_at)*1000)::bigint END AS expires_at_ms,(SELECT floor(extract(epoch FROM a.dispatched_at)*1000)::bigint FROM attempts a WHERE a.organization_id=k.organization_id AND a.project_id=k.project_id AND a.api_key_id=k.id AND a.dispatched_at IS NOT NULL ORDER BY a.dispatched_at DESC LIMIT 1) AS last_used_at_ms,k.revoked_at IS NOT NULL AS revoked,k.expires_at <= transaction_timestamp() AS expired FROM api_keys k WHERE k.organization_id=$1 AND k.project_id=$2 AND k.id=$3",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(StoreError::Unauthorized)?;

        let workspace_row: Option<(String, String)> = sqlx::query_as(
            "SELECT route_slug, name FROM projects WHERE organization_id=$1 AND id=$2",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_optional(&self.pool)
        .await?;
        let (workspace_slug, workspace_name) = workspace_row
            .map(|(slug, name)| (Some(slug), Some(name)))
            .unwrap_or((None, None));

        let mut enriched = self
            .enrich_key_views(scope, vec![key])
            .await?
            .into_iter()
            .next()
            .ok_or(StoreError::Unauthorized)?;
        let obj = enriched.as_object_mut().ok_or(StoreError::Unauthorized)?;
        let name = obj.remove("name").unwrap_or(serde_json::Value::Null);
        let allowed_models = obj
            .remove("allowed_models")
            .unwrap_or(serde_json::Value::Null);
        let expires_at_ms = obj
            .remove("expires_at_ms")
            .unwrap_or(serde_json::Value::Null);
        let last_used_at_ms = obj
            .remove("last_used_at_ms")
            .unwrap_or(serde_json::Value::Null);
        let revoked = obj.remove("revoked").unwrap_or(serde_json::Value::Null);
        let expired = obj.remove("expired").unwrap_or(serde_json::Value::Null);
        let spending_limits: Vec<serde_json::Value> = obj
            .remove("spending_limits")
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .map(|mut item| {
                if let Some(item_obj) = item.as_object_mut() {
                    item_obj.remove("revision");
                }
                item
            })
            .collect();
        let unit_spending_limit = obj
            .remove("unit_spending_limit")
            .unwrap_or(serde_json::Value::Null);
        let rpm_policy = obj.remove("request_rate_limit");
        let tpm_policy = obj.remove("token_rate_limit");
        let concurrency_policy = obj.remove("concurrency_limit");
        let usage_window = obj
            .remove("token_usage_window")
            .unwrap_or(serde_json::Value::Null);
        let ip_policy = obj.remove("ip_policy");

        let requests_per_minute = rpm_policy
            .as_ref()
            .and_then(|v| v.get("requests_per_minute"))
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let tokens_per_minute = tpm_policy
            .as_ref()
            .and_then(|v| v.get("tokens_per_minute"))
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let max_concurrent_requests = concurrency_policy
            .as_ref()
            .and_then(|v| v.get("max_concurrent_requests"))
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        let active_requests = concurrency_policy
            .as_ref()
            .and_then(|v| v.get("active_requests"))
            .cloned()
            .unwrap_or_else(|| serde_json::json!(0));
        let allowed_cidrs = ip_policy
            .as_ref()
            .and_then(|v| v.get("allowed_cidrs"))
            .cloned()
            .unwrap_or(serde_json::Value::Null);

        Ok(serde_json::json!({
            "object": "api_key",
            "invocation_allowed": self.key_invocation_allowed(principal).await?,
            "invocation_protocols": self.key_invocation_protocols(principal).await?,
            "management_capabilities": self.agent_key_capabilities(scope, id).await?,
            "label": name,
            "workspace_slug": workspace_slug,
            "workspace_name": workspace_name,
            "allowed_models": allowed_models,
            "expires_at_ms": expires_at_ms,
            "last_used_at_ms": last_used_at_ms,
            "revoked": revoked,
            "expired": expired,
            "spending_limits": spending_limits,
            "unit_spending_limit": unit_spending_limit,
            "rate_limits": {
                "requests_per_minute": requests_per_minute,
                "tokens_per_minute": tokens_per_minute,
                "max_concurrent_requests": max_concurrent_requests,
                "active_requests": active_requests,
            },
            "usage_window": usage_window,
            "allowed_cidrs": allowed_cidrs,
        }))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyRateLimitSnapshot {
    pub requests_per_minute: Option<i64>,
    pub remaining_requests: Option<i64>,
    pub reset_requests_seconds: Option<i64>,
    pub tokens_per_minute: Option<i64>,
    pub remaining_tokens: Option<i64>,
    pub reset_tokens_seconds: Option<i64>,
    pub max_concurrent_requests: Option<i64>,
    pub remaining_concurrency: Option<i64>,
}

impl Store {
    /// Lightweight snapshot of configured RPM/TPM/concurrency limits and
    /// remaining headroom for HTTP `x-ratelimit-*` headers. Returns `Ok(None)`
    /// immediately when the key has no configured rate or concurrency limits.
    pub async fn key_rate_limit_snapshot(
        &self,
        scope: TenantScope,
        key_id: Uuid,
    ) -> Result<Option<KeyRateLimitSnapshot>, StoreError> {
        type KeyRateLimitPolicyRow = (Uuid, Option<i64>, Option<i64>, Option<i64>);
        let policy: Option<KeyRateLimitPolicyRow> = sqlx::query_as(
            "SELECT k.spending_root_id, rpm.requests_per_minute, tpm.tokens_per_minute, conc.max_concurrent_requests \
             FROM api_keys k \
             LEFT JOIN key_request_rate_limits rpm ON rpm.spending_root_id=k.spending_root_id \
             LEFT JOIN key_token_rate_limits tpm ON tpm.spending_root_id=k.spending_root_id \
             LEFT JOIN key_concurrency_limits conc ON conc.spending_root_id=k.spending_root_id \
             WHERE k.organization_id=$1 AND k.project_id=$2 AND k.id=$3",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(key_id)
        .fetch_optional(&self.pool)
        .await?;
        let Some((root_id, rpm, tpm, max_conc)) = policy else {
            return Ok(None);
        };
        if rpm.is_none() && tpm.is_none() && max_conc.is_none() {
            return Ok(None);
        }
        let mut snapshot = KeyRateLimitSnapshot {
            requests_per_minute: rpm,
            tokens_per_minute: tpm,
            max_concurrent_requests: max_conc,
            ..KeyRateLimitSnapshot::default()
        };
        if let Some(limit) = rpm {
            let (used, reset_secs): (i64, Option<i64>) = sqlx::query_as(
                "WITH as_of AS (SELECT statement_timestamp() AS ts) \
                 SELECT count(a.id)::bigint, \
                        CEIL(EXTRACT(EPOCH FROM (MIN(a.dispatched_at) + interval '60 seconds' - as_of.ts)))::bigint \
                 FROM api_keys k \
                 CROSS JOIN as_of \
                 JOIN attempts a ON a.api_key_id=k.id \
                 WHERE k.spending_root_id=$1 \
                   AND a.dispatched_at > as_of.ts - interval '60 seconds' \
                   AND a.dispatched_at <= as_of.ts \
                 GROUP BY as_of.ts",
            )
            .bind(root_id)
            .fetch_optional(&self.pool)
            .await?
            .unwrap_or((0, None));
            snapshot.remaining_requests = Some((limit - used).max(0));
            snapshot.reset_requests_seconds = Some(reset_secs.unwrap_or(60).clamp(1, 60));
        }
        if let Some(limit) = tpm {
            let row: (Option<i64>, i64) = sqlx::query_as(
                "WITH as_of AS (SELECT statement_timestamp() AS ts), \
                 root_keys AS MATERIALIZED (SELECT id FROM api_keys WHERE spending_root_id=$1), \
                 known AS ( \
                     SELECT COALESCE(sum(a.prompt_tokens::bigint + a.completion_tokens::bigint), 0)::bigint AS tokens \
                     FROM root_keys k CROSS JOIN as_of JOIN attempts a ON a.api_key_id=k.id \
                     WHERE a.dispatched_at IS NOT NULL \
                       AND a.execution='confirmed_completed' \
                       AND a.usage_confidence='provider_reported' \
                       AND a.prompt_tokens IS NOT NULL AND a.completion_tokens IS NOT NULL \
                       AND a.completed_at > as_of.ts - interval '60 seconds' \
                 ), \
                 pending AS ( \
                     SELECT COALESCE(sum(b.token_bound::bigint), 0)::bigint AS tokens, \
                            count(*) FILTER (WHERE b.token_bound IS NULL)::bigint AS unbounded \
                     FROM root_keys k CROSS JOIN as_of JOIN attempts a ON a.api_key_id=k.id \
                     LEFT JOIN key_attempt_token_bounds b ON b.attempt_id=a.id \
                     LEFT JOIN request_failures rf ON rf.attempt_id=a.id \
                     LEFT JOIN request_timings rt ON rt.attempt_id=a.id \
                     WHERE a.dispatched_at IS NOT NULL \
                       AND a.execution<>'confirmed_not_executed' \
                       AND NOT (a.execution='confirmed_completed' AND a.usage_confidence='provider_reported' AND a.prompt_tokens IS NOT NULL AND a.completion_tokens IS NOT NULL) \
                       AND NOT (rf.attempt_id IS NOT NULL AND niu_request_failure_releases_tpm_immediately(rf.kind, rf.upstream_http_status, rf.transport_phase)) \
                       AND (COALESCE(a.completed_at, rf.recorded_at, CASE WHEN rf.attempt_id IS NOT NULL THEN a.dispatched_at + (COALESCE(rt.total_ms, 0) * interval '1 millisecond') END) IS NULL \
                            OR COALESCE(a.completed_at, rf.recorded_at, CASE WHEN rf.attempt_id IS NOT NULL THEN a.dispatched_at + (COALESCE(rt.total_ms, 0) * interval '1 millisecond') END) > as_of.ts - interval '60 seconds') \
                 ) \
                 SELECT CASE WHEN pending.unbounded = 0 THEN known.tokens + pending.tokens ELSE NULL END, pending.unbounded \
                 FROM known, pending",
            )
            .bind(root_id)
            .fetch_one(&self.pool)
            .await?;
            if let Some(committed) = row.0 {
                snapshot.remaining_tokens = Some((limit - committed).max(0));
            }
            snapshot.reset_tokens_seconds = Some(60);
        }
        if let Some(limit) = max_conc {
            let active: i64 = sqlx::query_scalar(
                "SELECT count(*)::bigint \
                 FROM api_keys k \
                 JOIN attempts a ON a.api_key_id=k.id \
                 WHERE k.spending_root_id=$1 \
                   AND a.dispatched_at IS NOT NULL \
                   AND a.execution='may_have_executed' \
                   AND a.completed_at IS NULL \
                   AND NOT EXISTS(SELECT 1 FROM request_failures rf WHERE rf.attempt_id=a.id AND rf.kind<>'response_stream_cancelled')",
            )
            .bind(root_id)
            .fetch_one(&self.pool)
            .await?;
            snapshot.remaining_concurrency = Some((limit - active).max(0));
        }
        Ok(Some(snapshot))
    }

    pub async fn key_invocation_allowed(&self, principal: &Principal) -> Result<bool, StoreError> {
        sqlx::query_scalar("SELECT invocation_allowed FROM api_keys WHERE id=$1 AND organization_id=$2 AND project_id=$3 AND revoked_at IS NULL AND expires_at>clock_timestamp()")
            .bind(principal.key_id()).bind(principal.scope().organization_id).bind(principal.scope().project_id)
            .fetch_optional(&self.pool).await?.ok_or(StoreError::Unauthorized)
    }

    pub async fn key_invocation_protocols(
        &self,
        principal: &Principal,
    ) -> Result<Vec<String>, StoreError> {
        sqlx::query_scalar("SELECT invocation_protocols FROM api_keys WHERE id=$1 AND organization_id=$2 AND project_id=$3 AND revoked_at IS NULL AND expires_at>clock_timestamp()")
            .bind(principal.key_id()).bind(principal.scope().organization_id).bind(principal.scope().project_id)
            .fetch_optional(&self.pool).await?.ok_or(StoreError::Unauthorized)
    }

    /// Unified console key detail view combining metadata, spending limits,
    /// rate/concurrency limits, token window, and IP policy.
    pub async fn key_detail(
        &self,
        scope: TenantScope,
        id: Uuid,
    ) -> Result<Option<serde_json::Value>, StoreError> {
        let key: Option<KeyView> = sqlx::query_as(
            "SELECT k.id,k.slug,k.revision,k.name,k.allowed_models,k.invocation_allowed,k.invocation_protocols,CASE WHEN isfinite(k.expires_at) THEN floor(extract(epoch FROM k.expires_at)*1000)::bigint END AS expires_at_ms,(SELECT floor(extract(epoch FROM a.dispatched_at)*1000)::bigint FROM attempts a WHERE a.organization_id=k.organization_id AND a.project_id=k.project_id AND a.api_key_id=k.id AND a.dispatched_at IS NOT NULL ORDER BY a.dispatched_at DESC LIMIT 1) AS last_used_at_ms,k.revoked_at IS NOT NULL AS revoked,k.expires_at <= transaction_timestamp() AS expired FROM api_keys k WHERE k.organization_id=$1 AND k.project_id=$2 AND k.id=$3",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        let Some(key) = key else {
            return Ok(None);
        };
        Ok(self
            .enrich_key_views(scope, vec![key])
            .await?
            .into_iter()
            .next())
    }

    async fn enrich_key_views(
        &self,
        scope: TenantScope,
        keys: Vec<KeyView>,
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let key_ids: Vec<Uuid> = keys.iter().map(|k| k.id).collect();
        let mut snapshot = self.begin_bounded_financial_snapshot().await?;
        let rows = sqlx::query(
            "WITH as_of AS (
                SELECT statement_timestamp() AS ts
            ),
            selected_keys AS (
                SELECT sel.ord, k.id, k.spending_root_id, k.organization_id
                FROM unnest($3::uuid[]) WITH ORDINALITY AS sel(id, ord)
                JOIN api_keys k ON k.organization_id=$1 AND k.project_id=$2 AND k.id=sel.id
            ),
            distinct_roots AS MATERIALIZED (
                SELECT DISTINCT spending_root_id, organization_id
                FROM selected_keys
            ),
            root_keys AS MATERIALIZED (
                SELECT dr.spending_root_id, k.organization_id, k.project_id, k.id
                FROM distinct_roots dr
                JOIN api_keys k ON k.spending_root_id=dr.spending_root_id
            ),
            root_attempts AS MATERIALIZED (
                SELECT k.spending_root_id, k.organization_id, k.project_id, a.id AS attempt_id
                FROM root_keys k
                JOIN attempts a
                  ON a.api_key_id=k.id
                 AND a.organization_id=k.organization_id
                 AND a.project_id=k.project_id
                UNION
                SELECT k.spending_root_id, k.organization_id, k.project_id, a.id AS attempt_id
                FROM root_keys k
                JOIN inspected_guardrail_bindings b ON b.key_id=k.id
                JOIN attempts a
                  ON a.id=b.attempt_id
                 AND a.organization_id=k.organization_id
                 AND a.project_id=k.project_id
                UNION
                SELECT k.spending_root_id, k.organization_id, k.project_id, a.id AS attempt_id
                FROM root_keys k
                JOIN gateway_retry_policies rp ON rp.key_id=k.id
                JOIN attempts a
                  ON a.operation_id=rp.operation_id
                 AND a.organization_id=k.organization_id
                 AND a.project_id=k.project_id
            ),
            org_accounts AS MATERIALIZED (
                SELECT a.id, a.organization_id, a.currency
                FROM customer_balance_accounts a
                WHERE a.organization_id=$1
            ),
            money_charges AS MATERIALIZED (
                SELECT ra.spending_root_id, e.account_id, -SUM(e.amount_nanos)::numeric AS amount
                FROM root_attempts ra
                JOIN customer_balance_entries e ON e.attempt_id=ra.attempt_id
                JOIN org_accounts oa ON oa.id=e.account_id
                WHERE e.kind='charge'
                GROUP BY ra.spending_root_id, e.account_id
            ),
            money_refunds AS MATERIALIZED (
                SELECT ra.spending_root_id, c.account_id, SUM(r.amount_nanos)::numeric AS amount
                FROM root_attempts ra
                JOIN customer_balance_entries c ON c.attempt_id=ra.attempt_id
                JOIN org_accounts oa ON oa.id=c.account_id
                JOIN customer_balance_entries r ON r.reverses_entry_id=c.id
                WHERE c.kind='charge'
                  AND r.account_id=c.account_id
                  AND r.kind='refund'
                GROUP BY ra.spending_root_id, c.account_id
            ),
            money_reserved AS MATERIALIZED (
                SELECT ra.spending_root_id,
                       r.account_id,
                       SUM(GREATEST(r.amount_nanos, COALESCE(m.amount_nanos, 0)))::numeric AS amount
                FROM root_attempts ra
                CROSS JOIN as_of
                JOIN customer_balance_reservations r ON r.attempt_id=ra.attempt_id
                JOIN org_accounts oa ON oa.id=r.account_id
                LEFT JOIN customer_media_charges m ON m.attempt_id=r.attempt_id
                WHERE r.released_at IS NULL
                  AND NOT EXISTS(SELECT 1 FROM customer_balance_entries e WHERE e.attempt_id=r.attempt_id AND e.kind='charge')
                  AND NOT niu_text_reservation_expired_or_cancelled(r.attempt_id, r.created_at, as_of.ts)
                GROUP BY ra.spending_root_id, r.account_id
            ),
            root_spending_limits AS MATERIALIZED (
                SELECT
                    r.spending_root_id,
                    COALESCE(
                        jsonb_agg(
                            jsonb_build_object(
                                'currency', a.currency,
                                'limit_nanos', l.limit_nanos::text,
                                'revision', l.revision::text,
                                'committed_nanos', (
                                    COALESCE(mc.amount, 0) - COALESCE(mr.amount, 0) + COALESCE(mres.amount, 0)
                                )::text,
                                'remaining_nanos', CASE
                                    WHEN l.limit_nanos IS NULL THEN NULL
                                    ELSE GREATEST(
                                        l.limit_nanos::numeric - (
                                            COALESCE(mc.amount, 0) - COALESCE(mr.amount, 0) + COALESCE(mres.amount, 0)
                                        ),
                                        0
                                    )::text
                                END
                            )
                            ORDER BY a.currency
                        ) FILTER (WHERE a.id IS NOT NULL),
                        '[]'::jsonb
                    ) AS spending_limits
                FROM distinct_roots r
                LEFT JOIN org_accounts a ON a.organization_id=r.organization_id
                LEFT JOIN customer_key_spending_limits l ON l.spending_root_id=r.spending_root_id AND l.account_id=a.id
                LEFT JOIN money_charges mc ON mc.spending_root_id=r.spending_root_id AND mc.account_id=a.id
                LEFT JOIN money_refunds mr ON mr.spending_root_id=r.spending_root_id AND mr.account_id=a.id
                LEFT JOIN money_reserved mres ON mres.spending_root_id=r.spending_root_id AND mres.account_id=a.id
                GROUP BY r.spending_root_id
            ),
            latest_unit_definition AS MATERIALIZED (
                SELECT jsonb_build_object(
                    'definition_revision', d.revision::text,
                    'name', d.name,
                    'display_precision', d.display_precision,
                    'atoms_per_unit', '1000000000'
                ) AS unit_json
                FROM customer_unit_definitions d
                ORDER BY d.revision DESC
                LIMIT 1
            ),
            unit_charged AS MATERIALIZED (
                SELECT ra.spending_root_id, SUM(s.charged_atoms)::numeric AS amount
                FROM root_attempts ra
                JOIN customer_unit_reservations r ON r.attempt_id=ra.attempt_id
                JOIN customer_unit_resolutions s ON s.attempt_id=r.attempt_id
                WHERE ra.organization_id=$1
                  AND ra.project_id=$2
                  AND r.organization_id=$1
                  AND r.project_id=$2
                  AND s.kind='charge'
                GROUP BY ra.spending_root_id
            ),
            unit_restored AS MATERIALIZED (
                SELECT ra.spending_root_id, SUM(rest.end_atom-rest.first_atom)::numeric AS amount
                FROM root_attempts ra
                JOIN customer_unit_reservations r ON r.attempt_id=ra.attempt_id
                JOIN customer_unit_resolutions s ON s.attempt_id=r.attempt_id
                JOIN customer_unit_restorations rest ON rest.attempt_id=s.attempt_id
                WHERE ra.organization_id=$1
                  AND ra.project_id=$2
                  AND r.organization_id=$1
                  AND r.project_id=$2
                  AND s.kind='charge'
                GROUP BY ra.spending_root_id
            ),
            unit_pending AS MATERIALIZED (
                SELECT ra.spending_root_id,
                       SUM(GREATEST(
                           r.maximum_atoms::numeric + COALESCE(e.additional_atoms, 0),
                           COALESCE(c.charged_atoms, mc.charged_atoms, 0)::numeric
                       )) AS amount
                FROM root_attempts ra
                CROSS JOIN as_of
                JOIN customer_unit_reservations r ON r.attempt_id=ra.attempt_id
                LEFT JOIN customer_unit_reservation_extensions e ON e.attempt_id=r.attempt_id
                LEFT JOIN customer_unit_text_charges c ON c.attempt_id=r.attempt_id
                LEFT JOIN customer_unit_media_charges mc ON mc.attempt_id=r.attempt_id
                WHERE ra.organization_id=$1
                  AND ra.project_id=$2
                  AND r.organization_id=$1
                  AND r.project_id=$2
                  AND NOT EXISTS(SELECT 1 FROM customer_unit_resolutions s WHERE s.attempt_id=r.attempt_id)
                  AND NOT niu_text_reservation_expired_or_cancelled(r.attempt_id, r.created_at, as_of.ts)
                GROUP BY ra.spending_root_id
            ),
            active_requests_by_root AS MATERIALIZED (
                SELECT k.spending_root_id, count(*)::bigint AS active_requests
                FROM root_keys k
                CROSS JOIN as_of
                JOIN attempts a ON a.api_key_id=k.id
                WHERE a.dispatched_at IS NOT NULL
                  AND a.execution='may_have_executed'
                  AND a.completed_at IS NULL
                  AND a.dispatched_at > as_of.ts - interval '10 minutes'
                  AND NOT EXISTS(SELECT 1 FROM request_failures rf WHERE rf.attempt_id=a.id)
                GROUP BY k.spending_root_id
            ),
            token_known AS MATERIALIZED (
                SELECT k.spending_root_id,
                       sum(a.prompt_tokens::numeric + a.completion_tokens::numeric) AS known_tokens
                FROM root_keys k
                CROSS JOIN as_of
                JOIN attempts a ON a.api_key_id=k.id
                WHERE a.dispatched_at IS NOT NULL
                  AND a.execution='confirmed_completed'
                  AND a.usage_confidence='provider_reported'
                  AND a.prompt_tokens IS NOT NULL
                  AND a.completion_tokens IS NOT NULL
                  AND a.completed_at > as_of.ts - interval '60 seconds'
                GROUP BY k.spending_root_id
            ),
            token_pending AS MATERIALIZED (
                SELECT k.spending_root_id,
                       COALESCE(sum(b.token_bound::numeric), 0) AS reserved_tokens,
                       count(*) FILTER (
                           WHERE b.token_bound IS NULL
                             AND rf.attempt_id IS NULL
                             AND COALESCE(a.completed_at, a.dispatched_at) > as_of.ts - interval '60 seconds'
                       )::bigint AS unbounded_requests
                FROM root_keys k
                CROSS JOIN as_of
                JOIN attempts a ON a.api_key_id=k.id
                LEFT JOIN key_attempt_token_bounds b ON b.attempt_id=a.id
                LEFT JOIN request_failures rf ON rf.attempt_id=a.id
                LEFT JOIN request_timings rt ON rt.attempt_id=a.id
                WHERE a.dispatched_at IS NOT NULL
                  AND a.execution<>'confirmed_not_executed'
                  AND NOT (
                      a.execution='confirmed_completed'
                      AND a.usage_confidence='provider_reported'
                      AND a.prompt_tokens IS NOT NULL
                      AND a.completion_tokens IS NOT NULL
                  )
                  AND NOT (
                      rf.attempt_id IS NOT NULL
                      AND niu_request_failure_releases_tpm_immediately(rf.kind, rf.upstream_http_status, rf.transport_phase)
                  )
                  AND (
                      (
                          b.token_bound IS NOT NULL
                          AND (
                              (
                                  COALESCE(
                                      a.completed_at,
                                      rf.recorded_at,
                                      CASE
                                          WHEN rf.attempt_id IS NOT NULL THEN
                                              a.dispatched_at + (COALESCE(rt.total_ms, 0) * interval '1 millisecond')
                                      END
                                  ) IS NULL
                                  AND a.dispatched_at > as_of.ts - interval '10 minutes'
                              )
                              OR COALESCE(
                                  a.completed_at,
                                  rf.recorded_at,
                                  CASE
                                      WHEN rf.attempt_id IS NOT NULL THEN
                                          a.dispatched_at + (COALESCE(rt.total_ms, 0) * interval '1 millisecond')
                                  END
                              ) > as_of.ts - interval '60 seconds'
                          )
                      )
                      OR (
                          b.token_bound IS NULL
                          AND rf.attempt_id IS NULL
                          AND COALESCE(a.completed_at, a.dispatched_at) > as_of.ts - interval '60 seconds'
                      )
                  )
                GROUP BY k.spending_root_id
            ),
            token_window AS MATERIALIZED (
                SELECT k.spending_root_id,
                       count(a.id)::bigint AS requests,
                       count(a.id) FILTER(WHERE a.usage_confidence='provider_reported' AND a.prompt_tokens IS NOT NULL AND a.completion_tokens IS NOT NULL)::bigint AS known_usage_requests,
                       count(a.id) FILTER(WHERE a.usage_confidence IS DISTINCT FROM 'provider_reported' OR a.prompt_tokens IS NULL OR a.completion_tokens IS NULL)::bigint AS unknown_usage_requests,
                       COALESCE(sum(a.prompt_tokens) FILTER(WHERE a.usage_confidence='provider_reported' AND a.prompt_tokens IS NOT NULL AND a.completion_tokens IS NOT NULL), 0)::text AS known_prompt_tokens,
                       COALESCE(sum(a.completion_tokens) FILTER(WHERE a.usage_confidence='provider_reported' AND a.prompt_tokens IS NOT NULL AND a.completion_tokens IS NOT NULL), 0)::text AS known_completion_tokens
                FROM root_keys k
                CROSS JOIN as_of
                JOIN attempts a ON a.api_key_id=k.id
                WHERE a.dispatched_at > as_of.ts - interval '60 seconds'
                  AND a.dispatched_at <= as_of.ts
                GROUP BY k.spending_root_id
            ),
            root_policies AS MATERIALIZED (
                SELECT
                    r.spending_root_id,
                    COALESCE(rsl.spending_limits, '[]'::jsonb) AS spending_limits,
                    jsonb_build_object(
                        'unit', (SELECT unit_json FROM latest_unit_definition),
                        'limit_atoms', ukl.limit_atoms::text,
                        'revision', ukl.revision::text,
                        'definition_revision', ukl.definition_revision::text,
                        'committed_atoms', unit_committed.committed::text,
                        'remaining_atoms', CASE
                            WHEN ukl.limit_atoms IS NULL THEN NULL
                            ELSE GREATEST(ukl.limit_atoms::numeric - unit_committed.committed, 0)::text
                        END
                    ) AS unit_spending_limit,
                    jsonb_build_object('allowed_cidrs', ip.allowed_cidrs, 'revision', ip.revision::text) AS ip_policy,
                    jsonb_build_object('requests_per_minute', rpm.requests_per_minute, 'revision', rpm.revision::text) AS request_rate_limit,
                    jsonb_build_object(
                        'max_concurrent_requests', conc.max_concurrent_requests,
                        'revision', conc.revision::text,
                        'active_requests', COALESCE(ar.active_requests, 0)
                    ) AS concurrency_limit,
                    jsonb_build_object(
                        'tokens_per_minute', tpm.tokens_per_minute,
                        'revision', tpm.revision::text,
                        'snapshot_at', as_of.ts,
                        'known_tokens', COALESCE(tk.known_tokens, 0)::text,
                        'reserved_tokens', COALESCE(tp.reserved_tokens, 0)::text,
                        'unbounded_requests', COALESCE(tp.unbounded_requests, 0),
                        'committed_tokens', CASE
                            WHEN COALESCE(tp.unbounded_requests, 0)=0
                            THEN (COALESCE(tk.known_tokens, 0) + COALESCE(tp.reserved_tokens, 0))::text
                        END
                    ) AS token_rate_limit,
                    jsonb_build_object(
                        'window_seconds', 60,
                        'window_end', as_of.ts,
                        'requests', COALESCE(tw.requests, 0),
                        'known_usage_requests', COALESCE(tw.known_usage_requests, 0),
                        'unknown_usage_requests', COALESCE(tw.unknown_usage_requests, 0),
                        'known_prompt_tokens', COALESCE(tw.known_prompt_tokens, '0'),
                        'known_completion_tokens', COALESCE(tw.known_completion_tokens, '0')
                    ) AS token_usage_window
                FROM distinct_roots r
                CROSS JOIN as_of
                LEFT JOIN root_spending_limits rsl ON rsl.spending_root_id=r.spending_root_id
                LEFT JOIN customer_unit_key_spending_limits ukl ON ukl.organization_id=r.organization_id AND ukl.project_id=$2 AND ukl.spending_root_id=r.spending_root_id
                LEFT JOIN unit_charged uc ON uc.spending_root_id=r.spending_root_id
                LEFT JOIN unit_restored ur ON ur.spending_root_id=r.spending_root_id
                LEFT JOIN unit_pending up ON up.spending_root_id=r.spending_root_id
                CROSS JOIN LATERAL (
                    SELECT (COALESCE(uc.amount, 0) - COALESCE(ur.amount, 0) + COALESCE(up.amount, 0))::numeric AS committed
                ) unit_committed
                LEFT JOIN key_ip_policies ip ON ip.spending_root_id=r.spending_root_id
                LEFT JOIN key_request_rate_limits rpm ON rpm.spending_root_id=r.spending_root_id
                LEFT JOIN key_concurrency_limits conc ON conc.spending_root_id=r.spending_root_id
                LEFT JOIN active_requests_by_root ar ON ar.spending_root_id=r.spending_root_id
                LEFT JOIN key_token_rate_limits tpm ON tpm.spending_root_id=r.spending_root_id
                LEFT JOIN token_known tk ON tk.spending_root_id=r.spending_root_id
                LEFT JOIN token_pending tp ON tp.spending_root_id=r.spending_root_id
                LEFT JOIN token_window tw ON tw.spending_root_id=r.spending_root_id
            )
            SELECT
                sk.id,
                rp.spending_limits,
                rp.unit_spending_limit,
                rp.ip_policy,
                rp.request_rate_limit,
                rp.concurrency_limit,
                rp.token_rate_limit,
                rp.token_usage_window
            FROM selected_keys sk
            JOIN root_policies rp ON rp.spending_root_id=sk.spending_root_id
            ORDER BY sk.ord",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(&key_ids)
        .fetch_all(&mut *snapshot)
        .await?;
        crate::commit_tx(snapshot).await?;

        let mut by_id: std::collections::HashMap<Uuid, sqlx::postgres::PgRow> = rows
            .into_iter()
            .map(|row| (row.get::<Uuid, _>("id"), row))
            .collect();

        let mut details = Vec::with_capacity(keys.len());
        for key in keys {
            let (
                spending_limits,
                unit_spending_limit,
                ip_policy,
                request_rate_limit,
                concurrency_limit,
                token_rate_limit,
                token_usage_window,
            ) = if let Some(row) = by_id.remove(&key.id) {
                (
                    row.try_get::<serde_json::Value, _>("spending_limits")?,
                    row.try_get::<serde_json::Value, _>("unit_spending_limit")?,
                    row.try_get::<serde_json::Value, _>("ip_policy")?,
                    row.try_get::<serde_json::Value, _>("request_rate_limit")?,
                    row.try_get::<serde_json::Value, _>("concurrency_limit")?,
                    row.try_get::<serde_json::Value, _>("token_rate_limit")?,
                    row.try_get::<Option<serde_json::Value>, _>("token_usage_window")?
                        .unwrap_or(serde_json::Value::Null),
                )
            } else {
                (
                    serde_json::json!([]),
                    serde_json::Value::Null,
                    serde_json::json!({"allowed_cidrs": null, "revision": null}),
                    serde_json::json!({"requests_per_minute": null, "revision": null}),
                    serde_json::json!({"max_concurrent_requests": null, "revision": null, "active_requests": 0}),
                    serde_json::json!({"tokens_per_minute": null, "revision": null}),
                    serde_json::Value::Null,
                )
            };
            details.push(serde_json::json!({
                "id": key.id,
                "slug": key.slug,
                "revision": key.revision,
                "name": key.name,
                "allowed_models": key.allowed_models,
                "invocation_allowed": key.invocation_allowed,
                "invocation_protocols": key.invocation_protocols,
                "expires_at_ms": key.expires_at_ms,
                "last_used_at_ms": key.last_used_at_ms,
                "revoked": key.revoked,
                "expired": key.expired,
                "spending_limits": spending_limits,
                "unit_spending_limit": unit_spending_limit,
                "ip_policy": ip_policy,
                "request_rate_limit": request_rate_limit,
                "concurrency_limit": concurrency_limit,
                "token_rate_limit": token_rate_limit,
                "token_usage_window": token_usage_window,
            }));
        }
        Ok(details)
    }

    /// Resolve current access for a saved video query without reusing a revoked secret.
    /// Only the original rotation lineage, tenant and model grant can authorize recovery.
    pub async fn media_recovery_key(
        &self,
        scope: TenantScope,
        attempt: Uuid,
    ) -> Result<Principal, StoreError> {
        let key: Uuid = sqlx::query_scalar("SELECT current.id FROM attempts a JOIN api_keys original ON original.id=a.api_key_id JOIN api_keys current ON current.spending_root_id=original.spending_root_id AND current.organization_id=a.organization_id AND current.project_id=a.project_id JOIN media_jobs job ON job.attempt_id=a.id WHERE a.organization_id=$1 AND a.project_id=$2 AND a.id=$3 AND a.dispatched_at IS NOT NULL AND current.revoked_at IS NULL AND current.expires_at>clock_timestamp() AND ('*'=ANY(current.allowed_models) OR a.resource_id=ANY(current.allowed_models)) ORDER BY (current.id=original.id) DESC,current.created_at DESC,current.id LIMIT 1")
            .bind(scope.organization_id).bind(scope.project_id).bind(attempt).fetch_optional(&self.pool).await?.ok_or(StoreError::Unauthorized)?;
        self.dashboard_key(scope, key).await
    }

    pub async fn list_keys(&self, scope: TenantScope) -> Result<Vec<KeyView>, StoreError> {
        self.key_directory_selection(scope, None, None, None).await
    }

    pub async fn list_key_details(
        &self,
        scope: TenantScope,
    ) -> Result<Vec<serde_json::Value>, StoreError> {
        let keys = self.list_keys(scope).await?;
        self.enrich_key_views(scope, keys).await
    }

    pub async fn key_detail_directory_page(
        &self,
        scope: TenantScope,
        after: Option<Uuid>,
        limit: u16,
        active: Option<bool>,
    ) -> Result<(Vec<serde_json::Value>, Option<Uuid>), StoreError> {
        let (keys, next) = self.key_directory_page(scope, after, limit, active).await?;
        let details = self.enrich_key_views(scope, keys).await?;
        Ok((details, next))
    }

    /// Bounded keyset page; cursor lookup and rows share a tenant-scoped snapshot.
    pub async fn key_directory_page(
        &self,
        scope: TenantScope,
        after: Option<Uuid>,
        limit: u16,
        active: Option<bool>,
    ) -> Result<(Vec<KeyView>, Option<Uuid>), StoreError> {
        if !(1..=100).contains(&limit) {
            return Err(StoreError::InvalidKey);
        }
        let mut rows = self
            .key_directory_selection(scope, after, Some(i64::from(limit) + 1), active)
            .await?;
        let more = rows.len() > usize::from(limit);
        rows.truncate(usize::from(limit));
        let next = if more {
            rows.last().map(|row| row.id)
        } else {
            None
        };
        Ok((rows, next))
    }

    async fn key_directory_selection(
        &self,
        scope: TenantScope,
        after: Option<Uuid>,
        limit: Option<i64>,
        active: Option<bool>,
    ) -> Result<Vec<KeyView>, StoreError> {
        let mut snapshot = self.begin_bounded_read_snapshot().await?;
        let cursor: Option<(String, Uuid)> = if let Some(id) = after {
            Some(sqlx::query_as("SELECT created_at::text,id FROM api_keys WHERE organization_id=$1 AND project_id=$2 AND id=$3")
                .bind(scope.organization_id).bind(scope.project_id).bind(id)
                .fetch_optional(&mut *snapshot).await?.ok_or(StoreError::Conflict)?)
        } else {
            None
        };
        let mut query = sqlx::QueryBuilder::<sqlx::Postgres>::new(
            "SELECT k.id,k.slug,k.revision,k.name,k.allowed_models,k.invocation_allowed,k.invocation_protocols,CASE WHEN isfinite(k.expires_at) THEN floor(extract(epoch FROM k.expires_at)*1000)::bigint END AS expires_at_ms,floor(extract(epoch FROM activity.dispatched_at)*1000)::bigint AS last_used_at_ms,k.revoked_at IS NOT NULL AS revoked,k.expires_at <= transaction_timestamp() AS expired FROM (SELECT id,slug,revision,name,allowed_models,invocation_allowed,invocation_protocols,expires_at,revoked_at,organization_id,project_id,created_at FROM api_keys k",
        );
        query
            .push(" WHERE k.organization_id=")
            .push_bind(scope.organization_id)
            .push(" AND k.project_id=")
            .push_bind(scope.project_id);
        if let Some((created, id)) = cursor {
            query
                .push(" AND (k.created_at,k.id)>(")
                .push_bind(created)
                .push("::timestamptz,")
                .push_bind(id)
                .push(")");
        }
        if let Some(active) = active {
            query
                .push(" AND (k.revoked_at IS NULL AND k.expires_at > transaction_timestamp()) = ")
                .push_bind(active);
        }
        query.push(" ORDER BY k.created_at,k.id");
        if let Some(limit) = limit {
            query.push(" LIMIT ").push_bind(limit);
        }
        // Select the page before looking up dispatch activity. Otherwise PostgreSQL
        // can probe attempts for every workspace key before the final sort/limit.
        query.push(") k LEFT JOIN LATERAL (SELECT a.dispatched_at FROM attempts a WHERE a.organization_id=k.organization_id AND a.project_id=k.project_id AND a.api_key_id=k.id AND a.dispatched_at IS NOT NULL ORDER BY a.dispatched_at DESC LIMIT 1) activity ON true ORDER BY k.created_at,k.id");
        let rows = query.build_query_as().fetch_all(&mut *snapshot).await?;
        crate::commit_tx(snapshot).await?;
        Ok(rows)
    }

    /// Edit metadata without replacing the secret or extending its expiration.
    /// The lock also serializes edits with dispatch admission and revocation.
    pub async fn update_key_metadata(
        &self,
        scope: TenantScope,
        id: Uuid,
        name: &str,
        models: &[String],
        expected_revision: i64,
        actor: &str,
    ) -> Result<i64, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let next = Self::update_key_metadata_in_tx(
            &mut tx,
            scope,
            id,
            name,
            models,
            expected_revision,
            actor,
        )
        .await?;
        crate::commit_tx(tx).await?;
        self.hot_cache.invalidate_auth_key(id);
        Ok(next)
    }

    pub(crate) async fn update_key_metadata_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        id: Uuid,
        name: &str,
        models: &[String],
        expected_revision: i64,
        actor: &str,
    ) -> Result<i64, StoreError> {
        let name = name.trim();
        if name.is_empty()
            || name.len() > 200
            || models.is_empty()
            || models.iter().any(|m| m.is_empty() || m.len() > 200)
            || (models.iter().any(|m| m == "*") && models.len() != 1)
            || expected_revision < 1
        {
            return Err(StoreError::InvalidKey);
        }
        let row = sqlx::query("SELECT name,allowed_models,revision FROM api_keys WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND revoked_at IS NULL AND expires_at > clock_timestamp() FOR UPDATE")
            .bind(scope.organization_id).bind(scope.project_id).bind(id)
            .fetch_optional(&mut **tx).await?.ok_or(StoreError::Conflict)?;
        let revision: i64 = row.get("revision");
        if revision != expected_revision {
            return Err(StoreError::Conflict);
        }
        let previous_name: String = row.get("name");
        let previous_models: Vec<String> = row.get("allowed_models");
        if previous_name == name && previous_models == models {
            return Ok(revision);
        }
        sqlx::query(
            "UPDATE api_keys SET name=$1,allowed_models=$2,revision=revision+1 WHERE id=$3",
        )
        .bind(name)
        .bind(models)
        .bind(id)
        .execute(&mut **tx)
        .await?;
        sqlx::query("INSERT INTO key_audit_events (id,organization_id,project_id,key_id,action,actor,previous_metadata,updated_metadata) VALUES ($1,$2,$3,$4,'updated',$5,$6,$7)")
            .bind(Uuid::new_v4()).bind(scope.organization_id).bind(scope.project_id).bind(id).bind(actor)
            .bind(serde_json::json!({"name":previous_name,"allowed_models":previous_models,"revision":revision}))
            .bind(serde_json::json!({"name":name,"allowed_models":models,"revision":revision+1}))
            .execute(&mut **tx).await?;
        Ok(revision + 1)
    }
    /// Rotation revokes the old key and creates its replacement atomically.
    /// Permissions and absolute expiry are preserved; only one racer can win.
    pub async fn rotate_key(&self, scope: TenantScope, old: Uuid) -> Result<IssuedKey, StoreError> {
        self.rotate_key_with_sealer(scope, old, None).await
    }

    pub async fn rotate_key_with_sealer(
        &self,
        scope: TenantScope,
        old: Uuid,
        sealer: Option<&KeySecretSealer<'_>>,
    ) -> Result<IssuedKey, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let issued = Self::rotate_key_in_tx(&mut tx, scope, old, sealer).await?;
        crate::commit_tx(tx).await?;
        self.hot_cache.invalidate_auth_key(old);
        self.hot_cache.invalidate_guardrail_key(scope, old);
        Ok(issued)
    }

    async fn rotate_key_in_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        scope: TenantScope,
        old: Uuid,
        sealer: Option<&KeySecretSealer<'_>>,
    ) -> Result<IssuedKey, StoreError> {
        let id = Uuid::new_v4();
        let token = format!("niu_{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
        let hash = Sha256::digest(token.as_bytes()).to_vec();
        let ciphertext = sealer.map(|seal| seal(id, &token)).transpose()?;
        let changed = sqlx::query("UPDATE api_keys SET revoked_at=clock_timestamp(), token_secret_ciphertext=NULL WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND revoked_at IS NULL AND expires_at > clock_timestamp()")
            .bind(scope.organization_id).bind(scope.project_id).bind(old).execute(&mut **tx).await?.rows_affected();
        if changed != 1 {
            return Err(StoreError::Conflict);
        }
        sqlx::query("INSERT INTO api_keys (id,organization_id,project_id,name,token_hash,token_secret_ciphertext,allowed_models,expires_at,spending_root_id,slug,invocation_allowed,invocation_protocols) SELECT $1,organization_id,project_id,name,$2,$3,allowed_models,expires_at,spending_root_id,slug,invocation_allowed,invocation_protocols FROM api_keys WHERE id=$4")
            .bind(id).bind(hash).bind(ciphertext).bind(old).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO agent_key_capabilities (key_id,capability,authorization_id) SELECT $1,c.capability,c.authorization_id FROM agent_key_capabilities c JOIN api_keys k ON k.id=c.key_id JOIN agent_authorizations a ON a.id=c.authorization_id JOIN admin_operators o ON o.id=a.approved_by WHERE c.key_id=$2 AND k.organization_id=$3 AND k.project_id=$4 AND a.organization_id=k.organization_id AND a.project_id=k.project_id AND o.revoked_at IS NULL AND o.role IN ('owner','admin') AND o.organization_id=k.organization_id AND (o.project_id IS NULL OR o.project_id=k.project_id)")
            .bind(id).bind(old).bind(scope.organization_id).bind(scope.project_id).execute(&mut **tx).await?;
        sqlx::query("UPDATE workspace_event_subscriptions SET issuer_key_id=$1 WHERE organization_id=$2 AND project_id=$3 AND issuer_key_id=$4 AND EXISTS(SELECT 1 FROM agent_key_capabilities WHERE key_id=$1 AND capability='events:write')")
            .bind(id).bind(scope.organization_id).bind(scope.project_id).bind(old).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO key_guardrail_assignments (organization_id,project_id,key_id,policy_revision,mode,assignment_revision) SELECT organization_id,project_id,$1,policy_revision,mode,assignment_revision FROM key_guardrail_assignments WHERE organization_id=$2 AND project_id=$3 AND key_id=$4")
            .bind(id).bind(scope.organization_id).bind(scope.project_id).bind(old).execute(&mut **tx).await?;
        // Record the replacement's inherited assignment at rotation time. The
        // original key's immutable history remains attached to that key.
        sqlx::query("INSERT INTO key_guardrail_assignment_events (organization_id,project_id,key_id,assignment_revision,policy_revision,actor,mode) SELECT organization_id,project_id,key_id,assignment_revision,policy_revision,'system',mode FROM key_guardrail_assignments WHERE organization_id=$1 AND project_id=$2 AND key_id=$3")
            .bind(scope.organization_id).bind(scope.project_id).bind(id).execute(&mut **tx).await?;
        sqlx::query("INSERT INTO key_audit_events (id,organization_id,project_id,key_id,action,replacement_key_id) VALUES ($1,$2,$3,$4,'rotated',$5)")
            .bind(Uuid::new_v4()).bind(scope.organization_id).bind(scope.project_id).bind(old).bind(id).execute(&mut **tx).await?;
        Ok(IssuedKey { id, token })
    }

    /// Idempotent revocation within a trusted administrative tenant scope.
    pub async fn revoke_key(&self, scope: TenantScope, id: Uuid) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let revoked: bool = sqlx::query_scalar("SELECT revoked_at IS NOT NULL FROM api_keys WHERE organization_id=$1 AND project_id=$2 AND id=$3 FOR UPDATE")
            .bind(scope.organization_id).bind(scope.project_id).bind(id).fetch_optional(&mut *tx).await?.ok_or(StoreError::Conflict)?;
        if !revoked {
            sqlx::query(
                "UPDATE api_keys SET revoked_at=clock_timestamp(), token_secret_ciphertext=NULL WHERE id=$1",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
            sqlx::query("INSERT INTO key_audit_events (id,organization_id,project_id,key_id,action) VALUES ($1,$2,$3,$4,'revoked')")
                .bind(Uuid::new_v4()).bind(scope.organization_id).bind(scope.project_id).bind(id).execute(&mut *tx).await?;
        }
        crate::commit_tx(tx).await?;
        self.hot_cache.invalidate_auth_key(id);
        self.hot_cache.invalidate_guardrail_key(scope, id);
        Ok(())
    }

    /// Fetches encrypted API key secret ciphertexts strictly scoped to the
    /// requested active key IDs and atomically records an immutable reveal audit
    /// event for each returned key. Decryption stays in the gateway layer.
    pub async fn reveal_key_secrets(
        &self,
        scope: TenantScope,
        key_ids: &[Uuid],
        actor: &str,
    ) -> Result<std::collections::HashMap<Uuid, Vec<u8>>, StoreError> {
        if key_ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let mut tx = self.begin_bounded_recording().await?;
        let rows: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
            "SELECT id, token_secret_ciphertext FROM api_keys \
             WHERE organization_id = $1 AND project_id = $2 AND id = ANY($3) \
               AND revoked_at IS NULL AND expires_at > clock_timestamp() \
               AND token_secret_ciphertext IS NOT NULL",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .bind(key_ids)
        .fetch_all(&mut *tx)
        .await?;
        for (id, _) in &rows {
            sqlx::query(
                "INSERT INTO key_audit_events (id, organization_id, project_id, key_id, action, actor) \
                 VALUES ($1, $2, $3, $4, 'revealed', $5)",
            )
            .bind(Uuid::new_v4())
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(*id)
            .bind(actor)
            .execute(&mut *tx)
            .await?;
        }
        crate::commit_tx(tx).await?;
        Ok(rows.into_iter().collect())
    }

    /// Clears encrypted revealable key secrets once a key has expired or been
    /// revoked so retired bearer credentials do not linger at rest.
    pub async fn purge_expired_key_secrets(&self) -> Result<u64, StoreError> {
        let mut tx = self.begin_tx().await?;
        let cleared = sqlx::query(
            "UPDATE api_keys SET token_secret_ciphertext = NULL \
             WHERE id IN ( \
                 SELECT id FROM api_keys \
                 WHERE token_secret_ciphertext IS NOT NULL \
                   AND (revoked_at IS NOT NULL OR expires_at <= clock_timestamp()) \
                 LIMIT 256 FOR UPDATE SKIP LOCKED \
             )",
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        crate::commit_tx(tx).await?;
        Ok(cleared)
    }

    /// Paginated inventory of persisted API key secret ciphertexts for offline
    /// encryption verification and key rotation.
    pub async fn api_key_secret_page(
        &self,
        after: Option<Uuid>,
    ) -> Result<Vec<(Uuid, TenantScope, Vec<u8>)>, StoreError> {
        let rows: Vec<(Uuid, Uuid, Uuid, Vec<u8>)> = sqlx::query_as(
            "SELECT id, organization_id, project_id, token_secret_ciphertext \
             FROM api_keys \
             WHERE token_secret_ciphertext IS NOT NULL \
               AND ($1::uuid IS NULL OR id > $1) \
             ORDER BY id LIMIT 128",
        )
        .bind(after)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(id, organization_id, project_id, ciphertext)| {
                (
                    id,
                    TenantScope {
                        organization_id,
                        project_id,
                    },
                    ciphertext,
                )
            })
            .collect())
    }

    /// Permission recheck and dispatch intent commit in one transaction. A key
    /// row lock serializes revocation against admission. Revocation prevents
    /// future admissions; it cannot unsend work already admitted upstream.
    pub async fn mark_dispatched(&self, principal: &Principal, id: Uuid) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let outcome = match Self::mark_dispatched_with_rate_denial_audit(
            &mut tx, principal, id, true,
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(err) => {
                if matches!(err, StoreError::Unauthorized) {
                    self.hot_cache.invalidate_auth_key(principal.key_id());
                    self.hot_cache
                        .invalidate_guardrail_key(principal.scope(), principal.key_id());
                }
                return Err(err);
            }
        };
        match outcome {
            1 => {
                crate::commit_tx(tx).await?;
                Ok(())
            }
            -1 => {
                crate::commit_tx(tx).await?;
                self.hot_cache
                    .invalidate_guardrail_key(principal.scope(), principal.key_id());
                // The audited denial committed without authorizing transport.
                Err(StoreError::GuardrailAdmissionConflict)
            }
            -2 => {
                // Diagnostic failure must not change the original rejection
                // or authorize another dispatch / audit writer retry.
                let _ = crate::commit_tx(tx).await;
                Err(StoreError::KeyRequestRateDisabled)
            }
            -3 => {
                let _ = crate::commit_tx(tx).await;
                Err(StoreError::KeyRequestRateExceeded)
            }
            _ => Err(StoreError::Conflict),
        }
    }

    pub(crate) async fn mark_dispatched_using(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        principal: &Principal,
        id: Uuid,
    ) -> Result<bool, StoreError> {
        match Self::mark_dispatched_with_rate_denial_audit(tx, principal, id, false).await? {
            1 => Ok(true),
            -1 => Ok(false),
            _ => Err(StoreError::Conflict),
        }
    }

    async fn mark_dispatched_with_rate_denial_audit(
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        principal: &Principal,
        id: Uuid,
        record_rate_denial: bool,
    ) -> Result<i64, StoreError> {
        let scope = principal.scope;

        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('niu-guardrails:'||$1::text||':'||$2::text,0))")
            .bind(scope.organization_id).bind(scope.project_id).execute(&mut **tx).await?;

        if let Some(session_auth) = principal.session_auth() {
            sqlx::query(
                "SELECT public.niu_assert_session_invocation_authorized($1, $2, $3, $4, $5)",
            )
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(session_auth.operator_id)
            .bind(session_auth.session_id)
            .bind(&session_auth.actor_label)
            .execute(&mut **tx)
            .await
            .map_err(crate::accounting::map_gateway_admission_error)?;
        } else {
            let key = sqlx::query("SELECT k.id,k.invocation_allowed FROM api_keys k JOIN projects p ON p.organization_id=k.organization_id AND p.id=k.project_id WHERE k.id=$1 AND k.organization_id=$2 AND k.project_id=$3 AND k.revoked_at IS NULL AND k.expires_at > clock_timestamp() FOR SHARE OF k, p")
                .bind(principal.key_id).bind(scope.organization_id).bind(scope.project_id).fetch_optional(&mut **tx).await?;
            let Some(key) = key else {
                // The composite key foreign key guarantees that a valid key also
                // has its project. Locking both rows together keeps key revocation
                // and budget creation ordered with dispatch in a single query.
                return Err(StoreError::Unauthorized);
            };
            if !key.get::<bool, _>("invocation_allowed") {
                return Err(StoreError::InvocationDenied);
            }
        }
        let account_eligible = sqlx::query_scalar::<_, bool>("SELECT a.health='ready' AND a.refresh_owner IS NULL AND a.credential_revision=s.credential_revision FROM account_assignments s JOIN supplier_accounts a ON a.organization_id=s.organization_id AND a.project_id=s.project_id AND a.id=s.account_id WHERE s.organization_id=$1 AND s.project_id=$2 AND s.attempt_id=$3 FOR SHARE OF a")
            .bind(scope.organization_id).bind(scope.project_id).bind(id).fetch_optional(&mut **tx).await?;
        if account_eligible == Some(false) {
            return Err(StoreError::AccountUnavailable);
        }
        if let Some((offer_id, revision)) = sqlx::query_as::<_, (Uuid, Uuid)>(
            "SELECT offer_id,revision_id FROM provider_attempt_offers WHERE attempt_id=$1",
        )
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?
        {
            sqlx::query("SELECT id FROM provider_offers WHERE id=$1 AND current_revision=$2 AND active FOR SHARE").bind(offer_id).bind(revision).fetch_optional(&mut **tx).await?.ok_or(StoreError::AccountUnavailable)?;
        }
        // Take the attempt lock in a separate statement so the following
        // reservation check observes any release committed while we waited.
        sqlx::query("SELECT id FROM attempts WHERE organization_id=$1 AND project_id=$2 AND id=$3 FOR UPDATE")
            .bind(scope.organization_id).bind(scope.project_id).bind(id).fetch_optional(&mut **tx).await?.ok_or(StoreError::Conflict)?;
        // Owned here rather than in a PL/pgSQL trigger (0429): the retry deadline
        // is one static timestamp and this transaction already holds the attempt
        // lock. The original SQLSTATE P0028 meaning is preserved.
        let retry_deadline_expired: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM attempts a JOIN gateway_retry_policies p ON p.operation_id=a.operation_id WHERE a.organization_id=$1 AND a.project_id=$2 AND a.id=$3 AND a.execution='not_sent' AND p.deadline<=clock_timestamp())",
        )
            .bind(scope.organization_id).bind(scope.project_id).bind(id)
            .fetch_one(&mut **tx).await?;
        if retry_deadline_expired {
            return Err(StoreError::GatewayRequestDeadlineExceeded);
        }
        let changed: i64 = if let Some(session_auth) = principal.session_auth() {
            sqlx::query_scalar(
                "SELECT public.niu_mark_dispatched_session_with_guardrail_audit($1,$2,$3,$4,$5,$6)",
            )
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .bind(id)
            .bind(session_auth.operator_id)
            .bind(session_auth.session_id)
            .bind(&session_auth.actor_label)
            .fetch_one(&mut **tx)
            .await
            .map_err(crate::accounting::map_gateway_admission_error)?
        } else {
            sqlx::query_scalar("SELECT niu_mark_dispatched_with_guardrail_audit($1,$2,$3,$4,$5)")
                .bind(scope.organization_id)
                .bind(scope.project_id)
                .bind(id)
                .bind(principal.key_id)
                .bind(record_rate_denial)
                .fetch_one(&mut **tx)
                .await
                .map_err(crate::accounting::map_gateway_admission_error)?
        };
        Ok(changed)
    }
}
