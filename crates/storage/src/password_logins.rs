//! Durable sign-in binding to existing scoped member identities. Authorization
//! to provision/reset a member remains a caller obligation. Password verification
//! happens outside transactions; session issuance rechecks the credential revision.
use crate::{
    IssuedOperatorSession, OperatorAuditActor, OperatorScope, Store, StoreError,
    operator_audit::insert_operator_audit_event,
    operators::{issue_session, lock_operator_management_target},
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

// Deliberately no Debug or Serialize: the credential must not enter responses/logs.
pub struct PasswordLoginCredential {
    operator_id: Uuid,
    revision: i64,
    password_hash: String,
}

pub struct VerifiedPasswordLogin {
    operator_id: Uuid,
    revision: i64,
}

impl PasswordLoginCredential {
    /// CPU-bound: the gateway must use a bounded blocking worker.
    pub fn verify(self, password: &str) -> Option<VerifiedPasswordLogin> {
        crate::passwords::verify_password(password, &self.password_hash).then_some(
            VerifiedPasswordLogin {
                operator_id: self.operator_id,
                revision: self.revision,
            },
        )
    }
}

pub(crate) fn email_address(email: &str) -> Option<String> {
    let email = email.trim().to_ascii_lowercase();
    if email.len() > 254
        || !email.is_ascii()
        || email
            .bytes()
            .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
    {
        return None;
    }
    let (local, domain) = email.split_once('@')?;
    if local.is_empty() || domain.is_empty() || domain.contains('@') || !domain.contains('.') {
        return None;
    }
    Some(email)
}

pub fn is_valid_email_address(email: &str) -> bool {
    email_address(email).is_some()
}

impl Store {
    /// True when at least one active, non-revoked platform administrator account
    /// has password sign-in configured.
    pub async fn has_platform_admin_password_account(&self) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS( \
                 SELECT 1 \
                 FROM admin_operators o \
                 LEFT JOIN account_memberships m ON m.operator_id = o.id \
                 JOIN member_password_credentials c ON c.operator_id = COALESCE(m.identity_id, o.id) \
                 WHERE o.platform_admin AND o.revoked_at IS NULL \
             )",
        )
        .fetch_one(&self.pool)
        .await?)
    }

    /// One-time first-run bootstrap: create the initial password-enabled platform
    /// administrator account in the default organization, ensure the installation
    /// currency is initialized (defaulting to USD), grant the bootstrap admin's
    /// organization unlimited credit (`unlimited_credit = true`) for seamless
    /// self-use, and issue an elevated browser session. Fails with Conflict once
    /// any active password-enabled platform administrator exists.
    pub async fn complete_initial_installation(
        &self,
        email: &str,
        display_name: Option<&str>,
        password_hash: &str,
    ) -> Result<IssuedOperatorSession, StoreError> {
        self.complete_initial_installation_with_currency(email, display_name, password_hash, None)
            .await
    }

    pub async fn complete_initial_installation_with_currency(
        &self,
        email: &str,
        display_name: Option<&str>,
        password_hash: &str,
        preferred_currency: Option<&str>,
    ) -> Result<IssuedOperatorSession, StoreError> {
        let email = email_address(email).ok_or(StoreError::InvalidOperator)?;
        if !crate::passwords::supported_password_hash(password_hash) {
            return Err(StoreError::InvalidOperator);
        }
        let requested_currency = match preferred_currency
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(value) => {
                let upper = value.to_ascii_uppercase();
                if upper.len() != 3 || !upper.bytes().all(|b| b.is_ascii_uppercase()) {
                    return Err(StoreError::InvalidOperator);
                }
                Some(upper)
            }
            None => None,
        };
        let name = match display_name
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(value) => {
                if value.chars().count() > 100 || value.chars().any(char::is_control) {
                    return Err(StoreError::InvalidOperator);
                }
                value.to_owned()
            }
            None => email
                .split('@')
                .next()
                .filter(|value| !value.is_empty())
                .unwrap_or("Administrator")
                .to_owned(),
        };
        if self.has_platform_admin_password_account().await? {
            return Err(StoreError::Conflict);
        }
        let workspace = self.default_prepaid_workspace().await?;
        let mut tx = self.begin_tx().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(78641239)")
            .execute(&mut *tx)
            .await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('niu-platform-currency',0))")
            .execute(&mut *tx)
            .await?;
        let already_initialized: bool = sqlx::query_scalar(
            "SELECT EXISTS( \
                 SELECT 1 \
                 FROM admin_operators o \
                 LEFT JOIN account_memberships m ON m.operator_id = o.id \
                 JOIN member_password_credentials c ON c.operator_id = COALESCE(m.identity_id, o.id) \
                 WHERE o.platform_admin AND o.revoked_at IS NULL \
             )",
        )
        .fetch_one(&mut *tx)
        .await?;
        if already_initialized {
            return Err(StoreError::Conflict);
        }
        let email_exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM member_password_credentials WHERE email = $1)",
        )
        .bind(&email)
        .fetch_one(&mut *tx)
        .await?;
        if email_exists {
            return Err(StoreError::RegistrationEmailExists);
        }
        let saved_currency: Option<String> =
            sqlx::query_scalar("SELECT currency FROM platform_currency WHERE singleton")
                .fetch_optional(&mut *tx)
                .await?;
        let effective_currency = match (saved_currency, requested_currency) {
            (Some(saved), Some(req)) if saved != req => return Err(StoreError::Conflict),
            (Some(saved), _) => saved,
            (None, Some(req)) => {
                if !crate::platform_currency::is_supported_platform_currency(&req) {
                    return Err(StoreError::InvalidOperator);
                }
                sqlx::query("INSERT INTO platform_currency(currency) VALUES($1)")
                    .bind(&req)
                    .execute(&mut *tx)
                    .await?;
                req
            }
            (None, None) => {
                sqlx::query("INSERT INTO platform_currency(currency) VALUES('USD')")
                    .execute(&mut *tx)
                    .await?;
                "USD".to_owned()
            }
        };
        sqlx::query(
            "INSERT INTO customer_balance_accounts(id, organization_id, currency) \
             VALUES($1, $2, $3) ON CONFLICT(organization_id, currency) DO NOTHING",
        )
        .bind(Uuid::new_v4())
        .bind(workspace.organization_id)
        .bind(&effective_currency)
        .execute(&mut *tx)
        .await?;
        let (account_id, credit_limit, warning_threshold, unlimited, policy_rev): (
            Uuid,
            i64,
            Option<i64>,
            bool,
            i64,
        ) = sqlx::query_as(
            "SELECT id, credit_limit_nanos, warning_threshold_nanos, unlimited_credit, policy_revision \
             FROM customer_balance_accounts \
             WHERE organization_id = $1 AND currency = $2 FOR NO KEY UPDATE",
        )
        .bind(workspace.organization_id)
        .bind(&effective_currency)
        .fetch_one(&mut *tx)
        .await?;
        if !unlimited {
            let next_rev = policy_rev + 1;
            sqlx::query(
                "INSERT INTO customer_balance_policy_revisions(organization_id, account_id, currency, revision, credit_limit_nanos, unlimited_credit, warning_threshold_nanos) \
                 VALUES($1, $2, $3, $4, $5, true, $6)",
            )
            .bind(workspace.organization_id)
            .bind(account_id)
            .bind(&effective_currency)
            .bind(next_rev)
            .bind(credit_limit)
            .bind(warning_threshold)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE customer_balance_accounts \
                 SET unlimited_credit = true, policy_revision = $2 \
                 WHERE id = $1",
            )
            .bind(account_id)
            .bind(next_rev)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO customer_credit_policy_events(id, account_id, revision, actor_kind, actor_operator_id) \
                 VALUES($1, $2, $3, 'installation', NULL)",
            )
            .bind(Uuid::new_v4())
            .bind(account_id)
            .bind(next_rev)
            .execute(&mut *tx)
            .await?;
        }
        let operator_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO admin_operators(id, name, role, organization_id, project_id, platform_admin, root_admin) \
             VALUES($1, $2, 'owner', $3, NULL, true, true)",
        )
        .bind(operator_id)
        .bind(&name)
        .bind(workspace.organization_id)
        .execute(&mut *tx)
        .await?;
        crate::account_organization_creation::ensure_operator_identity_in_tx(
            &mut tx,
            operator_id,
            workspace.organization_id,
        )
        .await?;
        sqlx::query(
            "INSERT INTO member_password_credentials(operator_id, email, password_hash, revision) \
             VALUES($1, $2, $3, 1)",
        )
        .bind(operator_id)
        .bind(&email)
        .bind(password_hash)
        .execute(&mut *tx)
        .await
        .map_err(|error| {
            if error
                .as_database_error()
                .is_some_and(|db| db.is_unique_violation())
            {
                StoreError::RegistrationEmailExists
            } else {
                error.into()
            }
        })?;
        sqlx::query(
            "INSERT INTO platform_admin_events(operator_id, granted, actor_kind, role_level) \
             VALUES($1, true, 'installation', 'root_admin')",
        )
        .bind(operator_id)
        .execute(&mut *tx)
        .await?;
        let scope = OperatorScope {
            organization_id: workspace.organization_id,
            project_id: None,
        };
        insert_operator_audit_event(
            &mut tx,
            OperatorAuditActor::Installation,
            "operator_created",
            operator_id,
            None,
            scope,
        )
        .await?;
        insert_operator_audit_event(
            &mut tx,
            OperatorAuditActor::Installation,
            "password_changed",
            operator_id,
            None,
            scope,
        )
        .await?;
        let issued = issue_session(&mut tx, operator_id, 28800).await?;
        sqlx::query(
            "UPDATE admin_sessions \
             SET browser_session = true, \
                 admin_mode_until = LEAST(to_timestamp(expires_at_unix), clock_timestamp() + interval '6 hours') \
             WHERE id = $1",
        )
        .bind(issued.session.id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO admin_mode_events(operator_id, session_id, enabled) \
             VALUES($1, $2, true)",
        )
        .bind(operator_id)
        .bind(issued.session.id)
        .execute(&mut *tx)
        .await?;
        insert_operator_audit_event(
            &mut tx,
            OperatorAuditActor::Operator(operator_id),
            "password_login_succeeded",
            operator_id,
            Some(issued.session.id),
            scope,
        )
        .await?;
        crate::commit_tx(tx).await?;
        let _ = self.platform_currency_cache.set(effective_currency);
        Ok(issued)
    }

    /// Non-secret configuration for an authorized member manager. Callers must
    /// check the member scope first; this does not grant identity discovery.
    pub async fn member_password_configuration(
        &self,
        operator_id: Uuid,
    ) -> Result<Option<(String, i64)>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT c.email,c.revision FROM member_password_credentials c \
             JOIN admin_operators o ON o.id=c.operator_id \
             WHERE c.operator_id=$1 AND o.revoked_at IS NULL",
        )
        .bind(operator_id)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Called only by the explicitly enabled, loopback development launcher.
    /// Never reset a saved password, profile, role, or revocation on restart.
    pub async fn provision_development_member(
        &self,
        email: &str,
        password_hash: &str,
    ) -> Result<(), StoreError> {
        let email = email_address(email).ok_or(StoreError::InvalidOperator)?;
        if !crate::passwords::supported_password_hash(password_hash) {
            return Err(StoreError::InvalidOperator);
        }
        // Match first-use customer setup regardless of which bootstrap runs first.
        // The shared initializer reuses existing defaults without converting their
        // billing configuration or changing saved credentials.
        let workspace = self.default_prepaid_workspace().await?;
        let mut tx = self.begin_tx().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(78641239)")
            .execute(&mut *tx)
            .await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM member_password_credentials WHERE email=$1)",
        )
        .bind(&email)
        .fetch_one(&mut *tx)
        .await?;
        if !exists {
            let id = Uuid::new_v4();
            let name = if email == "demo@niu.io" {
                "Demo"
            } else {
                email.as_str()
            };
            sqlx::query("INSERT INTO admin_operators(id,name,role,organization_id,project_id) VALUES($1,$2,'owner',$3,NULL)")
                .bind(id)
                .bind(name)
                .bind(workspace.organization_id)
                .execute(&mut *tx)
                .await?;
            crate::account_organization_creation::ensure_operator_identity_in_tx(
                &mut tx,
                id,
                workspace.organization_id,
            )
            .await?;
            sqlx::query("INSERT INTO member_password_credentials(operator_id,email,password_hash,revision) VALUES($1,$2,$3,1)")
                .bind(id)
                .bind(&email)
                .bind(password_hash)
                .execute(&mut *tx)
                .await?;
        }
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Explicit staging grant for the built-in demo identity. Never inferred from
    /// the email during ordinary provisioning, and never applied to another account.
    pub async fn grant_demo_platform_administration(&self) -> Result<(), StoreError> {
        let mut tx = self.begin_tx().await?;
        let operator: Option<Uuid> = sqlx::query_scalar(
            "SELECT o.id FROM admin_operators o \
             JOIN member_password_credentials c ON c.operator_id=o.id \
             WHERE c.email='demo@niu.io' AND o.revoked_at IS NULL AND NOT o.platform_admin \
             FOR UPDATE OF o",
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(operator) = operator {
            sqlx::query("UPDATE admin_operators SET platform_admin=true WHERE id=$1")
                .bind(operator)
                .execute(&mut *tx)
                .await?;
            sqlx::query("INSERT INTO platform_admin_events(operator_id,granted,actor_kind) VALUES($1,true,'installation')")
                .bind(operator)
                .execute(&mut *tx)
                .await?;
        }
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Revoke only the active session identified by this bearer credential.
    /// Revocation and its metadata-only audit record commit together.
    pub async fn revoke_current_member_session(&self, token: &str) -> Result<(), StoreError> {
        let mut tx = self.begin_tx().await?;
        let row: Option<(Uuid, Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
            "UPDATE admin_sessions s SET revoked_at=clock_timestamp() FROM admin_operators o \
             WHERE s.token_hash=$1 AND s.revoked_at IS NULL \
             AND s.expires_at_unix > extract(epoch FROM now())::bigint \
             AND o.id=s.operator_id AND o.revoked_at IS NULL \
             RETURNING s.id,o.id,o.organization_id,o.project_id",
        )
        .bind(Sha256::digest(token.as_bytes()).as_slice())
        .fetch_optional(&mut *tx)
        .await?;
        let (session_id, member_id, organization_id, project_id) =
            row.ok_or(StoreError::Unauthorized)?;
        insert_operator_audit_event(
            &mut tx,
            OperatorAuditActor::Operator(member_id),
            "session_revoked",
            member_id,
            Some(session_id),
            OperatorScope {
                organization_id,
                project_id,
            },
        )
        .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Shared sign-in limits: 30 attempts per client IP (when supplied), five
    /// attempts per normalized email, and 120 across the installation in a
    /// window that expires 60 seconds after its first attempt. All buckets are
    /// evaluated in one transaction with a single global increment per attempt.
    pub async fn admit_member_password_login(&self, email: &str) -> Result<bool, StoreError> {
        self.admit_member_password_login_with_ip(email, None).await
    }

    pub async fn admit_member_password_login_with_ip(
        &self,
        email: &str,
        client_ip: Option<&str>,
    ) -> Result<bool, StoreError> {
        let Some(email) = email_address(email) else {
            return Ok(false);
        };
        let mut tx = self.begin_tx().await?;
        // At most 120 new identity rows can be admitted per minute. Bounded
        // cleanup keeps inactive counters from becoming permanent identity data.
        sqlx::query("DELETE FROM password_login_admission WHERE (kind,bucket) IN (SELECT kind,bucket FROM password_login_admission WHERE window_start < now()-interval '24 hours' ORDER BY window_start LIMIT 128 FOR UPDATE SKIP LOCKED)")
            .execute(&mut *tx).await?;
        if !login_window(&mut tx, "global", &[0u8; 32], 120).await? {
            crate::commit_tx(tx).await?;
            return Ok(false);
        }
        if let Some(ip) = client_ip {
            let ip_bucket = Sha256::digest(format!("ip:{ip}").as_bytes());
            if !login_window(&mut tx, "ip", ip_bucket.as_slice(), 30).await? {
                crate::commit_tx(tx).await?;
                return Ok(false);
            }
        }
        let bucket = Sha256::digest(email.as_bytes());
        let allowed = login_window(&mut tx, "identity", bucket.as_slice(), 5).await?;
        crate::commit_tx(tx).await?;
        Ok(allowed)
    }

    pub async fn admit_member_password_change(
        &self,
        operator_id: Uuid,
    ) -> Result<bool, StoreError> {
        let key = format!("password_change:{operator_id}");
        let bucket = Sha256::digest(key.as_bytes());
        let mut tx = self.begin_tx().await?;
        let allowed = login_window(&mut tx, "identity", bucket.as_slice(), 5).await?;
        crate::commit_tx(tx).await?;
        Ok(allowed)
    }

    /// Bind an already computed password hash; expensive hashing must complete
    /// before entering this short transaction. Reset revokes all old sessions.
    pub async fn set_member_password(
        &self,
        operator_id: Uuid,
        email: &str,
        password_hash: &str,
        expected_revision: Option<i64>,
        actor: OperatorAuditActor,
    ) -> Result<i64, StoreError> {
        let email = email_address(email).ok_or(StoreError::InvalidOperator)?;
        if !crate::passwords::supported_password_hash(password_hash) {
            return Err(StoreError::InvalidOperator);
        }
        let mut tx = self.begin_tx().await?;
        let (organization_id, project_id) =
            lock_operator_management_target(&mut tx, operator_id, actor).await?;
        let scope = OperatorScope {
            organization_id,
            project_id,
        };
        let identity_id = crate::account_organization_creation::ensure_operator_identity_in_tx(
            &mut tx,
            operator_id,
            organization_id,
        )
        .await?;
        if let OperatorAuditActor::Operator(actor_id) = actor
            && actor_id != operator_id
        {
            let cross_org_identity: bool = sqlx::query_scalar(
                "SELECT $1::uuid <> $2::uuid OR EXISTS (
                    SELECT 1 FROM account_memberships
                    WHERE identity_id = $1 AND organization_id <> $3
                )",
            )
            .bind(identity_id)
            .bind(operator_id)
            .bind(organization_id)
            .fetch_one(&mut *tx)
            .await?;
            if cross_org_identity {
                return Err(StoreError::Conflict);
            }
        }
        let expected_revision = match expected_revision {
            Some(0) => None,
            other => other,
        };
        let previous: Option<i64> = sqlx::query_scalar(
            "SELECT revision FROM member_password_credentials WHERE operator_id=$1",
        )
        .bind(operator_id)
        .fetch_optional(&mut *tx)
        .await?;
        if previous != expected_revision {
            return Err(StoreError::Conflict);
        }
        let email_taken_elsewhere: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM member_password_credentials WHERE email = $1 AND operator_id <> $2)",
        )
        .bind(&email)
        .bind(operator_id)
        .fetch_one(&mut *tx)
        .await?;
        if email_taken_elsewhere {
            return Err(StoreError::RegistrationEmailExists);
        }
        let revision = previous
            .unwrap_or(0)
            .checked_add(1)
            .ok_or(StoreError::Conflict)?;
        sqlx::query("INSERT INTO member_password_credentials(operator_id,email,password_hash,revision) VALUES($1,$2,$3,$4) ON CONFLICT(operator_id) DO UPDATE SET email=EXCLUDED.email,password_hash=EXCLUDED.password_hash,revision=EXCLUDED.revision,changed_at=clock_timestamp()")
            .bind(operator_id).bind(email).bind(password_hash).bind(revision).execute(&mut *tx).await.map_err(|error| {
                if error.as_database_error().is_some_and(|database| database.is_unique_violation()) {
                    StoreError::RegistrationEmailExists
                } else {
                    error.into()
                }
            })?;
        let revoked: Vec<(Uuid, Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
            "UPDATE admin_sessions s \
             SET revoked_at=clock_timestamp() \
             FROM admin_operators o \
             WHERE o.id=s.operator_id \
               AND o.organization_id IS NOT NULL \
               AND (s.operator_id=$1 OR s.operator_id IN (
                   SELECT operator_id FROM account_memberships WHERE identity_id=$2
               )) \
               AND s.revoked_at IS NULL \
             RETURNING s.id, o.id, o.organization_id, o.project_id",
        )
        .bind(operator_id)
        .bind(identity_id)
        .fetch_all(&mut *tx)
        .await?;
        for (session, session_operator_id, session_org_id, session_project_id) in revoked {
            insert_operator_audit_event(
                &mut tx,
                actor,
                "session_revoked",
                session_operator_id,
                Some(session),
                OperatorScope {
                    organization_id: session_org_id,
                    project_id: session_project_id,
                },
            )
            .await?;
        }
        insert_operator_audit_event(&mut tx, actor, "password_changed", operator_id, None, scope)
            .await?;
        crate::commit_tx(tx).await?;
        Ok(revision)
    }

    /// Unknown email and revoked members are indistinguishable to callers.
    /// If the primary credential operator was revoked in one organization,
    /// login remains valid as long as the account identity has at least one
    /// non-revoked organization membership.
    pub async fn member_password_credential(
        &self,
        email: &str,
    ) -> Result<Option<PasswordLoginCredential>, StoreError> {
        let Some(email) = email_address(email) else {
            return Ok(None);
        };
        let row: Option<(Uuid, i64, String)> = sqlx::query_as(
            "SELECT c.operator_id, c.revision, c.password_hash \
             FROM member_password_credentials c \
             JOIN admin_operators o ON o.id = c.operator_id \
             WHERE c.email = $1 \
               AND (
                   o.revoked_at IS NULL
                   OR EXISTS (
                       SELECT 1
                       FROM account_memberships m
                       JOIN admin_operators mo ON mo.id = m.operator_id AND mo.organization_id = m.organization_id
                       WHERE m.identity_id = COALESCE(
                           (SELECT im.identity_id FROM account_memberships im WHERE im.operator_id = c.operator_id),
                           c.operator_id
                       )
                         AND mo.revoked_at IS NULL
                   )
               )",
        )
        .bind(email)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(
            |(operator_id, revision, password_hash)| PasswordLoginCredential {
                operator_id,
                revision,
                password_hash,
            },
        ))
    }

    /// Caller must authenticate this member before looking up change credentials.
    /// The opaque credential cannot be serialized and verification is CPU-bound.
    pub async fn member_password_change_credential(
        &self,
        member_id: Uuid,
    ) -> Result<Option<(String, PasswordLoginCredential)>, StoreError> {
        let row: Option<(Uuid, String, i64, String)> = sqlx::query_as(
            "SELECT c.operator_id, c.email, c.revision, c.password_hash \
             FROM admin_operators active \
             LEFT JOIN account_memberships m ON m.operator_id = active.id \
             JOIN member_password_credentials c ON c.operator_id = COALESCE(m.identity_id, active.id) \
             WHERE active.id = $1 AND active.revoked_at IS NULL",
        )
        .bind(member_id)
        .fetch_optional(&self.pool)
        .await?;
        Ok(
            row.map(|(cred_operator_id, email, revision, password_hash)| {
                (
                    email,
                    PasswordLoginCredential {
                        operator_id: cred_operator_id,
                        revision,
                        password_hash,
                    },
                )
            }),
        )
    }

    /// Current-password proof authorizes only its own member. Revision checking
    /// prevents a reset racing verification from being overwritten.
    pub async fn change_verified_member_password(
        &self,
        verified: VerifiedPasswordLogin,
        password_hash: &str,
    ) -> Result<i64, StoreError> {
        if !crate::passwords::supported_password_hash(password_hash) {
            return Err(StoreError::InvalidOperator);
        }
        let mut tx = self.begin_tx().await?;
        let identity_id: Uuid = sqlx::query_scalar(
            "SELECT COALESCE(
                (SELECT identity_id FROM account_memberships WHERE operator_id = $1),
                $1
             )",
        )
        .bind(verified.operator_id)
        .fetch_one(&mut *tx)
        .await?;
        let active_operator: Option<(Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
            "SELECT o.id, o.organization_id, o.project_id \
             FROM admin_operators o \
             WHERE o.organization_id IS NOT NULL \
               AND o.revoked_at IS NULL \
               AND (o.id = $1 OR EXISTS (
                   SELECT 1 FROM account_memberships m
                   WHERE m.operator_id = o.id AND m.identity_id = $2
               )) \
             ORDER BY (o.id = $1) DESC, o.created_at, o.id \
             LIMIT 1 \
             FOR UPDATE",
        )
        .bind(verified.operator_id)
        .bind(identity_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (actor_operator_id, organization_id, project_id) =
            active_operator.ok_or(StoreError::Unauthorized)?;
        let previous: Option<i64> = sqlx::query_scalar(
            "SELECT revision FROM member_password_credentials WHERE operator_id = $1 FOR UPDATE",
        )
        .bind(verified.operator_id)
        .fetch_optional(&mut *tx)
        .await?;
        if previous != Some(verified.revision) {
            return Err(StoreError::Conflict);
        }
        let revision = verified
            .revision
            .checked_add(1)
            .ok_or(StoreError::Conflict)?;
        sqlx::query(
            "UPDATE member_password_credentials \
             SET password_hash = $2, revision = $3, changed_at = clock_timestamp() \
             WHERE operator_id = $1",
        )
        .bind(verified.operator_id)
        .bind(password_hash)
        .bind(revision)
        .execute(&mut *tx)
        .await?;
        let actor = OperatorAuditActor::Operator(actor_operator_id);
        let revoked: Vec<(Uuid, Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
            "UPDATE admin_sessions s \
             SET revoked_at = clock_timestamp() \
             FROM admin_operators o \
             WHERE o.id = s.operator_id \
               AND o.organization_id IS NOT NULL \
               AND (s.operator_id = $1 OR s.operator_id IN (
                   SELECT operator_id FROM account_memberships WHERE identity_id = $2
               )) \
               AND s.revoked_at IS NULL \
             RETURNING s.id, o.id, o.organization_id, o.project_id",
        )
        .bind(verified.operator_id)
        .bind(identity_id)
        .fetch_all(&mut *tx)
        .await?;
        for (session, session_operator_id, session_org_id, session_project_id) in revoked {
            insert_operator_audit_event(
                &mut tx,
                actor,
                "session_revoked",
                session_operator_id,
                Some(session),
                OperatorScope {
                    organization_id: session_org_id,
                    project_id: session_project_id,
                },
            )
            .await?;
        }
        insert_operator_audit_event(
            &mut tx,
            actor,
            "password_changed",
            actor_operator_id,
            None,
            OperatorScope {
                organization_id,
                project_id,
            },
        )
        .await?;
        crate::commit_tx(tx).await?;
        Ok(revision)
    }

    /// A verified snapshot cannot outlive a password reset or member revocation.
    /// If the primary operator was revoked in one organization, sign-in binds to
    /// the first active organization membership of the same account identity.
    pub async fn issue_password_login_session(
        &self,
        verified: VerifiedPasswordLogin,
    ) -> Result<IssuedOperatorSession, StoreError> {
        let mut tx = self.begin_tx().await?;
        let primary_scope: Option<(Uuid, Option<Uuid>, bool)> = sqlx::query_as(
            "SELECT organization_id, project_id, (root_admin AND platform_admin) \
             FROM admin_operators \
             WHERE id = $1 AND revoked_at IS NULL \
             FOR UPDATE",
        )
        .bind(verified.operator_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (target_operator_id, organization_id, project_id, is_root_admin) = match primary_scope {
            Some((organization_id, project_id, is_root_admin)) => (
                verified.operator_id,
                organization_id,
                project_id,
                is_root_admin,
            ),
            None => {
                let fallback: Option<(Uuid, Uuid, Option<Uuid>, bool)> = sqlx::query_as(
                    "SELECT o.id, o.organization_id, o.project_id, (o.root_admin AND o.platform_admin) \
                     FROM account_memberships m \
                     JOIN admin_operators o ON o.id = m.operator_id AND o.organization_id = m.organization_id \
                     WHERE m.identity_id = COALESCE(
                         (SELECT im.identity_id FROM account_memberships im WHERE im.operator_id = $1),
                         $1
                     ) \
                       AND o.revoked_at IS NULL \
                     ORDER BY m.created_at, o.id \
                     LIMIT 1 \
                     FOR UPDATE OF o",
                )
                .bind(verified.operator_id)
                .fetch_optional(&mut *tx)
                .await?;
                fallback.ok_or(StoreError::Unauthorized)?
            }
        };
        let current: Option<i64> = sqlx::query_scalar(
            "SELECT revision FROM member_password_credentials WHERE operator_id=$1",
        )
        .bind(verified.operator_id)
        .fetch_optional(&mut *tx)
        .await?;
        if current != Some(verified.revision) {
            return Err(StoreError::Unauthorized);
        }
        let issued = issue_session(&mut tx, target_operator_id, 28800).await?;
        if is_root_admin {
            sqlx::query(
                "UPDATE admin_sessions \
                 SET browser_session = true, \
                     admin_mode_until = LEAST(to_timestamp(expires_at_unix), clock_timestamp() + interval '6 hours') \
                 WHERE id = $1",
            )
            .bind(issued.session.id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO admin_mode_events(operator_id, session_id, enabled) \
                 VALUES($1, $2, true)",
            )
            .bind(target_operator_id)
            .bind(issued.session.id)
            .execute(&mut *tx)
            .await?;
        } else {
            sqlx::query("UPDATE admin_sessions SET browser_session=true WHERE id=$1")
                .bind(issued.session.id)
                .execute(&mut *tx)
                .await?;
        }
        insert_operator_audit_event(
            &mut tx,
            OperatorAuditActor::Operator(target_operator_id),
            "password_login_succeeded",
            target_operator_id,
            Some(issued.session.id),
            OperatorScope {
                organization_id,
                project_id,
            },
        )
        .await?;
        crate::commit_tx(tx).await?;
        Ok(issued)
    }
}

async fn login_window(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    kind: &str,
    bucket: &[u8],
    limit: i32,
) -> Result<bool, StoreError> {
    let admitted: Option<i32> = sqlx::query_scalar(
        "INSERT INTO password_login_admission(kind,bucket,window_start,attempts) VALUES($1,$2,now(),1) ON CONFLICT(kind,bucket) DO UPDATE SET attempts=CASE WHEN password_login_admission.window_start<=now()-interval '1 minute' THEN 1 ELSE password_login_admission.attempts+1 END,window_start=CASE WHEN password_login_admission.window_start<=now()-interval '1 minute' THEN now() ELSE password_login_admission.window_start END WHERE password_login_admission.window_start<=now()-interval '1 minute' OR password_login_admission.attempts<$3 RETURNING attempts"
    ).bind(kind).bind(bucket).bind(limit).fetch_optional(&mut **tx).await?;
    Ok(admitted.is_some())
}
