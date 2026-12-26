//! Lock-free cooldown table with single-flight recovery probe slots and
//! failure-class tiered backoff.
//!
//! Readers perform a single atomic load via `ArcSwap`; per-entry waits, rungs,
//! counters, and half-open probe slots are atomics so the hot request path
//! never takes a mutex. Modeled on OpenGuardrails `adaptive_routing/holds.rs`
//! (Apache-2.0) and reused by both Provider/key cooldowns and external
//! sidecar circuit breakers.

use arc_swap::ArcSwap;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

/// Initial backoff rung (30 s).
pub const LADDER_START_MS: u64 = 30_000;
/// Floor for an explicit upstream `Retry-After` wait hint (10 s).
pub const MIN_HINT_MS: u64 = 10_000;
/// Automatically free a probe slot if its holder never reports back (5 min).
pub const PROBE_TIMEOUT_MS: u64 = 5 * 60_000;

/// Failure categories with distinct backoff ceilings and hold scopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FailureClass {
    Credential,
    Quota,
    ModelAccess,
    RegionBlocked,
    ModelGone,
    RateLimited,
    Transient,
}

impl FailureClass {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Credential => "credential",
            Self::Quota => "quota",
            Self::ModelAccess => "model_access",
            Self::RegionBlocked => "region_blocked",
            Self::ModelGone => "model_gone",
            Self::RateLimited => "rate_limited",
            Self::Transient => "transient",
        }
    }

    pub fn cap_ms(self) -> u64 {
        match self {
            Self::Credential | Self::RegionBlocked => 15 * 60_000,
            Self::Quota | Self::ModelAccess => 5 * 60_000,
            Self::ModelGone => 30 * 60_000,
            Self::RateLimited | Self::Transient => 2 * 60_000,
        }
    }

    /// Whether this refusal should cool down the entire credential/key rather
    /// than a single model alias.
    pub fn whole_key(self) -> bool {
        matches!(self, Self::Credential | Self::Quota)
    }

    pub fn top_rung(self) -> u8 {
        let cap = self.cap_ms();
        let mut rung = 0u8;
        while rung < 20 && LADDER_START_MS.saturating_mul(1u64 << rung) < cap {
            rung += 1;
        }
        rung
    }
}

/// Compute the wait duration for `(class, rung, hint_ms)`.
/// Explicit provider hints are honored as given with a 10 s floor; otherwise
/// exponential backoff doubles from 30 s up to `class.cap_ms()` with optional
/// +/-10% jitter. Returns `(wait_ms, from_provider)`.
pub fn compute_wait_ms(
    class: FailureClass,
    rung: u8,
    hint_ms: Option<u64>,
    jitter: bool,
) -> (u64, bool) {
    if let Some(hint) = hint_ms {
        return (hint.max(MIN_HINT_MS), true);
    }
    let base = LADDER_START_MS
        .saturating_mul(1u64 << rung.min(20))
        .min(class.cap_ms());
    if !jitter {
        return (base, false);
    }
    // Lightweight deterministic-free jitter in [0.9, 1.1) without adding `rand`.
    let frac = jitter_unit_f64();
    let scaled = (base as f64 * (0.9 + 0.2 * frac)).round() as u64;
    (scaled.max(1), false)
}

fn jitter_unit_f64() -> f64 {
    static SEED: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);
    let mut x = SEED.fetch_add(0x9e37_79b9_7f4a_7c15, Relaxed);
    // SplitMix64 finalizer.
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    (x >> 11) as f64 / ((1u64 << 53) as f64)
}

static PROBE_TOKENS: AtomicU64 = AtomicU64::new(1);

fn next_probe_token() -> u64 {
    PROBE_TOKENS.fetch_add(1, Relaxed)
}

/// Snapshot of a cooldown entry for admin/diagnostics inspection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoldSnapshot {
    pub scope: String,
    pub target: Option<String>,
    pub class: FailureClass,
    pub since_ms: u64,
    pub until_ms: u64,
    pub rung: u8,
    pub wait_ms: u64,
    pub provider_hint: bool,
    pub probing: bool,
    pub checks: u32,
    pub failed_checks: u32,
}

#[derive(Debug)]
struct HoldEntry {
    scope: String,
    target: Option<String>,
    class: FailureClass,
    since_ms: u64,
    until_ms: AtomicU64,
    rung: AtomicU8,
    wait_ms: AtomicU64,
    provider_hint: AtomicBool,
    checks: AtomicU32,
    failed_checks: AtomicU32,
    probe_token: AtomicU64,
    probe_at_ms: AtomicU64,
}

impl HoldEntry {
    fn new(
        scope: String,
        target: Option<String>,
        class: FailureClass,
        now_ms: u64,
        hint_ms: Option<u64>,
        jitter: bool,
    ) -> Self {
        let (wait, hinted) = compute_wait_ms(class, 0, hint_ms, jitter);
        Self {
            scope,
            target,
            class,
            since_ms: now_ms,
            until_ms: AtomicU64::new(now_ms.saturating_add(wait)),
            rung: AtomicU8::new(0),
            wait_ms: AtomicU64::new(wait),
            provider_hint: AtomicBool::new(hinted),
            checks: AtomicU32::new(0),
            failed_checks: AtomicU32::new(0),
            probe_token: AtomicU64::new(0),
            probe_at_ms: AtomicU64::new(0),
        }
    }

    fn due(&self, now_ms: u64) -> bool {
        now_ms >= self.until_ms.load(Relaxed)
    }

    fn probing(&self, now_ms: u64) -> bool {
        self.probe_token.load(Relaxed) != 0
            && now_ms.saturating_sub(self.probe_at_ms.load(Relaxed)) < PROBE_TIMEOUT_MS
    }

    fn try_claim_probe(&self, now_ms: u64) -> Option<u64> {
        if !self.due(now_ms) || self.probing(now_ms) {
            return None;
        }
        let current = self.probe_token.load(Relaxed);
        let token = next_probe_token();
        self.probe_token
            .compare_exchange(current, token, Relaxed, Relaxed)
            .ok()?;
        self.probe_at_ms.store(now_ms, Relaxed);
        self.checks.fetch_add(1, Relaxed);
        Some(token)
    }

    fn release_probe(&self, token: u64) {
        if token != 0 {
            let _ = self
                .probe_token
                .compare_exchange(token, 0, Relaxed, Relaxed);
        }
    }

    fn rehold(&self, now_ms: u64, climb: bool, hint_ms: Option<u64>, jitter: bool) {
        let current_rung = self.rung.load(Relaxed);
        let next_rung = if climb && hint_ms.is_none() {
            current_rung.saturating_add(1).min(self.class.top_rung())
        } else {
            current_rung
        };
        let (wait, hinted) = compute_wait_ms(self.class, next_rung, hint_ms, jitter);
        self.rung.store(next_rung, Relaxed);
        self.wait_ms.store(wait, Relaxed);
        self.provider_hint.store(hinted, Relaxed);
        self.until_ms.store(now_ms.saturating_add(wait), Relaxed);
    }

    fn snapshot(&self, now_ms: u64) -> HoldSnapshot {
        HoldSnapshot {
            scope: self.scope.clone(),
            target: self.target.clone(),
            class: self.class,
            since_ms: self.since_ms,
            until_ms: self.until_ms.load(Relaxed),
            rung: self.rung.load(Relaxed),
            wait_ms: self.wait_ms.load(Relaxed),
            provider_hint: self.provider_hint.load(Relaxed),
            probing: self.probing(now_ms),
            checks: self.checks.load(Relaxed),
            failed_checks: self.failed_checks.load(Relaxed),
        }
    }
}

#[derive(Default, Clone)]
struct ScopeHolds {
    whole: Option<Arc<HoldEntry>>,
    targets: HashMap<String, Arc<HoldEntry>>,
}

impl ScopeHolds {
    fn is_empty(&self) -> bool {
        self.whole.is_none() && self.targets.is_empty()
    }

    fn applicable(&self, target: Option<&str>) -> Option<&Arc<HoldEntry>> {
        self.whole
            .as_ref()
            .or_else(|| target.and_then(|t| self.targets.get(t)))
    }
}

type HoldMap = HashMap<String, ScopeHolds>;

/// Result of checking a `(scope, target)` against active cooldowns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// No active cooldown; proceed normally.
    Allowed,
    /// Cooldown expired and this caller won the single-flight probe token.
    /// Must call `record_success` / `record_failure` / `release_probe`.
    Probe { token: u64 },
    /// Actively cooling down (or another probe is already in flight).
    Blocked { retry_after_ms: u64, probing: bool },
}

/// Copy-on-write cooldown table with wait-free hot-path reads.
pub struct CooldownTable {
    holds: ArcSwap<HoldMap>,
    write_lock: std::sync::Mutex<()>,
    jitter: bool,
}

impl Default for CooldownTable {
    fn default() -> Self {
        Self::new(true)
    }
}

impl CooldownTable {
    pub fn new(jitter: bool) -> Self {
        Self {
            holds: ArcSwap::from_pointee(HoldMap::new()),
            write_lock: std::sync::Mutex::new(()),
            jitter,
        }
    }

    /// Check whether `(scope, target)` may execute now.
    /// Lock-free on the fast path.
    pub fn check_or_claim_probe(
        &self,
        scope: &str,
        target: Option<&str>,
        now_ms: u64,
    ) -> Admission {
        let map = self.holds.load();
        let Some(entry) = map.get(scope).and_then(|s| s.applicable(target)) else {
            return Admission::Allowed;
        };
        if let Some(token) = entry.try_claim_probe(now_ms) {
            return Admission::Probe { token };
        }
        let until = entry.until_ms.load(Relaxed);
        Admission::Blocked {
            retry_after_ms: until.saturating_sub(now_ms),
            probing: entry.probing(now_ms),
        }
    }

    /// Record a refusal/failure. Re-holds existing entries (climbing the backoff
    /// ladder when no provider `Retry-After` hint was supplied) or inserts a new hold.
    pub fn record_failure(
        &self,
        scope: &str,
        target: Option<&str>,
        class: FailureClass,
        hint_ms: Option<u64>,
        probe_token: Option<u64>,
        now_ms: u64,
    ) {
        let scoped_target = if class.whole_key() { None } else { target };
        {
            let map = self.holds.load();
            if let Some(existing) = map.get(scope).and_then(|s| match scoped_target {
                None => s.whole.as_ref(),
                Some(t) => s.targets.get(t),
            }) {
                let is_probe =
                    probe_token.is_some_and(|t| t != 0 && existing.probe_token.load(Relaxed) == t);
                if is_probe {
                    existing.failed_checks.fetch_add(1, Relaxed);
                    existing.rehold(now_ms, true, hint_ms, self.jitter);
                    existing.release_probe(probe_token.unwrap_or(0));
                } else {
                    existing.rehold(now_ms, false, hint_ms, self.jitter);
                }
                return;
            }
        }
        let Ok(_guard) = self.write_lock.lock() else {
            return;
        };
        let mut next = (**self.holds.load()).clone();
        let entry = Arc::new(HoldEntry::new(
            scope.to_owned(),
            scoped_target.map(str::to_owned),
            class,
            now_ms,
            hint_ms,
            self.jitter,
        ));
        let sh = next.entry(scope.to_owned()).or_default();
        match scoped_target {
            None => sh.whole = Some(entry),
            Some(t) => {
                sh.targets.insert(t.to_owned(), entry);
            }
        }
        self.holds.store(Arc::new(next));
    }

    /// Release an in-flight probe slot without clearing the hold (e.g., cancelled before send).
    pub fn release_probe(&self, scope: &str, target: Option<&str>, token: u64) {
        let map = self.holds.load();
        if let Some(entry) = map.get(scope).and_then(|s| s.applicable(target)) {
            entry.release_probe(token);
        }
    }

    /// Clear matching holds after a verified recovery success (or explicit admin release).
    pub fn clear(&self, scope: &str, target: Option<&str>) {
        let Ok(_guard) = self.write_lock.lock() else {
            return;
        };
        let current = self.holds.load();
        if !current.contains_key(scope) {
            return;
        }
        let mut next = (**current).clone();
        if let Some(sh) = next.get_mut(scope) {
            match target {
                None => {
                    sh.whole = None;
                    sh.targets.clear();
                }
                Some(t) => {
                    sh.targets.remove(t);
                }
            }
            if sh.is_empty() {
                next.remove(scope);
            }
        }
        self.holds.store(Arc::new(next));
    }

    /// Return current hold snapshots for diagnostics or Admin APIs.
    pub fn snapshots(&self, now_ms: u64) -> Vec<HoldSnapshot> {
        let map = self.holds.load();
        let mut out = Vec::new();
        for sh in map.values() {
            if let Some(h) = &sh.whole {
                out.push(h.snapshot(now_ms));
            }
            for h in sh.targets.values() {
                out.push(h.snapshot(now_ms));
            }
        }
        out.sort_by(|a, b| (&a.scope, &a.target).cmp(&(&b.scope, &b.target)));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_flight_probe_prevents_stampede_and_climbs_ladder() {
        let table = CooldownTable::new(false);
        table.record_failure(
            "vendor-a",
            Some("gpt-5"),
            FailureClass::RateLimited,
            None,
            None,
            1_000,
        );
        // Active cooldown blocks callers.
        assert!(matches!(
            table.check_or_claim_probe("vendor-a", Some("gpt-5"), 2_000),
            Admission::Blocked {
                probing: false,
                retry_after_ms: 29_000
            }
        ));
        // After 30 s, only the first caller wins the probe slot.
        let first = table.check_or_claim_probe("vendor-a", Some("gpt-5"), 31_000);
        let Admission::Probe { token } = first else {
            panic!("expected probe permit, got {first:?}");
        };
        assert!(matches!(
            table.check_or_claim_probe("vendor-a", Some("gpt-5"), 31_005),
            Admission::Blocked { probing: true, .. }
        ));
        // Failed probe climbs from 30 s -> 60 s and frees the probe slot.
        table.record_failure(
            "vendor-a",
            Some("gpt-5"),
            FailureClass::RateLimited,
            None,
            Some(token),
            31_100,
        );
        assert!(matches!(
            table.check_or_claim_probe("vendor-a", Some("gpt-5"), 32_000),
            Admission::Blocked { probing: false, retry_after_ms } if retry_after_ms == 59_100
        ));
        // Successful probe clears hold.
        table.clear("vendor-a", Some("gpt-5"));
        assert_eq!(
            table.check_or_claim_probe("vendor-a", Some("gpt-5"), 32_100),
            Admission::Allowed
        );
    }

    #[test]
    fn explicit_retry_after_floor_and_whole_key_scope_apply() {
        assert_eq!(
            compute_wait_ms(FailureClass::RateLimited, 0, Some(500), false),
            (MIN_HINT_MS, true)
        );
        assert_eq!(
            compute_wait_ms(FailureClass::ModelGone, 10, None, false),
            (30 * 60_000, false)
        );
        let table = CooldownTable::new(false);
        table.record_failure(
            "vendor-b",
            Some("model-x"),
            FailureClass::Credential,
            None,
            None,
            0,
        );
        // Credential refusal applies across every model on that key.
        assert!(matches!(
            table.check_or_claim_probe("vendor-b", Some("model-y"), 1_000),
            Admission::Blocked { .. }
        ));
        // Stale probe slot auto-releases after PROBE_TIMEOUT_MS.
        let Admission::Probe { .. } =
            table.check_or_claim_probe("vendor-b", Some("model-y"), 30_000)
        else {
            panic!("expected first probe");
        };
        assert!(matches!(
            table.check_or_claim_probe("vendor-b", Some("model-y"), 30_000 + PROBE_TIMEOUT_MS + 1),
            Admission::Probe { .. }
        ));
    }

    #[test]
    fn jitter_stays_within_ten_percent_band() {
        for _ in 0..64 {
            let (w, hinted) = compute_wait_ms(FailureClass::Transient, 0, None, true);
            assert!(!hinted);
            assert!(
                (27_000..=33_000).contains(&w),
                "unexpected jittered wait {w}"
            );
        }
    }
}
