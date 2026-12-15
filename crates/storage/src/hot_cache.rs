//! Bounded, mutation-invalidated short-TTL caches for read-heavy gateway
//! pre-dispatch lookups (`authenticate_with_ip` and `guardrail_snapshot`).
//!
//! Security and accounting invariants remain enforced atomically inside
//! PostgreSQL on every dispatch (`api_keys.revoked_at`, `expires_at`, and
//! `attempts_dispatch_requires_current_model_guardrails`). Local mutations
//! invalidate affected entries synchronously, and dispatch rejections
//! (`Unauthorized` / `GuardrailAdmissionConflict`) invalidate immediately so
//! cross-replica updates converge on the very next request.

use crate::{GuardrailSnapshot, Principal, TenantScope};
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::RwLock,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const AUTH_TTL: Duration = Duration::from_secs(30);
const GUARDRAIL_TTL: Duration = Duration::from_secs(30);
const FUNDING_TTL: Duration = Duration::from_secs(30);
const MAX_AUTH_ENTRIES: usize = 4_096;
const MAX_GUARDRAIL_ENTRIES: usize = 4_096;
const MAX_FUNDING_ENTRIES: usize = 4_096;

#[derive(Clone)]
struct CachedAuth {
    principal: Principal,
    /// `None` corresponds to PostgreSQL `'infinity'::timestamptz`.
    expires_at_unix_ms: Option<i64>,
    cached_at: Instant,
}

#[derive(Clone)]
struct CachedGuardrail {
    snapshot: GuardrailSnapshot,
    cached_at: Instant,
}

type AuthKey = ([u8; 32], Option<IpAddr>);
type GuardrailKey = (Uuid, Uuid, Uuid);
type FundingKey = (Uuid, String);

pub(crate) struct HotPathCaches {
    auth: RwLock<HashMap<AuthKey, CachedAuth>>,
    guardrails: RwLock<HashMap<GuardrailKey, CachedGuardrail>>,
    org_funding: RwLock<HashMap<FundingKey, Instant>>,
}

fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(i64::MAX)
}

impl HotPathCaches {
    pub(crate) fn new() -> Self {
        Self {
            auth: RwLock::new(HashMap::new()),
            guardrails: RwLock::new(HashMap::new()),
            org_funding: RwLock::new(HashMap::new()),
        }
    }

    pub(crate) fn get_auth(
        &self,
        token_hash: [u8; 32],
        source: Option<IpAddr>,
    ) -> Option<Principal> {
        let guard = self.auth.read().ok()?;
        let entry = guard.get(&(token_hash, source))?;
        if entry.cached_at.elapsed() >= AUTH_TTL {
            return None;
        }
        if let Some(expires_at_ms) = entry.expires_at_unix_ms
            && now_unix_ms() >= expires_at_ms
        {
            return None;
        }
        Some(entry.principal.clone())
    }

    pub(crate) fn put_auth(
        &self,
        token_hash: [u8; 32],
        source: Option<IpAddr>,
        principal: Principal,
        expires_at_unix_ms: Option<i64>,
    ) {
        if let Ok(mut guard) = self.auth.write() {
            if guard.len() >= MAX_AUTH_ENTRIES {
                let now = Instant::now();
                guard.retain(|_, entry| now.saturating_duration_since(entry.cached_at) < AUTH_TTL);
                if guard.len() >= MAX_AUTH_ENTRIES {
                    guard.clear();
                }
            }
            guard.insert(
                (token_hash, source),
                CachedAuth {
                    principal,
                    expires_at_unix_ms,
                    cached_at: Instant::now(),
                },
            );
        }
    }

    pub(crate) fn invalidate_auth_key(&self, key_id: Uuid) {
        if let Ok(mut guard) = self.auth.write() {
            guard.retain(|_, entry| entry.principal.key_id() != key_id);
        }
    }

    pub(crate) fn invalidate_auth_organization(&self, organization_id: Uuid) {
        if let Ok(mut guard) = self.auth.write() {
            guard.retain(|_, entry| entry.principal.scope().organization_id != organization_id);
        }
    }

    pub(crate) fn invalidate_auth_scope(&self, scope: TenantScope) {
        if let Ok(mut guard) = self.auth.write() {
            guard.retain(|_, entry| {
                let s = entry.principal.scope();
                !(s.organization_id == scope.organization_id && s.project_id == scope.project_id)
            });
        }
    }

    pub(crate) fn get_guardrail(
        &self,
        scope: TenantScope,
        key_id: Uuid,
    ) -> Option<GuardrailSnapshot> {
        let guard = self.guardrails.read().ok()?;
        let entry = guard.get(&(scope.organization_id, scope.project_id, key_id))?;
        if entry.cached_at.elapsed() >= GUARDRAIL_TTL {
            return None;
        }
        Some(entry.snapshot.clone())
    }

    pub(crate) fn put_guardrail(
        &self,
        scope: TenantScope,
        key_id: Uuid,
        snapshot: GuardrailSnapshot,
    ) {
        if let Ok(mut guard) = self.guardrails.write() {
            if guard.len() >= MAX_GUARDRAIL_ENTRIES {
                let now = Instant::now();
                guard.retain(|_, entry| {
                    now.saturating_duration_since(entry.cached_at) < GUARDRAIL_TTL
                });
                if guard.len() >= MAX_GUARDRAIL_ENTRIES {
                    guard.clear();
                }
            }
            guard.insert(
                (scope.organization_id, scope.project_id, key_id),
                CachedGuardrail {
                    snapshot,
                    cached_at: Instant::now(),
                },
            );
        }
    }

    pub(crate) fn invalidate_guardrail_key(&self, scope: TenantScope, key_id: Uuid) {
        if let Ok(mut guard) = self.guardrails.write() {
            guard.remove(&(scope.organization_id, scope.project_id, key_id));
        }
    }

    pub(crate) fn invalidate_guardrail_scope(&self, scope: TenantScope) {
        if let Ok(mut guard) = self.guardrails.write() {
            guard.retain(|&(org, proj, _), _| {
                !(org == scope.organization_id && proj == scope.project_id)
            });
        }
    }

    pub(crate) fn invalidate_guardrail_organization(&self, organization_id: Uuid) {
        if let Ok(mut guard) = self.guardrails.write() {
            guard.retain(|&(org, _, _), _| org != organization_id);
        }
    }

    pub(crate) fn get_org_funding(&self, organization_id: Uuid, currency: &str) -> bool {
        let Ok(guard) = self.org_funding.read() else {
            return false;
        };
        guard
            .get(&(organization_id, currency.to_owned()))
            .is_some_and(|cached_at| cached_at.elapsed() < FUNDING_TTL)
    }

    pub(crate) fn put_org_funding(&self, organization_id: Uuid, currency: &str) {
        if let Ok(mut guard) = self.org_funding.write() {
            if guard.len() >= MAX_FUNDING_ENTRIES {
                let now = Instant::now();
                guard
                    .retain(|_, cached_at| now.saturating_duration_since(*cached_at) < FUNDING_TTL);
                if guard.len() >= MAX_FUNDING_ENTRIES {
                    guard.clear();
                }
            }
            guard.insert((organization_id, currency.to_owned()), Instant::now());
        }
    }

    pub(crate) fn invalidate_org_funding(&self, organization_id: Uuid) {
        if let Ok(mut guard) = self.org_funding.write() {
            guard.retain(|(org, _), _| *org != organization_id);
        }
    }

    pub(crate) fn invalidate_all_org_funding(&self) {
        if let Ok(mut guard) = self.org_funding.write() {
            guard.clear();
        }
    }
}
