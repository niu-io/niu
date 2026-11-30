//! Administrator-issued password reset links. Authorization to reset a member remains a
//! caller obligation; redemption proves possession of the single-use secret only.
use crate::{
    OperatorAuditActor, OperatorScope, Store, StoreError,
    operator_audit::insert_operator_audit_event, operators::lock_operator_management_target,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

/// A reset link is short-lived: it is a recovery hand-off, not a durable credential.
pub const PASSWORD_RESET_TTL_SECONDS: i64 = 3600;
const TOKEN_PREFIX: &str = "niu_reset_";

fn token_digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn well_formed(token: &str) -> bool {
    token.len() == TOKEN_PREFIX.len() + 64
        && token.starts_with(TOKEN_PREFIX)
        && token[TOKEN_PREFIX.len()..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
}

/// The one-time secret, account email and expiry; shown or emailed once.
pub struct IssuedPasswordReset {
    pub token: String,
    pub email: String,
    pub expires_at_unix: i64,
}

impl Store {
    /// Replace any unredeemed link for this member with a new one. The member must already
    /// have password sign-in; otherwise an administrator sets an initial password instead.
    pub async fn issue_member_password_reset(
        &self,
        operator_id: Uuid,
        actor: OperatorAuditActor,
    ) -> Result<IssuedPasswordReset, StoreError> {
        let mut tx = self.begin_tx().await?;
        let (organization_id, project_id) =
            lock_operator_management_target(&mut tx, operator_id, actor).await?;
        let email: Option<String> = sqlx::query_scalar(
            "SELECT email FROM member_password_credentials WHERE operator_id=$1",
        )
        .bind(operator_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(email) = email else {
            return Err(StoreError::Conflict);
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
            // A shared identity spans organizations: a scoped administrator cannot reset it.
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
        // Bounded housekeeping: spent or long-expired links carry no recovery value.
        sqlx::query(
            "DELETE FROM member_password_reset_tokens WHERE token_hash IN (
                SELECT token_hash FROM member_password_reset_tokens
                WHERE (used_at IS NOT NULL AND used_at < now() - interval '7 days')
                   OR expires_at_unix < extract(epoch FROM now())::bigint - 604800
                LIMIT 128 FOR UPDATE SKIP LOCKED)",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM member_password_reset_tokens WHERE operator_id = $1 AND used_at IS NULL",
        )
        .bind(operator_id)
        .execute(&mut *tx)
        .await?;
        let token = format!(
            "{TOKEN_PREFIX}{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        );
        let digest = token_digest(&token);
        let expires_at_unix: i64 = sqlx::query_scalar(
            "INSERT INTO member_password_reset_tokens (token_hash, operator_id, expires_at_unix) \
             VALUES ($1, $2, extract(epoch FROM now())::bigint + $3) RETURNING expires_at_unix",
        )
        .bind(digest.as_slice())
        .bind(operator_id)
        .bind(PASSWORD_RESET_TTL_SECONDS)
        .fetch_one(&mut *tx)
        .await?;
        insert_operator_audit_event(
            &mut tx,
            actor,
            "password_reset_issued",
            operator_id,
            None,
            OperatorScope {
                organization_id,
                project_id,
            },
        )
        .await?;
        crate::commit_tx(tx).await?;
        Ok(IssuedPasswordReset {
            token,
            email,
            expires_at_unix,
        })
    }

    /// Issue a self-service reset token for an active account matching `email`.
    /// Unknown emails and revoked accounts return `Ok(None)` so callers cannot enumerate accounts.
    pub async fn issue_self_service_password_reset(
        &self,
        email: &str,
    ) -> Result<Option<IssuedPasswordReset>, StoreError> {
        let Some(normalized) = crate::password_logins::email_address(email) else {
            return Ok(None);
        };
        let mut tx = self.begin_tx().await?;
        let cred_operator_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT operator_id FROM member_password_credentials WHERE email = $1 FOR UPDATE",
        )
        .bind(&normalized)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(cred_operator_id) = cred_operator_id else {
            return Ok(None);
        };
        let identity_id: Uuid = sqlx::query_scalar(
            "SELECT COALESCE((SELECT identity_id FROM account_memberships WHERE operator_id = $1), $1)",
        )
        .bind(cred_operator_id)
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
        .bind(cred_operator_id)
        .bind(identity_id)
        .fetch_optional(&mut *tx)
        .await?;
        let Some((actor_operator_id, organization_id, project_id)) = active_operator else {
            return Ok(None);
        };
        sqlx::query(
            "DELETE FROM member_password_reset_tokens WHERE token_hash IN (
                SELECT token_hash FROM member_password_reset_tokens
                WHERE (used_at IS NOT NULL AND used_at < now() - interval '7 days')
                   OR expires_at_unix < extract(epoch FROM now())::bigint - 604800
                LIMIT 128 FOR UPDATE SKIP LOCKED)",
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "DELETE FROM member_password_reset_tokens WHERE operator_id = $1 AND used_at IS NULL",
        )
        .bind(cred_operator_id)
        .execute(&mut *tx)
        .await?;
        let token = format!(
            "{TOKEN_PREFIX}{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        );
        let digest = token_digest(&token);
        let expires_at_unix: i64 = sqlx::query_scalar(
            "INSERT INTO member_password_reset_tokens (token_hash, operator_id, expires_at_unix) \
             VALUES ($1, $2, extract(epoch FROM now())::bigint + $3) RETURNING expires_at_unix",
        )
        .bind(digest.as_slice())
        .bind(cred_operator_id)
        .bind(PASSWORD_RESET_TTL_SECONDS)
        .fetch_one(&mut *tx)
        .await?;
        insert_operator_audit_event(
            &mut tx,
            OperatorAuditActor::Operator(actor_operator_id),
            "password_reset_issued",
            actor_operator_id,
            None,
            OperatorScope {
                organization_id,
                project_id,
            },
        )
        .await?;
        crate::commit_tx(tx).await?;
        Ok(Some(IssuedPasswordReset {
            token,
            email: normalized,
            expires_at_unix,
        }))
    }

    /// Best-effort rollback for an unredeemed reset token when outbound email delivery fails.
    pub async fn revoke_member_password_reset(&self, token: &str) -> Result<(), StoreError> {
        if !well_formed(token) {
            return Ok(());
        }
        let digest = token_digest(token);
        sqlx::query(
            "DELETE FROM member_password_reset_tokens WHERE token_hash = $1 AND used_at IS NULL",
        )
        .bind(digest.as_slice())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Consume a link and bind an already computed password hash. Unknown, expired, spent and
    /// malformed links are indistinguishable (`Unauthorized`). All of the member's sessions end.
    pub async fn redeem_member_password_reset(
        &self,
        token: &str,
        password_hash: &str,
    ) -> Result<i64, StoreError> {
        if !crate::passwords::supported_password_hash(password_hash) {
            return Err(StoreError::InvalidOperator);
        }
        if !well_formed(token) {
            return Err(StoreError::Unauthorized);
        }
        let digest = token_digest(token);
        let mut tx = self.begin_tx().await?;
        let operator_id: Option<Uuid> = sqlx::query_scalar(
            "SELECT operator_id FROM member_password_reset_tokens \
             WHERE token_hash = $1 AND used_at IS NULL \
               AND expires_at_unix > extract(epoch FROM now())::bigint \
             FOR UPDATE",
        )
        .bind(digest.as_slice())
        .fetch_optional(&mut *tx)
        .await?;
        let operator_id = operator_id.ok_or(StoreError::Unauthorized)?;
        let identity_id: Uuid = sqlx::query_scalar(
            "SELECT COALESCE((SELECT identity_id FROM account_memberships WHERE operator_id = $1), $1)",
        )
        .bind(operator_id)
        .fetch_one(&mut *tx)
        .await?;
        // A revoked member cannot regain access through an older link.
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
        .bind(operator_id)
        .bind(identity_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (actor_operator_id, organization_id, project_id) =
            active_operator.ok_or(StoreError::Unauthorized)?;
        let previous: Option<i64> = sqlx::query_scalar(
            "SELECT revision FROM member_password_credentials WHERE operator_id = $1 FOR UPDATE",
        )
        .bind(operator_id)
        .fetch_optional(&mut *tx)
        .await?;
        let revision = previous
            .ok_or(StoreError::Unauthorized)?
            .checked_add(1)
            .ok_or(StoreError::Conflict)?;
        sqlx::query(
            "UPDATE member_password_credentials \
             SET password_hash = $2, revision = $3, changed_at = clock_timestamp() \
             WHERE operator_id = $1",
        )
        .bind(operator_id)
        .bind(password_hash)
        .bind(revision)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE member_password_reset_tokens SET used_at = clock_timestamp() WHERE token_hash = $1")
            .bind(digest.as_slice())
            .execute(&mut *tx)
            .await?;
        // Only the (single) outstanding link for this member is ever live; drop any other.
        sqlx::query(
            "DELETE FROM member_password_reset_tokens WHERE operator_id = $1 AND used_at IS NULL",
        )
        .bind(operator_id)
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_well_formed_secrets_are_looked_up() {
        let good = format!("{TOKEN_PREFIX}{}", "a".repeat(64));
        assert!(well_formed(&good));
        assert!(!well_formed("niu_reset_short"));
        assert!(!well_formed(&format!("niu_admin_{}", "a".repeat(64))));
        assert!(!well_formed(&format!("{TOKEN_PREFIX}{}", "z".repeat(64))));
        assert_ne!(token_digest(&good), token_digest("other"));
    }
}
