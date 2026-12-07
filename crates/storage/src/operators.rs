use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{
    NamedResource, OperatorAuditActor, Store, StoreError, TenantScope,
    operator_audit::insert_operator_audit_event,
};

const MIN_SESSION_SECONDS: i64 = 60;
const MAX_SESSION_SECONDS: i64 = 31_536_000;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OperatorRole {
    Owner,
    Admin,
    Viewer,
}

/// The tenant boundary an operator session may access. A missing project ID
/// grants access to every project in the organization.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
pub struct OperatorScope {
    pub organization_id: Uuid,
    pub project_id: Option<Uuid>,
}

impl OperatorScope {
    pub fn permits_project(self, project: TenantScope) -> bool {
        self.organization_id == project.organization_id
            && self.project_id.is_none_or(|id| id == project.project_id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperatorPrincipal {
    /// Authenticated durable session, retained for transactional authorization.
    pub session_id: Uuid,
    pub id: Uuid,
    pub platform_admin: bool,
    pub root_admin: bool,
    pub role: OperatorRole,
    pub scope: OperatorScope,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlatformAdminLevel {
    PlatformAdmin,
    RootAdmin,
}

impl PlatformAdminLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PlatformAdmin => "platform_admin",
            Self::RootAdmin => "root_admin",
        }
    }

    pub fn parse(raw: &str) -> Result<Self, StoreError> {
        match raw {
            "platform_admin" => Ok(Self::PlatformAdmin),
            "root_admin" => Ok(Self::RootAdmin),
            _ => Err(StoreError::InvalidOperator),
        }
    }

    pub fn is_root(self) -> bool {
        self == Self::RootAdmin
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformAdminActor {
    Installation,
    RootAdmin(Uuid),
}

impl PlatformAdminActor {
    fn kind_and_id(self) -> (&'static str, Option<Uuid>) {
        match self {
            Self::Installation => ("installation", None),
            Self::RootAdmin(id) => ("root_admin", Some(id)),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PlatformAdministratorView {
    pub operator_id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub level: PlatformAdminLevel,
    pub root_admin: bool,
    pub organization_id: Option<Uuid>,
    pub organization_name: Option<String>,
    pub created_at: String,
    pub granted_at: Option<String>,
    pub granted_by: Option<String>,
    pub granted_reason: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PlatformAdminEventView {
    pub id: Uuid,
    pub operator_id: Uuid,
    pub operator_name: String,
    pub operator_email: Option<String>,
    pub granted: bool,
    pub role_level: PlatformAdminLevel,
    pub actor_kind: String,
    pub actor_operator_id: Option<Uuid>,
    pub actor_label: String,
    pub reason: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct PlatformAdministratorsSummary {
    pub root_admin_count: usize,
    pub administrators: Vec<PlatformAdministratorView>,
    pub events: Vec<PlatformAdminEventView>,
}

impl OperatorRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Admin => "admin",
            Self::Viewer => "viewer",
        }
    }

    pub(crate) fn parse(role: &str) -> Result<Self, StoreError> {
        match role {
            "owner" => Ok(Self::Owner),
            "admin" => Ok(Self::Admin),
            "viewer" => Ok(Self::Viewer),
            _ => Err(StoreError::InvalidOperator),
        }
    }

    pub fn permits(self, permission: AdminPermission) -> bool {
        match permission {
            AdminPermission::Read => true,
            AdminPermission::Write => matches!(self, Self::Owner | Self::Admin),
            AdminPermission::ManageOperators => self == Self::Owner,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdminPermission {
    Read,
    Write,
    ManageOperators,
}

#[derive(Debug, Serialize)]
pub struct OperatorView {
    pub id: Uuid,
    pub name: String,
    pub role: OperatorRole,
    pub organization_id: Option<Uuid>,
    pub project_id: Option<Uuid>,
    pub revoked: bool,
}

#[derive(Debug, Serialize)]
pub struct OperatorSessionView {
    pub id: Uuid,
    pub operator_id: Uuid,
    pub created_at: String,
    pub expires_at_unix: i64,
    pub revoked: bool,
}

#[derive(Debug, Serialize)]
pub struct IssuedOperatorSession {
    pub operator_id: Uuid,
    pub session: OperatorSessionView,
    pub token: String,
}

#[derive(FromRow)]
struct OperatorRow {
    id: Uuid,
    name: String,
    role: String,
    organization_id: Option<Uuid>,
    project_id: Option<Uuid>,
    revoked: bool,
}

impl TryFrom<OperatorRow> for OperatorView {
    type Error = StoreError;

    fn try_from(row: OperatorRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            name: row.name,
            role: OperatorRole::parse(&row.role)?,
            organization_id: row.organization_id,
            project_id: row.project_id,
            revoked: row.revoked,
        })
    }
}

#[derive(FromRow)]
struct PrincipalRow {
    expires_at_unix: i64,
    session_id: Uuid,
    id: Uuid,
    platform_admin: bool,
    root_admin: bool,
    role: String,
    organization_id: Uuid,
    project_id: Option<Uuid>,
}

#[derive(FromRow)]
struct PlatformAdministratorRow {
    operator_id: Uuid,
    name: String,
    email: Option<String>,
    root_admin: bool,
    organization_id: Option<Uuid>,
    organization_name: Option<String>,
    created_at: String,
    granted_at: Option<String>,
    granted_by: Option<String>,
    granted_reason: Option<String>,
}

impl From<PlatformAdministratorRow> for PlatformAdministratorView {
    fn from(row: PlatformAdministratorRow) -> Self {
        Self {
            operator_id: row.operator_id,
            name: row.name,
            email: row.email,
            level: if row.root_admin {
                PlatformAdminLevel::RootAdmin
            } else {
                PlatformAdminLevel::PlatformAdmin
            },
            root_admin: row.root_admin,
            organization_id: row.organization_id,
            organization_name: row.organization_name,
            created_at: row.created_at,
            granted_at: row.granted_at,
            granted_by: row.granted_by,
            granted_reason: row.granted_reason,
        }
    }
}

#[derive(FromRow)]
struct PlatformAdminEventRow {
    id: Uuid,
    operator_id: Uuid,
    operator_name: String,
    operator_email: Option<String>,
    granted: bool,
    role_level: String,
    actor_kind: String,
    actor_operator_id: Option<Uuid>,
    actor_label: String,
    reason: Option<String>,
    created_at: String,
}

impl TryFrom<PlatformAdminEventRow> for PlatformAdminEventView {
    type Error = StoreError;

    fn try_from(row: PlatformAdminEventRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id,
            operator_id: row.operator_id,
            operator_name: row.operator_name,
            operator_email: row.operator_email,
            granted: row.granted,
            role_level: PlatformAdminLevel::parse(&row.role_level)?,
            actor_kind: row.actor_kind,
            actor_operator_id: row.actor_operator_id,
            actor_label: row.actor_label,
            reason: row.reason,
            created_at: row.created_at,
        })
    }
}

#[derive(FromRow)]
struct SessionRow {
    id: Uuid,
    operator_id: Uuid,
    created_at: String,
    expires_at_unix: i64,
    revoked: bool,
}

impl From<SessionRow> for OperatorSessionView {
    fn from(row: SessionRow) -> Self {
        Self {
            id: row.id,
            operator_id: row.operator_id,
            created_at: row.created_at,
            expires_at_unix: row.expires_at_unix,
            revoked: row.revoked,
        }
    }
}

impl Store {
    /// The gateway must require installation authority before calling either
    /// grant method. Tenant ownership and browser activation never grant access.
    pub async fn member_platform_administration(
        &self,
        member: Uuid,
    ) -> Result<Option<bool>, StoreError> {
        Ok(sqlx::query_scalar(
            "SELECT platform_admin FROM admin_operators WHERE id=$1 AND revoked_at IS NULL",
        )
        .bind(member)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn set_member_platform_administration(
        &self,
        member: Uuid,
        enabled: bool,
        expected_enabled: bool,
    ) -> Result<(), StoreError> {
        self.set_member_platform_administration_by(
            member,
            enabled,
            expected_enabled,
            PlatformAdminActor::Installation,
        )
        .await
    }

    pub async fn set_member_platform_administration_by(
        &self,
        member: Uuid,
        enabled: bool,
        expected_enabled: bool,
        actor: PlatformAdminActor,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_tx().await?;
        lock_platform_administrators_in_tx(&mut tx).await?;
        let current: Option<(bool, bool)> = sqlx::query_as(
            "SELECT platform_admin, root_admin FROM admin_operators WHERE id=$1 AND revoked_at IS NULL FOR UPDATE",
        )
        .bind(member)
        .fetch_optional(&mut *tx)
        .await?;
        let (current_platform_admin, current_root_admin) = current.ok_or(StoreError::Conflict)?;
        if current_platform_admin != expected_enabled {
            return Err(StoreError::Conflict);
        }
        if enabled != expected_enabled {
            if !enabled && current_root_admin {
                ensure_another_root_admin_exists_in_tx(&mut tx, member).await?;
            }
            sqlx::query(
                "UPDATE admin_operators \
                 SET platform_admin = $2, root_admin = CASE WHEN $2 THEN root_admin ELSE false END \
                 WHERE id = $1",
            )
            .bind(member)
            .bind(enabled)
            .execute(&mut *tx)
            .await?;
            // Never reactivate a previously elevated browser session on regrant.
            sqlx::query("UPDATE admin_sessions SET admin_mode_until=NULL WHERE operator_id=$1 AND browser_session")
                .bind(member)
                .execute(&mut *tx)
                .await?;
            let (actor_kind, actor_operator_id) = actor.kind_and_id();
            let role_level = if !enabled && current_root_admin {
                PlatformAdminLevel::RootAdmin.as_str()
            } else {
                PlatformAdminLevel::PlatformAdmin.as_str()
            };
            sqlx::query(
                "INSERT INTO platform_admin_events(operator_id, granted, actor_kind, actor_operator_id, role_level) \
                 VALUES($1, $2, $3, $4, $5)",
            )
            .bind(member)
            .bind(enabled)
            .bind(actor_kind)
            .bind(actor_operator_id)
            .bind(role_level)
            .execute(&mut *tx)
            .await?;
        }
        crate::commit_tx(tx).await?;
        Ok(())
    }

    pub async fn list_platform_administrators(
        &self,
    ) -> Result<PlatformAdministratorsSummary, StoreError> {
        let mut tx = self.begin_bounded_read_snapshot().await?;
        let admin_rows: Vec<PlatformAdministratorRow> = sqlx::query_as(
            "SELECT \
                o.id AS operator_id, \
                o.name, \
                COALESCE(c_direct.email, c_ident.email, ai.email) AS email, \
                o.root_admin, \
                o.organization_id, \
                org.name AS organization_name, \
                to_jsonb(o.created_at)#>>'{}' AS created_at, \
                to_jsonb(latest.created_at)#>>'{}' AS granted_at, \
                latest.granted_by, \
                latest.reason AS granted_reason \
             FROM admin_operators o \
             LEFT JOIN organizations org ON org.id = o.organization_id \
             LEFT JOIN account_memberships m ON m.operator_id = o.id \
             LEFT JOIN account_identities ai ON ai.id = COALESCE(m.identity_id, o.id) \
             LEFT JOIN member_password_credentials c_direct ON c_direct.operator_id = o.id \
             LEFT JOIN member_password_credentials c_ident ON c_ident.operator_id = COALESCE(m.identity_id, o.id) \
             LEFT JOIN LATERAL ( \
                 SELECT \
                     e.created_at, \
                     e.reason, \
                     CASE \
                         WHEN e.actor_kind = 'installation' THEN 'Installation administrator' \
                         WHEN e.actor_kind = 'root_admin' THEN COALESCE(actor.name, 'Root administrator') \
                         ELSE 'Database administrator' \
                     END AS granted_by \
                 FROM platform_admin_events e \
                 LEFT JOIN admin_operators actor ON actor.id = e.actor_operator_id \
                 WHERE e.operator_id = o.id AND e.granted \
                 ORDER BY e.created_at DESC, e.id DESC \
                 LIMIT 1 \
             ) latest ON true \
             WHERE o.platform_admin AND o.revoked_at IS NULL \
             ORDER BY o.root_admin DESC, o.created_at ASC, o.id ASC \
             LIMIT 200",
        )
        .fetch_all(&mut *tx)
        .await?;

        let event_rows: Vec<PlatformAdminEventRow> = sqlx::query_as(
            "SELECT \
                e.id, \
                e.operator_id, \
                target.name AS operator_name, \
                COALESCE(c_direct.email, c_ident.email, ai.email) AS operator_email, \
                e.granted, \
                e.role_level, \
                e.actor_kind, \
                e.actor_operator_id, \
                CASE \
                    WHEN e.actor_kind = 'installation' THEN 'Installation administrator' \
                    WHEN e.actor_kind = 'root_admin' THEN COALESCE(actor.name, 'Root administrator') \
                    ELSE 'Database administrator' \
                END AS actor_label, \
                e.reason, \
                to_jsonb(e.created_at)#>>'{}' AS created_at \
             FROM platform_admin_events e \
             JOIN admin_operators target ON target.id = e.operator_id \
             LEFT JOIN admin_operators actor ON actor.id = e.actor_operator_id \
             LEFT JOIN account_memberships m ON m.operator_id = target.id \
             LEFT JOIN account_identities ai ON ai.id = COALESCE(m.identity_id, target.id) \
             LEFT JOIN member_password_credentials c_direct ON c_direct.operator_id = target.id \
             LEFT JOIN member_password_credentials c_ident ON c_ident.operator_id = COALESCE(m.identity_id, target.id) \
             ORDER BY e.created_at DESC, e.id DESC \
             LIMIT 50",
        )
        .fetch_all(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;

        let administrators: Vec<PlatformAdministratorView> =
            admin_rows.into_iter().map(Into::into).collect();
        let root_admin_count = administrators.iter().filter(|a| a.root_admin).count();
        let events = event_rows
            .into_iter()
            .map(PlatformAdminEventView::try_from)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(PlatformAdministratorsSummary {
            root_admin_count,
            administrators,
            events,
        })
    }

    pub async fn grant_platform_administrator(
        &self,
        email: Option<&str>,
        operator_id: Option<Uuid>,
        level: PlatformAdminLevel,
        reason: Option<&str>,
        actor: PlatformAdminActor,
    ) -> Result<PlatformAdministratorView, StoreError> {
        let normalized_reason = normalize_admin_reason(reason)?;
        let normalized_email = match email {
            Some(raw) => Some(
                crate::password_logins::email_address(raw).ok_or(StoreError::InvalidOperator)?,
            ),
            None => None,
        };
        if normalized_email.is_none() && operator_id.is_none() {
            return Err(StoreError::InvalidOperator);
        }

        let mut tx = self.begin_tx().await?;
        lock_platform_administrators_in_tx(&mut tx).await?;

        let target_id = if let Some(id) = operator_id {
            let exists: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM admin_operators WHERE id = $1 AND revoked_at IS NULL FOR UPDATE",
            )
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
            exists.ok_or(StoreError::AdministratorAccountNotFound)?
        } else {
            let Some(ref email_addr) = normalized_email else {
                return Err(StoreError::InvalidOperator);
            };
            let found: Option<Uuid> = sqlx::query_scalar(
                "SELECT o.id \
                 FROM admin_operators o \
                 LEFT JOIN account_memberships m ON m.operator_id = o.id \
                 LEFT JOIN account_identities ai ON ai.id = COALESCE(m.identity_id, o.id) \
                 LEFT JOIN member_password_credentials c_direct ON c_direct.operator_id = o.id \
                 LEFT JOIN member_password_credentials c_ident ON c_ident.operator_id = COALESCE(m.identity_id, o.id) \
                 WHERE o.revoked_at IS NULL \
                   AND (c_direct.email = $1 OR c_ident.email = $1 OR ai.email = $1) \
                 ORDER BY (c_direct.operator_id IS NOT NULL) DESC, \
                          (o.id = COALESCE(m.identity_id, o.id)) DESC, \
                          o.created_at ASC, \
                          o.id ASC \
                 LIMIT 1 \
                 FOR UPDATE OF o",
            )
            .bind(email_addr)
            .fetch_optional(&mut *tx)
            .await?;
            found.ok_or(StoreError::AdministratorAccountNotFound)?
        };

        let (was_platform, was_root): (bool, bool) = sqlx::query_as(
            "SELECT platform_admin, root_admin FROM admin_operators WHERE id = $1 FOR UPDATE",
        )
        .bind(target_id)
        .fetch_one(&mut *tx)
        .await?;

        let want_root = level.is_root();
        if was_root && !want_root {
            ensure_another_root_admin_exists_in_tx(&mut tx, target_id).await?;
        }

        let (actor_kind, actor_operator_id) = actor.kind_and_id();
        if !was_platform || was_root != want_root {
            sqlx::query(
                "UPDATE admin_operators SET platform_admin = true, root_admin = $2 WHERE id = $1",
            )
            .bind(target_id)
            .bind(want_root)
            .execute(&mut *tx)
            .await?;

            if !was_platform {
                // Never reactivate a previously elevated browser session on regrant.
                sqlx::query(
                    "UPDATE admin_sessions SET admin_mode_until = NULL WHERE operator_id = $1 AND browser_session",
                )
                .bind(target_id)
                .execute(&mut *tx)
                .await?;
            }

            if was_root && !want_root {
                sqlx::query(
                    "INSERT INTO platform_admin_events(operator_id, granted, actor_kind, actor_operator_id, role_level, reason) \
                     VALUES($1, false, $2, $3, 'root_admin', $4)",
                )
                .bind(target_id)
                .bind(actor_kind)
                .bind(actor_operator_id)
                .bind(normalized_reason.as_deref())
                .execute(&mut *tx)
                .await?;
            } else {
                sqlx::query(
                    "INSERT INTO platform_admin_events(operator_id, granted, actor_kind, actor_operator_id, role_level, reason) \
                     VALUES($1, true, $2, $3, $4, $5)",
                )
                .bind(target_id)
                .bind(actor_kind)
                .bind(actor_operator_id)
                .bind(level.as_str())
                .bind(normalized_reason.as_deref())
                .execute(&mut *tx)
                .await?;
            }
        }

        let view = fetch_platform_administrator_in_tx(&mut tx, target_id).await?;
        crate::commit_tx(tx).await?;
        Ok(view)
    }

    pub async fn revoke_platform_administrator(
        &self,
        operator_id: Uuid,
        reason: Option<&str>,
        actor: PlatformAdminActor,
    ) -> Result<(), StoreError> {
        let normalized_reason = normalize_admin_reason(reason)?;
        let mut tx = self.begin_tx().await?;
        lock_platform_administrators_in_tx(&mut tx).await?;

        let current: Option<(bool, bool)> = sqlx::query_as(
            "SELECT platform_admin, root_admin FROM admin_operators WHERE id = $1 AND revoked_at IS NULL FOR UPDATE",
        )
        .bind(operator_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (was_platform, was_root) = current.ok_or(StoreError::AdministratorAccountNotFound)?;
        if !was_platform {
            return Err(StoreError::Conflict);
        }
        if was_root {
            ensure_another_root_admin_exists_in_tx(&mut tx, operator_id).await?;
        }

        sqlx::query(
            "UPDATE admin_operators SET platform_admin = false, root_admin = false WHERE id = $1",
        )
        .bind(operator_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE admin_sessions SET admin_mode_until = NULL WHERE operator_id = $1 AND browser_session",
        )
        .bind(operator_id)
        .execute(&mut *tx)
        .await?;

        let (actor_kind, actor_operator_id) = actor.kind_and_id();
        let role_level = if was_root {
            PlatformAdminLevel::RootAdmin.as_str()
        } else {
            PlatformAdminLevel::PlatformAdmin.as_str()
        };
        sqlx::query(
            "INSERT INTO platform_admin_events(operator_id, granted, actor_kind, actor_operator_id, role_level, reason) \
             VALUES($1, false, $2, $3, $4, $5)",
        )
        .bind(operator_id)
        .bind(actor_kind)
        .bind(actor_operator_id)
        .bind(role_level)
        .bind(normalized_reason.as_deref())
        .execute(&mut *tx)
        .await?;

        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Eligibility is a durable grant, separate from this browser session's mode.
    pub async fn browser_admin_mode_available(
        &self,
        principal: OperatorPrincipal,
    ) -> Result<bool, StoreError> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM admin_sessions s JOIN admin_operators o ON o.id=s.operator_id WHERE s.id=$1 AND o.id=$2 AND s.browser_session AND o.platform_admin AND o.revoked_at IS NULL AND s.revoked_at IS NULL AND s.expires_at_unix > extract(epoch FROM clock_timestamp())::bigint)")
            .bind(principal.session_id).bind(principal.id).fetch_one(&self.pool).await?)
    }

    /// Only the authenticated session can change its own mode. Recheck the live
    /// grant and expiry inside the transaction; never infer authority from email.
    pub async fn set_browser_admin_mode(
        &self,
        principal: OperatorPrincipal,
        enabled: bool,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_tx().await?;
        let granted: Option<bool> = sqlx::query_scalar("SELECT platform_admin FROM admin_operators WHERE id=$1 AND revoked_at IS NULL FOR SHARE")
            .bind(principal.id).fetch_optional(&mut *tx).await?;
        if granted.is_none() || (enabled && granted != Some(true)) {
            return Err(StoreError::Unauthorized);
        }
        let changed = sqlx::query("UPDATE admin_sessions SET admin_mode_until=CASE WHEN $3 THEN LEAST(to_timestamp(expires_at_unix),clock_timestamp()+interval '6 hours') ELSE NULL END WHERE id=$1 AND operator_id=$2 AND browser_session AND revoked_at IS NULL AND expires_at_unix > extract(epoch FROM clock_timestamp())::bigint")
            .bind(principal.session_id).bind(principal.id).bind(enabled).execute(&mut *tx).await?;
        if changed.rows_affected() != 1 {
            return Err(StoreError::Unauthorized);
        }
        sqlx::query(
            "INSERT INTO admin_mode_events(operator_id,session_id,enabled) VALUES($1,$2,$3)",
        )
        .bind(principal.id)
        .bind(principal.session_id)
        .bind(enabled)
        .execute(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }

    /// Apply tenant scope before list limits so unrelated tenants cannot hide the caller's resources.
    pub async fn organizations_for_scope(
        &self,
        scope: OperatorScope,
    ) -> Result<Vec<NamedResource>, StoreError> {
        Ok(
            sqlx::query_as("SELECT id,name,slug FROM organizations WHERE id=$1")
                .bind(scope.organization_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn projects_for_scope(
        &self,
        scope: OperatorScope,
    ) -> Result<Vec<NamedResource>, StoreError> {
        Ok(sqlx::query_as(
            "SELECT id,name FROM projects WHERE organization_id=$1 AND ($2::uuid IS NULL OR id=$2) ORDER BY created_at,id LIMIT 1000",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn authenticate_operator(
        &self,
        token: &str,
    ) -> Result<OperatorPrincipal, StoreError> {
        self.authenticate_operator_with_expiry(token)
            .await
            .map(|(principal, _)| principal)
    }

    /// Reads one existing durable session; never issues or extends credentials.
    pub async fn authenticate_operator_with_expiry(
        &self,
        token: &str,
    ) -> Result<(OperatorPrincipal, i64), StoreError> {
        if token.len() < 32 {
            return Err(StoreError::Unauthorized);
        }
        let digest = token_hash(token);
        let principal: Option<PrincipalRow> = sqlx::query_as(
            "SELECT s.expires_at_unix, s.id AS session_id, o.id, \
                    (o.platform_admin AND (NOT s.browser_session OR s.admin_mode_until > clock_timestamp())) IS TRUE AS platform_admin, \
                    (o.root_admin AND o.platform_admin AND (NOT s.browser_session OR s.admin_mode_until > clock_timestamp())) IS TRUE AS root_admin, \
                    o.role, o.organization_id, o.project_id \
             FROM admin_sessions s JOIN admin_operators o ON o.id=s.operator_id \
             WHERE s.token_hash=$1 AND s.expires_at_unix > extract(epoch FROM now())::bigint \
               AND s.revoked_at IS NULL AND o.revoked_at IS NULL",
        )
        .bind(digest.as_slice())
        .fetch_optional(&self.pool)
        .await?;
        let principal = principal.ok_or(StoreError::Unauthorized)?;
        Ok((
            OperatorPrincipal {
                session_id: principal.session_id,
                id: principal.id,
                platform_admin: principal.platform_admin,
                root_admin: principal.root_admin,
                role: OperatorRole::parse(&principal.role)?,
                scope: OperatorScope {
                    organization_id: principal.organization_id,
                    project_id: principal.project_id,
                },
            },
            principal.expires_at_unix,
        ))
    }

    pub async fn operator(&self, id: Uuid) -> Result<Option<OperatorView>, StoreError> {
        let row: Option<OperatorRow> = sqlx::query_as(
            "SELECT id, name, role, organization_id, project_id, revoked_at IS NOT NULL AS revoked \
             FROM admin_operators WHERE id=$1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(OperatorView::try_from).transpose()
    }

    /// Management of a platform identity also requires platform authority.
    /// Callers must separately enforce the ordinary member-management scope.
    pub async fn operator_for_management(
        &self,
        id: Uuid,
        actor: OperatorAuditActor,
    ) -> Result<Option<OperatorView>, StoreError> {
        let (_, actor_id) = actor.kind_and_id();
        let row: Option<OperatorRow> = sqlx::query_as(
            "SELECT id,name,role,organization_id,project_id,revoked_at IS NOT NULL AS revoked \
             FROM admin_operators WHERE id=$1 AND (\
                 (NOT platform_admin AND NOT root_admin) \
                 OR $2 \
                 OR EXISTS(\
                     SELECT 1 FROM admin_operators actor \
                     WHERE actor.id=$3 AND actor.platform_admin AND actor.revoked_at IS NULL \
                       AND (NOT admin_operators.root_admin OR actor.root_admin)\
                 )\
             )",
        )
        .bind(id)
        .bind(actor == OperatorAuditActor::Installation)
        .bind(actor_id)
        .fetch_optional(&self.pool)
        .await?;
        row.map(OperatorView::try_from).transpose()
    }

    /// List operators for installation administrators. Tenant-scoped callers
    /// must use `operators_for_scope` so records from other tenants stay hidden.
    pub async fn operators(&self) -> Result<Vec<OperatorView>, StoreError> {
        let rows: Vec<OperatorRow> = sqlx::query_as(
            "SELECT id, name, role, organization_id, project_id, revoked_at IS NOT NULL AS revoked \
             FROM admin_operators ORDER BY created_at, id LIMIT 1000",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(OperatorView::try_from).collect()
    }

    pub async fn operators_for_scope(
        &self,
        scope: OperatorScope,
    ) -> Result<Vec<OperatorView>, StoreError> {
        let rows: Vec<OperatorRow> = sqlx::query_as(
            "SELECT id, name, role, organization_id, project_id, revoked_at IS NOT NULL AS revoked \
             FROM admin_operators \
             WHERE organization_id=$1 AND ($2::uuid IS NULL OR project_id=$2) \
             ORDER BY created_at, id LIMIT 1000",
        )
        .bind(scope.organization_id)
        .bind(scope.project_id)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(OperatorView::try_from).collect()
    }

    /// Scope before cursor validation so a foreign cursor cannot reveal users.
    pub async fn operator_page(
        &self,
        scope: Option<OperatorScope>,
        after: Option<Uuid>,
        limit: i64,
    ) -> Result<Vec<OperatorView>, StoreError> {
        if !(1..=1001).contains(&limit) {
            return Err(StoreError::InvalidOperator);
        }
        let organization = scope.map(|scope| scope.organization_id);
        let project = scope.and_then(|scope| scope.project_id);
        let mut tx = self.begin_bounded_read_snapshot().await?;
        if let Some(after) = after {
            let visible: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM admin_operators WHERE id=$1 \
                 AND ($2::uuid IS NULL OR organization_id=$2) \
                 AND ($3::uuid IS NULL OR project_id=$3))",
            )
            .bind(after)
            .bind(organization)
            .bind(project)
            .fetch_one(&mut *tx)
            .await?;
            if !visible {
                return Err(StoreError::Conflict);
            }
        }
        let rows: Vec<OperatorRow> = sqlx::query_as(
            "SELECT id,name,role,organization_id,project_id,revoked_at IS NOT NULL AS revoked \
             FROM admin_operators WHERE ($1::uuid IS NULL OR organization_id=$1) \
             AND ($2::uuid IS NULL OR project_id=$2) \
             AND ($3::uuid IS NULL OR (created_at,id) > \
                 (SELECT created_at,id FROM admin_operators WHERE id=$3)) \
             ORDER BY created_at,id LIMIT $4",
        )
        .bind(organization)
        .bind(project)
        .bind(after)
        .bind(limit)
        .fetch_all(&mut *tx)
        .await?;
        crate::commit_tx(tx).await?;
        rows.into_iter().map(OperatorView::try_from).collect()
    }

    pub async fn operator_sessions(
        &self,
        operator_id: Uuid,
    ) -> Result<Vec<OperatorSessionView>, StoreError> {
        let rows: Vec<SessionRow> = sqlx::query_as(
            "SELECT id, operator_id, to_jsonb(created_at)#>>'{}' AS created_at, expires_at_unix, revoked_at IS NOT NULL AS revoked \
             FROM admin_sessions WHERE operator_id=$1 ORDER BY created_at, id LIMIT 1000",
        )
        .bind(operator_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(Into::into).collect())
    }

    pub async fn create_operator(
        &self,
        scope: OperatorScope,
        name: &str,
        role: OperatorRole,
        expires_in_seconds: i64,
        actor: OperatorAuditActor,
    ) -> Result<IssuedOperatorSession, StoreError> {
        validate_operator(name, expires_in_seconds)?;
        let mut tx = self.begin_bounded_recording().await?;
        let organization_exists: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
                .bind(scope.organization_id)
                .fetch_optional(&mut *tx)
                .await?;
        if organization_exists.is_none() {
            return Err(StoreError::Conflict);
        }
        if let Some(project_id) = scope.project_id {
            let project_exists: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM projects WHERE organization_id=$1 AND id=$2 FOR SHARE",
            )
            .bind(scope.organization_id)
            .bind(project_id)
            .fetch_optional(&mut *tx)
            .await?;
            if project_exists.is_none() {
                return Err(StoreError::Conflict);
            }
        }
        let operator_id = Uuid::new_v4();
        sqlx::query("INSERT INTO admin_operators (id, name, role, organization_id, project_id) VALUES ($1, $2, $3, $4, $5)")
            .bind(operator_id)
            .bind(name.trim())
            .bind(role.as_str())
            .bind(scope.organization_id)
            .bind(scope.project_id)
            .execute(&mut *tx)
            .await?;
        crate::account_organization_creation::ensure_operator_identity_in_tx(
            &mut tx,
            operator_id,
            scope.organization_id,
        )
        .await?;
        let issued = issue_session(&mut tx, operator_id, expires_in_seconds).await?;
        insert_operator_audit_event(&mut tx, actor, "operator_created", operator_id, None, scope)
            .await?;
        insert_operator_audit_event(
            &mut tx,
            actor,
            "session_created",
            operator_id,
            Some(issued.session.id),
            scope,
        )
        .await?;
        crate::commit_tx(tx).await?;
        Ok(issued)
    }

    /// Create a durable identity without a temporary token. A receipt and the
    /// identity commit together; replay never creates sessions or restores access.
    pub async fn create_operator_identity(
        &self,
        scope: OperatorScope,
        name: &str,
        role: OperatorRole,
        key_sha256: &[u8],
        actor: OperatorAuditActor,
    ) -> Result<OperatorView, StoreError> {
        self.create_operator_identity_with_password(scope, name, role, None, key_sha256, actor)
            .await
    }

    /// Atomically create a durable identity and optional initial sign-in password
    /// credential in a single PostgreSQL transaction so duplicate-email failures
    /// never leave orphan operator rows.
    pub async fn create_operator_identity_with_password(
        &self,
        scope: OperatorScope,
        name: &str,
        role: OperatorRole,
        password_credential: Option<(&str, &str)>,
        key_sha256: &[u8],
        actor: OperatorAuditActor,
    ) -> Result<OperatorView, StoreError> {
        validate_operator(name, MIN_SESSION_SECONDS)?;
        if key_sha256.len() != 32 {
            return Err(StoreError::Conflict);
        }
        let validated_credential = match password_credential {
            Some((email, password_hash)) => {
                let normalized_email = crate::password_logins::email_address(email)
                    .ok_or(StoreError::InvalidOperator)?;
                if !crate::passwords::supported_password_hash(password_hash) {
                    return Err(StoreError::InvalidOperator);
                }
                Some((normalized_email, password_hash))
            }
            None => None,
        };
        let request_json = match &validated_credential {
            Some((email, _)) => {
                serde_json::json!({"scope":scope,"name":name.trim(),"role":role,"email":email})
            }
            None => serde_json::json!({"scope":scope,"name":name.trim(),"role":role}),
        };
        let request = serde_json::to_vec(&request_json).map_err(|_| StoreError::Conflict)?;
        let digest = Sha256::digest(request).to_vec();
        let mut tx = self.begin_bounded_recording().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('niu-user-create:'||$1::text||':'||encode($2::bytea,'hex'),0))")
            .bind(scope.organization_id.to_string()).bind(key_sha256).execute(&mut *tx).await?;
        let receipt: Option<(Vec<u8>,Uuid)> = sqlx::query_as(
            "SELECT request_sha256,operator_id FROM operator_creation_receipts WHERE organization_id=$1 AND key_sha256=$2",
        ).bind(scope.organization_id).bind(key_sha256).fetch_optional(&mut *tx).await?;
        if let Some((saved, id)) = receipt {
            if saved != digest {
                return Err(StoreError::Conflict);
            }
            let row: Option<OperatorRow> = sqlx::query_as(
                "SELECT id,name,role,organization_id,project_id,revoked_at IS NOT NULL AS revoked FROM admin_operators WHERE id=$1 FOR SHARE",
            ).bind(id).fetch_optional(&mut *tx).await?;
            let row = row.ok_or(StoreError::Conflict)?;
            if row.revoked
                || row.organization_id != Some(scope.organization_id)
                || row.project_id != scope.project_id
            {
                return Err(StoreError::Conflict);
            }
            crate::commit_tx(tx).await?;
            return row.try_into();
        }
        let company: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM organizations WHERE id=$1 FOR SHARE")
                .bind(scope.organization_id)
                .fetch_optional(&mut *tx)
                .await?;
        if company.is_none() {
            return Err(StoreError::Conflict);
        }
        if let Some(project) = scope.project_id {
            let workspace: Option<Uuid> = sqlx::query_scalar(
                "SELECT id FROM projects WHERE id=$1 AND organization_id=$2 FOR SHARE",
            )
            .bind(project)
            .bind(scope.organization_id)
            .fetch_optional(&mut *tx)
            .await?;
            if workspace.is_none() {
                return Err(StoreError::Conflict);
            }
        }
        if let Some((ref email, _)) = validated_credential {
            sqlx::query(
                "SELECT pg_advisory_xact_lock(hashtextextended('niu-registration-email:' || $1, 0))",
            )
            .bind(email)
            .execute(&mut *tx)
            .await?;
            let email_exists: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM member_password_credentials WHERE email = $1)",
            )
            .bind(email)
            .fetch_one(&mut *tx)
            .await?;
            if email_exists {
                return Err(StoreError::RegistrationEmailExists);
            }
        }
        let id = Uuid::new_v4();
        sqlx::query("INSERT INTO admin_operators(id,name,role,organization_id,project_id) VALUES($1,$2,$3,$4,$5)")
            .bind(id).bind(name.trim()).bind(role.as_str()).bind(scope.organization_id).bind(scope.project_id).execute(&mut *tx).await?;
        if let Some((ref email, password_hash)) = validated_credential {
            crate::account_organization_creation::ensure_operator_identity_in_tx(
                &mut tx,
                id,
                scope.organization_id,
            )
            .await?;
            sqlx::query(
                "INSERT INTO member_password_credentials(operator_id,email,password_hash,revision) VALUES($1,$2,$3,1)",
            )
            .bind(id)
            .bind(email)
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
        }
        sqlx::query("INSERT INTO operator_creation_receipts(organization_id,key_sha256,request_sha256,operator_id) VALUES($1,$2,$3,$4)")
            .bind(scope.organization_id).bind(key_sha256).bind(digest).bind(id).execute(&mut *tx).await?;
        insert_operator_audit_event(&mut tx, actor, "operator_created", id, None, scope).await?;
        if validated_credential.is_some() {
            insert_operator_audit_event(&mut tx, actor, "password_changed", id, None, scope)
                .await?;
        }
        crate::commit_tx(tx).await?;
        Ok(OperatorView {
            id,
            name: name.trim().into(),
            role,
            organization_id: Some(scope.organization_id),
            project_id: scope.project_id,
            revoked: false,
        })
    }

    pub async fn create_operator_session(
        &self,
        operator_id: Uuid,
        expires_in_seconds: i64,
        actor: OperatorAuditActor,
    ) -> Result<IssuedOperatorSession, StoreError> {
        validate_operator("operator", expires_in_seconds)?;
        let mut tx = self.begin_bounded_recording().await?;
        let (organization_id, project_id) =
            lock_operator_management_target(&mut tx, operator_id, actor).await?;
        let issued = issue_session(&mut tx, operator_id, expires_in_seconds).await?;
        insert_operator_audit_event(
            &mut tx,
            actor,
            "session_created",
            operator_id,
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

    pub async fn revoke_operator_session(
        &self,
        operator_id: Uuid,
        session_id: Uuid,
        actor: OperatorAuditActor,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        lock_operator_management_target(&mut tx, operator_id, actor).await?;
        let scope: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
            "UPDATE admin_sessions s SET revoked_at=clock_timestamp() \
             FROM admin_operators o \
             WHERE s.operator_id=$1 AND s.id=$2 AND s.revoked_at IS NULL AND o.id=s.operator_id \
             RETURNING o.organization_id,o.project_id",
        )
        .bind(operator_id)
        .bind(session_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (organization_id, project_id) = scope.ok_or(StoreError::Conflict)?;
        insert_operator_audit_event(
            &mut tx,
            actor,
            "session_revoked",
            operator_id,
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

    /// Change only a customer member's role; original scope and sessions remain unchanged.
    pub async fn update_operator_role(
        &self,
        target: Uuid,
        role: OperatorRole,
        expected_role: OperatorRole,
        actor: OperatorAuditActor,
        principal: Option<OperatorPrincipal>,
    ) -> Result<OperatorView, StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let scope: Option<(Option<Uuid>, Option<Uuid>)> =
            sqlx::query_as("SELECT organization_id,project_id FROM admin_operators WHERE id=$1")
                .bind(target)
                .fetch_optional(&mut *tx)
                .await?;
        let (organization, project) = scope.ok_or(StoreError::Conflict)?;
        let organization = organization.ok_or(StoreError::InvalidOperator)?;
        // Serialize role transitions for the whole organization, including all-workspace owners.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(format!("niu-member-role:{organization}"))
            .execute(&mut *tx)
            .await?;
        if let Some(principal) = principal {
            if actor != OperatorAuditActor::Operator(principal.id) || principal.id == target {
                return Err(StoreError::Unauthorized);
            }
            // Operator-before-session locks match revocation and hold current authority until commit.
            let current:Option<(String,Option<Uuid>,Option<Uuid>)>=sqlx::query_as("SELECT role,organization_id,project_id FROM admin_operators WHERE id=$1 AND revoked_at IS NULL FOR SHARE")
                .bind(principal.id).fetch_optional(&mut *tx).await?;
            let (current_role, current_org, current_project) =
                current.ok_or(StoreError::Unauthorized)?;
            if current_role != "owner"
                || current_org != Some(organization)
                || current_project.is_some_and(|p| project != Some(p))
            {
                return Err(StoreError::Unauthorized);
            }
            let active:Option<Uuid>=sqlx::query_scalar("SELECT id FROM admin_sessions WHERE id=$1 AND operator_id=$2 AND revoked_at IS NULL AND expires_at_unix>extract(epoch FROM clock_timestamp()) FOR SHARE")
                .bind(principal.session_id).bind(principal.id).fetch_optional(&mut *tx).await?;
            if active.is_none() {
                return Err(StoreError::Unauthorized);
            }
        } else if actor != OperatorAuditActor::Installation {
            return Err(StoreError::Unauthorized);
        }
        let row:Option<(String,bool,bool)>=sqlx::query_as("SELECT role,platform_admin,revoked_at IS NOT NULL FROM admin_operators WHERE id=$1 AND organization_id=$2 AND project_id IS NOT DISTINCT FROM $3 FOR UPDATE")
            .bind(target).bind(organization).bind(project).fetch_optional(&mut *tx).await?;
        let (before, platform, revoked) = row.ok_or(StoreError::Conflict)?;
        if platform || revoked {
            return Err(StoreError::InvalidOperator);
        }
        if before != expected_role.as_str() {
            return Err(StoreError::Conflict);
        }
        if before != role.as_str() {
            if before == "owner" && role != OperatorRole::Owner {
                let remaining:Vec<Uuid>=sqlx::query_scalar("SELECT id FROM admin_operators WHERE organization_id=$1 AND revoked_at IS NULL AND role='owner' AND id<>$2 AND (project_id IS NULL OR project_id IS NOT DISTINCT FROM $3) ORDER BY id FOR SHARE")
                    .bind(organization).bind(target).bind(project).fetch_all(&mut *tx).await?;
                if remaining.is_empty() {
                    return Err(StoreError::Conflict);
                }
            }
            sqlx::query("UPDATE admin_operators SET role=$2 WHERE id=$1")
                .bind(target)
                .bind(role.as_str())
                .execute(&mut *tx)
                .await?;
            let (actor_kind, actor_id) = actor.kind_and_id();
            sqlx::query("INSERT INTO operator_audit_events(id,action,actor_kind,actor_operator_id,target_operator_id,target_session_id,organization_id,project_id,before_role,after_role) VALUES($1,'role_changed',$2,$3,$4,NULL,$5,$6,$7,$8)")
                .bind(Uuid::new_v4()).bind(actor_kind).bind(actor_id).bind(target).bind(organization).bind(project).bind(&before).bind(role.as_str()).execute(&mut *tx).await?;
        }
        let row:OperatorRow=sqlx::query_as("SELECT id,name,role,organization_id,project_id,revoked_at IS NOT NULL AS revoked FROM admin_operators WHERE id=$1")
            .bind(target).fetch_one(&mut *tx).await?;
        let view = OperatorView::try_from(row)?;
        crate::commit_tx(tx).await?;
        Ok(view)
    }
    pub async fn revoke_operator(
        &self,
        operator_id: Uuid,
        actor: OperatorAuditActor,
    ) -> Result<(), StoreError> {
        let mut tx = self.begin_bounded_recording().await?;
        let scope: Option<(Option<Uuid>, Option<Uuid>)> =
            sqlx::query_as("SELECT organization_id,project_id FROM admin_operators WHERE id=$1")
                .bind(operator_id)
                .fetch_optional(&mut *tx)
                .await?;
        let (organization_id, _) = scope.ok_or(StoreError::Conflict)?;
        let organization_id = organization_id.ok_or(StoreError::Conflict)?;
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
            .bind(format!("niu-member-role:{organization_id}"))
            .execute(&mut *tx)
            .await?;
        lock_operator_management_target(&mut tx, operator_id, actor).await?;
        let row: Option<(String, Option<Uuid>, bool, bool)> = sqlx::query_as(
            "SELECT role,project_id,revoked_at IS NOT NULL,root_admin FROM admin_operators WHERE id=$1 AND organization_id=$2 FOR UPDATE",
        )
        .bind(operator_id)
        .bind(organization_id)
        .fetch_optional(&mut *tx)
        .await?;
        let (role, project_id, revoked, is_root_admin) = row.ok_or(StoreError::Conflict)?;
        if revoked {
            return Err(StoreError::Conflict);
        }
        if is_root_admin {
            lock_platform_administrators_in_tx(&mut tx).await?;
            ensure_another_root_admin_exists_in_tx(&mut tx, operator_id).await?;
        }
        if role == "owner"
            && matches!(actor, OperatorAuditActor::Operator(actor_id) if actor_id != operator_id)
        {
            let remaining: Vec<Uuid> = sqlx::query_scalar(
                "SELECT id FROM admin_operators WHERE organization_id=$1 AND revoked_at IS NULL AND role='owner' AND id<>$2 AND (project_id IS NULL OR project_id IS NOT DISTINCT FROM $3) ORDER BY id FOR SHARE",
            )
            .bind(organization_id)
            .bind(operator_id)
            .bind(project_id)
            .fetch_all(&mut *tx)
            .await?;
            if remaining.is_empty() {
                return Err(StoreError::Conflict);
            }
        }
        sqlx::query(
            "UPDATE admin_operators SET revoked_at=clock_timestamp() \
             WHERE id=$1 AND revoked_at IS NULL",
        )
        .bind(operator_id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE admin_sessions SET revoked_at=clock_timestamp() \
             WHERE operator_id=$1 AND revoked_at IS NULL",
        )
        .bind(operator_id)
        .execute(&mut *tx)
        .await?;
        insert_operator_audit_event(
            &mut tx,
            actor,
            "operator_revoked",
            operator_id,
            None,
            OperatorScope {
                organization_id,
                project_id,
            },
        )
        .await?;
        crate::commit_tx(tx).await?;
        Ok(())
    }
}

/// Lock the target until commit so a concurrent platform grant cannot race the
/// gateway's earlier authorization check. Tenant scope remains a caller duty.
pub(crate) async fn lock_operator_management_target(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    operator_id: Uuid,
    actor: OperatorAuditActor,
) -> Result<(Uuid, Option<Uuid>), StoreError> {
    let target: Option<(Uuid, Option<Uuid>, bool, bool, bool)> = sqlx::query_as(
        "SELECT organization_id,project_id,platform_admin,root_admin,revoked_at IS NOT NULL \
         FROM admin_operators WHERE id=$1 FOR UPDATE",
    )
    .bind(operator_id)
    .fetch_optional(&mut **tx)
    .await?;
    let (organization_id, project_id, platform_admin, root_admin, revoked) =
        target.ok_or(StoreError::Conflict)?;
    if (platform_admin || root_admin)
        && let OperatorAuditActor::Operator(actor_id) = actor
    {
        let permitted: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM admin_operators \
             WHERE id=$1 AND platform_admin AND revoked_at IS NULL AND (NOT $2 OR root_admin))",
        )
        .bind(actor_id)
        .bind(root_admin)
        .fetch_one(&mut **tx)
        .await?;
        if !permitted {
            return Err(StoreError::Unauthorized);
        }
    }
    // Preserve the pre-existing unavailable/revoked-target response. Platform
    // protection above also applies to identities that have been revoked.
    if revoked {
        return Err(StoreError::Conflict);
    }
    Ok((organization_id, project_id))
}

async fn lock_platform_administrators_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<(), StoreError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('niu-platform-administrators', 0))")
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn ensure_another_root_admin_exists_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    excluding_operator_id: Uuid,
) -> Result<(), StoreError> {
    let remaining: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM admin_operators \
         WHERE root_admin AND platform_admin AND revoked_at IS NULL AND id <> $1",
    )
    .bind(excluding_operator_id)
    .fetch_one(&mut **tx)
    .await?;
    if remaining < 1 {
        return Err(StoreError::LastRootAdministrator);
    }
    Ok(())
}

fn normalize_admin_reason(reason: Option<&str>) -> Result<Option<String>, StoreError> {
    let Some(raw) = reason else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.chars().count() > 240 || trimmed.chars().any(char::is_control) {
        return Err(StoreError::InvalidOperator);
    }
    Ok(Some(trimmed.to_owned()))
}

async fn fetch_platform_administrator_in_tx(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    operator_id: Uuid,
) -> Result<PlatformAdministratorView, StoreError> {
    let row: PlatformAdministratorRow = sqlx::query_as(
        "SELECT \
            o.id AS operator_id, \
            o.name, \
            COALESCE(c_direct.email, c_ident.email, ai.email) AS email, \
            o.root_admin, \
            o.organization_id, \
            org.name AS organization_name, \
            to_jsonb(o.created_at)#>>'{}' AS created_at, \
            to_jsonb(latest.created_at)#>>'{}' AS granted_at, \
            latest.granted_by, \
            latest.reason AS granted_reason \
         FROM admin_operators o \
         LEFT JOIN organizations org ON org.id = o.organization_id \
         LEFT JOIN account_memberships m ON m.operator_id = o.id \
         LEFT JOIN account_identities ai ON ai.id = COALESCE(m.identity_id, o.id) \
         LEFT JOIN member_password_credentials c_direct ON c_direct.operator_id = o.id \
         LEFT JOIN member_password_credentials c_ident ON c_ident.operator_id = COALESCE(m.identity_id, o.id) \
         LEFT JOIN LATERAL ( \
             SELECT \
                 e.created_at, \
                 e.reason, \
                 CASE \
                     WHEN e.actor_kind = 'installation' THEN 'Installation administrator' \
                     WHEN e.actor_kind = 'root_admin' THEN COALESCE(actor.name, 'Root administrator') \
                     ELSE 'Database administrator' \
                 END AS granted_by \
             FROM platform_admin_events e \
             LEFT JOIN admin_operators actor ON actor.id = e.actor_operator_id \
             WHERE e.operator_id = o.id AND e.granted \
             ORDER BY e.created_at DESC, e.id DESC \
             LIMIT 1 \
         ) latest ON true \
         WHERE o.id = $1",
    )
    .bind(operator_id)
    .fetch_one(&mut **tx)
    .await?;
    Ok(row.into())
}

pub(crate) async fn issue_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    operator_id: Uuid,
    expires_in_seconds: i64,
) -> Result<IssuedOperatorSession, StoreError> {
    let token = format!(
        "niu_admin_{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    );
    let digest = token_hash(&token);
    let expires_at_unix: i64 = sqlx::query_scalar("SELECT extract(epoch FROM now())::bigint + $1")
        .bind(expires_in_seconds)
        .fetch_one(&mut **tx)
        .await?;
    let session_id = Uuid::new_v4();
    let created_at: String = sqlx::query_scalar(
        "INSERT INTO admin_sessions (id, operator_id, token_hash, expires_at_unix) VALUES ($1, $2, $3, $4) RETURNING to_jsonb(created_at)#>>'{}'",
    )
        .bind(session_id)
        .bind(operator_id)
        .bind(digest.as_slice())
        .bind(expires_at_unix)
        .fetch_one(&mut **tx)
        .await?;
    Ok(IssuedOperatorSession {
        operator_id,
        session: OperatorSessionView {
            id: session_id,
            operator_id,
            created_at,
            expires_at_unix,
            revoked: false,
        },
        token,
    })
}

fn validate_operator(name: &str, ttl: i64) -> Result<(), StoreError> {
    if name.trim().is_empty()
        || name.len() > 200
        || !(MIN_SESSION_SECONDS..=MAX_SESSION_SECONDS).contains(&ttl)
    {
        return Err(StoreError::InvalidOperator);
    }
    Ok(())
}

fn token_hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::OperatorScope;
    use crate::TenantScope;
    use uuid::Uuid;

    #[test]
    fn organization_scope_permits_only_projects_in_its_organization() {
        let organization_id = Uuid::new_v4();
        let other_organization_id = Uuid::new_v4();
        let scope = OperatorScope {
            organization_id,
            project_id: None,
        };

        assert!(scope.permits_project(TenantScope {
            organization_id,
            project_id: Uuid::new_v4(),
        }));
        assert!(!scope.permits_project(TenantScope {
            organization_id: other_organization_id,
            project_id: Uuid::new_v4(),
        }));
    }

    #[test]
    fn project_scope_permits_only_its_exact_tenant() {
        let organization_id = Uuid::new_v4();
        let project_id = Uuid::new_v4();
        let scope = OperatorScope {
            organization_id,
            project_id: Some(project_id),
        };

        assert!(scope.permits_project(TenantScope {
            organization_id,
            project_id,
        }));
        assert!(!scope.permits_project(TenantScope {
            organization_id,
            project_id: Uuid::new_v4(),
        }));
        assert!(!scope.permits_project(TenantScope {
            organization_id: Uuid::new_v4(),
            project_id,
        }));
    }
}
