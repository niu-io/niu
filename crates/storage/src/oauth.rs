//! Durable OAuth2 PKCE login state and verified external identity sign-in /
//! self-serve provisioning (GitHub and Google).
use crate::{
    IssuedOperatorSession, OperatorAuditActor, OperatorScope, RegistrationMode, Store, StoreError,
    operator_audit::insert_operator_audit_event, operators::issue_session,
    password_logins::email_address,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OAuthProvider {
    GitHub,
    Google,
}

impl OAuthProvider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::Google => "google",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "github" => Some(Self::GitHub),
            "google" => Some(Self::Google),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OAuthLoginState {
    pub provider: OAuthProvider,
    pub pkce_verifier: String,
    pub return_to: String,
}

#[derive(Debug)]
pub enum OAuthSignInOutcome {
    SignedIn {
        issued: IssuedOperatorSession,
        created: bool,
        root_admin: bool,
    },
    RegistrationClosed,
}

fn state_hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn normalize_oauth_display_name(display_name: Option<&str>, email: &str) -> String {
    if let Some(raw) = display_name {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !trimmed.chars().any(char::is_control) {
            return trimmed.chars().take(100).collect();
        }
    }
    let local_part = email
        .split('@')
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Member");
    local_part.chars().take(100).collect()
}

impl Store {
    /// Stores a short-lived OAuth2 PKCE + state record hashed by SHA-256 and
    /// prunes a bounded batch of expired rows.
    pub async fn create_oauth_login_state(
        &self,
        state_token: &str,
        provider: OAuthProvider,
        pkce_verifier: &str,
        return_to: &str,
        ttl_seconds: i64,
    ) -> Result<(), StoreError> {
        if state_token.len() < 16
            || state_token.len() > 256
            || !(43..=128).contains(&pkce_verifier.len())
            || return_to.is_empty()
            || return_to.len() > 512
            || !return_to.starts_with('/')
            || return_to.starts_with("//")
            || !(60..=3600).contains(&ttl_seconds)
        {
            return Err(StoreError::InvalidRegistration);
        }
        let digest = state_hash(state_token);
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "DELETE FROM oauth_login_states \
             WHERE state_hash IN ( \
                 SELECT state_hash FROM oauth_login_states \
                 WHERE expires_at <= clock_timestamp() \
                 LIMIT 64 \
             )",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO oauth_login_states (state_hash, provider, pkce_verifier, return_to, expires_at) \
             VALUES ($1, $2, $3, $4, clock_timestamp() + make_interval(secs => $5))",
        )
        .bind(digest.as_slice())
        .bind(provider.as_str())
        .bind(pkce_verifier)
        .bind(return_to)
        .bind(ttl_seconds as f64)
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Atomically consumes a live OAuth2 state record for the given provider.
    /// Returns `Ok(None)` if missing, expired, already consumed, or provider mismatches.
    pub async fn consume_oauth_login_state(
        &self,
        state_token: &str,
        provider: OAuthProvider,
    ) -> Result<Option<OAuthLoginState>, StoreError> {
        if state_token.len() < 16 || state_token.len() > 256 {
            return Ok(None);
        }
        let digest = state_hash(state_token);
        let row: Option<(String, String)> = sqlx::query_as(
            "DELETE FROM oauth_login_states \
             WHERE state_hash = $1 \
               AND provider = $2 \
               AND expires_at > clock_timestamp() \
             RETURNING pkce_verifier, return_to",
        )
        .bind(digest.as_slice())
        .bind(provider.as_str())
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|(pkce_verifier, return_to)| OAuthLoginState {
            provider,
            pkce_verifier,
            return_to,
        }))
    }

    /// Signs in an existing account (by linked external identity or verified email)
    /// or provisions a new personal workspace account ONLY when registration policy
    /// is `open`. Never links unverified emails and never bypasses `disabled` or
    /// `approval_required` policies for unknown users.
    pub async fn sign_in_or_provision_oauth(
        &self,
        provider: OAuthProvider,
        subject: &str,
        verified_email: &str,
        display_name: Option<&str>,
    ) -> Result<OAuthSignInOutcome, StoreError> {
        let subject = subject.trim();
        if subject.is_empty()
            || subject.chars().count() > 255
            || subject.chars().any(char::is_control)
        {
            return Err(StoreError::InvalidRegistration);
        }
        let email = email_address(verified_email).ok_or(StoreError::InvalidRegistration)?;
        let member_name = normalize_oauth_display_name(display_name, &email);

        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query(
            "SELECT pg_advisory_xact_lock(hashtextextended('niu-oauth-subject:' || $1 || ':' || $2, 0))",
        )
        .bind(provider.as_str())
        .bind(subject)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "SELECT pg_advisory_xact_lock(hashtextextended('niu-registration-email:' || $1, 0))",
        )
        .bind(&email)
        .execute(&mut *tx)
        .await?;

        // 1. Existing linked external identity: always allowed across registration modes
        //    as long as at least one active operator membership remains.
        let linked_identity: Option<Uuid> = sqlx::query_scalar(
            "SELECT identity_id FROM external_identities \
             WHERE provider = $1 AND subject = $2 FOR UPDATE",
        )
        .bind(provider.as_str())
        .bind(subject)
        .fetch_optional(&mut *tx)
        .await?;

        if let Some(identity_id) = linked_identity {
            sqlx::query(
                "UPDATE external_identities \
                 SET email = $3, last_login_at = clock_timestamp() \
                 WHERE provider = $1 AND subject = $2",
            )
            .bind(provider.as_str())
            .bind(subject)
            .bind(&email)
            .execute(&mut *tx)
            .await?;

            let target = active_operator_for_identity(&mut tx, identity_id)
                .await?
                .ok_or(StoreError::Unauthorized)?;
            let (issued, root_admin) = issue_browser_oauth_session(&mut tx, target).await?;
            crate::commit_tx(tx).await?;
            return Ok(OAuthSignInOutcome::SignedIn {
                issued,
                created: false,
                root_admin,
            });
        }

        // 2. Existing account matching the provider-verified email: link external identity
        //    and sign in (works across all registration modes; revoked accounts stay denied).
        let existing_identity: Option<Uuid> = sqlx::query_scalar(
            "SELECT COALESCE(
                (SELECT COALESCE(m.identity_id, c.operator_id)
                 FROM member_password_credentials c
                 LEFT JOIN account_memberships m ON m.operator_id = c.operator_id
                 WHERE c.email = $1
                 LIMIT 1),
                (SELECT id FROM account_identities WHERE email = $1 LIMIT 1)
             )",
        )
        .bind(&email)
        .fetch_one(&mut *tx)
        .await?;

        if let Some(identity_id) = existing_identity {
            // Ensure account_identities row exists (legacy operators without account_memberships).
            let target = active_operator_for_identity(&mut tx, identity_id)
                .await?
                .ok_or(StoreError::Unauthorized)?;
            let ensured_identity =
                crate::account_organization_creation::ensure_operator_identity_in_tx(
                    &mut tx, target.0, target.1,
                )
                .await?;
            sqlx::query(
                "UPDATE account_identities \
                 SET email = COALESCE(email, $2), \
                     email_verified_at = COALESCE(email_verified_at, clock_timestamp()) \
                 WHERE id = $1",
            )
            .bind(ensured_identity)
            .bind(&email)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO external_identities (provider, subject, identity_id, email, last_login_at) \
                 VALUES ($1, $2, $3, $4, clock_timestamp())",
            )
            .bind(provider.as_str())
            .bind(subject)
            .bind(ensured_identity)
            .bind(&email)
            .execute(&mut *tx)
            .await?;
            let (issued, root_admin) = issue_browser_oauth_session(&mut tx, target).await?;
            crate::commit_tx(tx).await?;
            return Ok(OAuthSignInOutcome::SignedIn {
                issued,
                created: false,
                root_admin,
            });
        }

        // 3. Unknown user: only auto-provision when registration policy is `open`.
        let mode: String = sqlx::query_scalar(
            "SELECT mode FROM platform_registration_policy WHERE singleton FOR SHARE",
        )
        .fetch_optional(&mut *tx)
        .await?
        .unwrap_or_else(|| "approval_required".to_string());
        if RegistrationMode::parse(&mode) != Some(RegistrationMode::Open) {
            return Ok(OAuthSignInOutcome::RegistrationClosed);
        }

        let platform_currency: Option<String> =
            sqlx::query_scalar("SELECT currency FROM platform_currency WHERE singleton")
                .fetch_optional(&mut *tx)
                .await?;
        let currency = platform_currency.as_deref().unwrap_or("USD");
        let organization_id = Self::create_prepaid_organization_in_tx_with_kind(
            &mut tx,
            &member_name,
            currency,
            "personal",
        )
        .await?;

        let workspace_name = "Default workspace";
        let project_id = Uuid::new_v4();
        let base_ws_slug = crate::workspace_creation::workspace_slug_from_name(workspace_name);
        let ws_slug: String = sqlx::query_scalar("SELECT niu_available_workspace_slug($1)")
            .bind(base_ws_slug)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO projects(id, organization_id, name, route_slug) VALUES ($1, $2, $3, $4)",
        )
        .bind(project_id)
        .bind(organization_id)
        .bind(workspace_name)
        .bind(&ws_slug)
        .execute(&mut *tx)
        .await?;

        let operator_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO admin_operators(id, name, role, organization_id, project_id) \
             VALUES ($1, $2, 'owner', $3, NULL)",
        )
        .bind(operator_id)
        .bind(&member_name)
        .bind(organization_id)
        .execute(&mut *tx)
        .await?;

        let identity_id = crate::account_organization_creation::ensure_operator_identity_in_tx(
            &mut tx,
            operator_id,
            organization_id,
        )
        .await?;
        sqlx::query(
            "UPDATE account_identities \
             SET email = $2, email_verified_at = clock_timestamp() \
             WHERE id = $1",
        )
        .bind(identity_id)
        .bind(&email)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO external_identities (provider, subject, identity_id, email, last_login_at) \
             VALUES ($1, $2, $3, $4, clock_timestamp())",
        )
        .bind(provider.as_str())
        .bind(subject)
        .bind(identity_id)
        .bind(&email)
        .execute(&mut *tx)
        .await?;

        let scope = OperatorScope {
            organization_id,
            project_id: None,
        };
        insert_operator_audit_event(
            &mut tx,
            OperatorAuditActor::Operator(operator_id),
            "operator_created",
            operator_id,
            None,
            scope,
        )
        .await?;
        let (issued, root_admin) =
            issue_browser_oauth_session(&mut tx, (operator_id, organization_id, None)).await?;
        crate::commit_tx(tx).await?;
        Ok(OAuthSignInOutcome::SignedIn {
            issued,
            created: true,
            root_admin,
        })
    }
}

async fn active_operator_for_identity(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    identity_id: Uuid,
) -> Result<Option<(Uuid, Uuid, Option<Uuid>)>, StoreError> {
    let linked: Option<(Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
        "SELECT o.id, o.organization_id, o.project_id \
         FROM account_memberships m \
         JOIN admin_operators o ON o.id = m.operator_id AND o.organization_id = m.organization_id \
         WHERE m.identity_id = $1 AND o.revoked_at IS NULL \
         ORDER BY m.created_at, o.id \
         LIMIT 1 \
         FOR UPDATE OF o",
    )
    .bind(identity_id)
    .fetch_optional(&mut **tx)
    .await?;
    if linked.is_some() {
        return Ok(linked);
    }
    let direct: Option<(Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, organization_id, project_id \
         FROM admin_operators \
         WHERE id = $1 AND organization_id IS NOT NULL AND revoked_at IS NULL \
         FOR UPDATE",
    )
    .bind(identity_id)
    .fetch_optional(&mut **tx)
    .await?;
    Ok(direct)
}

async fn issue_browser_oauth_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    (operator_id, organization_id, project_id): (Uuid, Uuid, Option<Uuid>),
) -> Result<(IssuedOperatorSession, bool), StoreError> {
    let is_root_admin: bool = sqlx::query_scalar(
        "SELECT (root_admin AND platform_admin) FROM admin_operators WHERE id = $1",
    )
    .bind(operator_id)
    .fetch_one(&mut **tx)
    .await?;
    let issued = issue_session(tx, operator_id, 28800).await?;
    if is_root_admin {
        sqlx::query(
            "UPDATE admin_sessions \
             SET browser_session = true, \
                 admin_mode_until = LEAST(to_timestamp(expires_at_unix), clock_timestamp() + interval '6 hours') \
             WHERE id = $1",
        )
        .bind(issued.session.id)
        .execute(&mut **tx)
        .await?;
        sqlx::query(
            "INSERT INTO admin_mode_events(operator_id, session_id, enabled) \
             VALUES($1, $2, true)",
        )
        .bind(operator_id)
        .bind(issued.session.id)
        .execute(&mut **tx)
        .await?;
    } else {
        sqlx::query("UPDATE admin_sessions SET browser_session = true WHERE id = $1")
            .bind(issued.session.id)
            .execute(&mut **tx)
            .await?;
    }
    insert_operator_audit_event(
        tx,
        OperatorAuditActor::Operator(operator_id),
        "session_created",
        operator_id,
        Some(issued.session.id),
        OperatorScope {
            organization_id,
            project_id,
        },
    )
    .await?;
    Ok((issued, is_root_admin))
}
