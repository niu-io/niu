# RFC: Unified Filter & Observer Pipeline and External Guardrail Sidecars

Status: **accepted design direction** (2026-12-22). All five Section 9 decisions are resolved below; this document defines the contract before implementation and is not a live task backlog. Track execution in Beads (`bd`).

## 1. Context & Product Alignment

Niu is **The Model Platform for Agents** ([product-focus.md](../product/product-focus.md)). Its gateway is faithful multi-protocol transport paired with verifiable billing, open public discovery, and explicit human boundary approvals.

This review evaluates [OpenGuardrails](https://github.com/openguardrails/openguardrails) (v7.0.1, Apache-2.0; portions derived from Bifrost Apache-2.0; secret rules ported from Gitleaks v8.x MIT) as both:

1. **A selective engineering reference** for low-overhead Rust data-plane patterns, deterministic local secret redaction, reproducible SSE benchmarks, and agent-friendly CLI conventions.
2. **An optional external sidecar plugin** (`plugins/openguardrails-bridge`) connected through a unified **Filter & Observer pipeline**—never embedded into Niu's core binary and never placed in front of Niu as the public ingress.

Keeping Niu as the sole public listener preserves authoritative pre-dispatch holds, route resolution, post-settlement accounting, and commercial data boundaries. Placing OpenGuardrails behind Niu's pipeline also maintains a clean license and dependency boundary between Niu (`AGPL-3.0-only`) and OpenGuardrails (`Apache-2.0`).

### Related Charter Constraints & Historical Decisions

- **Iron Law 1 (Gateway Pass-Through Charter):** Faithful transport and accounting; never a default content referee; no closed request/response allowlists; never confiscate paid upstream responses; `>= 20 MiB` multimodal transport.
- **Iron Law 2 (Lightweight Hold + Post-Settlement Accounting):** Release holds immediately on deterministic non-executing pre-dispatch denials; settle actual usage honestly after dispatch.
- **Tier 1 Focus / Tier 2 Freeze:** Concentrate engineering on the 4-protocol gateway, billing honesty, public catalog, and `/connect` ergonomics. Avoid expanding into Auto Decider, Evaluations, Events, MCP proxying, sandboxes, or endpoint agents.
- **Preserved privacy consent (`niu-imj`):** Explicit workspace consent and versioned SHA-256 `configuration_fingerprint` bindings remain mandatory before sending workspace text to any external processor.
- **Tool/thinking/multimodal regression guard (`niu-e8z1.27`):** Enabling any local rule or external filter must never break tool-calling agents, extended thinking, or vision/PDF payloads through closed schema allowlists.

## 2. Architecture Review: Current State & Four Gaps

Inspecting the current runtime reveals four structural seams that should be unified rather than extended with another ad-hoc guardrail endpoint:

| # | Current Location | Observed Gap | Consequence |
| --- | --- | --- | --- |
| 1 | `apps/gateway/src/enterprise/runtime.rs` (`EnterpriseRuntime::hooks`) | `PluginHookRegistry` is populated at startup (hardcoded by `module_id` for `request-tagger` and `webhook-audit`), but is never invoked anywhere in `apps/gateway/src/web/inference/` or `apps/gateway/src/guardrails/`. | The documented "One request coordinator" ([capability-contracts.md](capability-contracts.md)) does not yet govern the inference hot path. |
| 2 | `crates/plugin-api/src/lib.rs` (`PolicyHook`, `PolicyStage`, `PolicyDecision`) | Models only `Request`/`Response` and `Allow` / `Deny` / `Redact { json_pointers }`. Has no async shadow/observe trait, no `Observe` decision, no replacement strings, and no stateless `restore` map. | Cannot express `detect_only` shadow audits or reversible redaction (`runtime_restore`). `apps/gateway/src/streaming/output_policy.rs` (`StreamOutputObservation`) solves async observation separately for local output streams only. |
| 3 | `apps/gateway/src/guardrails/` (`input.rs`, `output.rs`, `detector.rs`) | Three disjoint mechanisms coexist: local regex inspection (3 presets: `email_v1`, `api_key_prefix_v1`, `niu_api_key_v1`, one-way `[REDACTED]`), a rigid external detector JSON contract (`verdict: clear\|matched`), and unused `PolicyHook`. | Adding OpenGuardrails directly would create a fourth parallel extension interface. |
| 4 | `apps/gateway/src/enterprise/manifest.rs` | Platform plugins require build-time manifest pinning (`NIU_CORE_GIT_COMMIT`), Unix sockets, and Ed25519 JWS (`NIU_PLUGIN_SIGNING_KEY`). | Ideal for `niu-io/cloud` and `niu-io/enterprise` private plugins, but offers no safe runtime path for an operator-managed external sidecar container (such as `ogr-http`). |

Additional hot-path observation: in `docs/reviews/inference-hot-path-2026-11-06.md`, Niu's sequential benchmark averages ~30.04 PostgreSQL statements/request because admission intent, holds, and audit are committed durably. OpenGuardrails' published 50,382 RPS / 79 µs CPU figure runs with logging/metrics disabled and no transactional database ledger, so raw RPS figures are **not** directly comparable—however, specific Rust data-plane techniques (`mimalloc`, inline streaming without per-chunk channel hops, `ArcSwap` lock-free tables, single-flight recovery probe slots) remain directly applicable.

## 3. Target Architecture: One Pipeline, Two Explicit Modes

Consolidate local guardrails, external detectors (`detector.rs`), `StreamOutputObservation`, and `PluginHookRegistry` behind the single gateway request coordinator envisioned in [capability-contracts.md](capability-contracts.md).

```mermaid
flowchart LR
    Client["Coding Agent / SDK"] --> Coord["Niu Gateway · RequestCoordinator (sole ingress & ledger authority)"]
    Coord -->|"1. pre_dispatch (sync, opt-in only)"| Filter["Inline Filter Chain (local guardrails / sidecar bridge)"]
    Filter -->|"Allow / Observe / Redact(+restore) / Deny"| Coord
    Coord -->|"2. Lightweight Hold + Faithful Dispatch"| Upstream["Model Provider"]
    Upstream -->|"3. Usage Capture + Post-Settlement"| Coord
    Coord -->|"4. post_response (sync, opt-in only)"| Filter
    Coord -.->|"shadow (async bounded queue, drop-on-full)"| Observer["Shadow Observers (e.g., openguardrails-bridge)"]
    Filter -.->|"Unix socket or allowlisted HTTP (consent + fingerprint + timeout)"| Sidecar["OpenGuardrails Sidecar (external process/container)"]
    Observer -.->|"Unix socket or allowlisted HTTP (no backpressure)"| Sidecar
```

### Mode Semantics (Never Conflated)

| Property | Shadow Mode (`shadow` / `ShadowObserver`) | Filter Mode (`filter` / `FilterHook`) |
| --- | --- | --- |
| Execution path | Asynchronous, detached from request latency via bounded channel/semaphore; **drops on full** with counters | Synchronous at `pre_dispatch` or `post_response`, bounded by explicit deadline |
| Latency / availability impact | Zero TTFT impact; plugin outages never affect inference | Adds bounded RTT only for workspaces that opt in; failure obeys explicit `fail_open` or `fail_closed` |
| Allowed outcomes | Observation, tagging, alerting, FP/FN evaluation (read-only) | `Allow`, `Observe` (audit without mutation), `Redact` (with optional stateless `restore` map), `Deny` |
| Mutation / blocking | Forbidden | Allowed only on explicit workspace opt-in and active consent |
| Iron Law 1 alignment | Always compliant | Compliant when opt-in, credential-safe, and settlement-preserving |

### Five Non-Negotiable Core Invariants

1. **Built-in baseline is non-destructive (`observe` by default); mutation/blocking is opt-in:** The built-in lightweight guardrail provider (`niu-guardrails-basic`) ships wired through the unified `FilterHook` slot and enabled by default in **non-mutating `observe` mode** (high-confidence credential/secret-leak metadata alerts only—zero prompt rewriting, zero blocking, zero external calls, zero TTFT overhead). Switching to `redact` (+ streaming `restore`) or `deny`, or routing text to an external sidecar, requires explicit workspace opt-in so faithful pass-through (Iron Law 1) and coding-agent workflows (`niu-e8z1.27`) are never broken unexpectedly.
2. **Cryptographic binding preserved:** Every inline evaluation echoes Niu's core-owned `PolicyBinding` (`policy_id`, `revision`, `stage`, `required`, `input_sha256`, `issued_at_unix_ms`, `expires_at_unix_ms`). Stale, replayed, or mismatched responses fail validation.
3. **Pass-through of unknown/multimodal/tool structures:** Extraction visits supported textual fields only and leaves `tools`, `tool_calls`, extended thinking blocks, citations, and media/PDF parts intact (`niu-e8z1.27`). Never reject unknown modern fields with `UnsupportedContent` unless the operator explicitly selects a strict fail-closed content policy.
4. **Honest billing & cancellation:**
   - A `pre_dispatch` `Deny` occurs before upstream dispatch and releases the reservation immediately (zero customer charge).
   - A `post_response` `Deny` or filter failure **must never suppress usage capture or settlement** for an already-dispatched upstream call. Default post-response failure disposition is `fail_open` + audit signal unless a workspace explicitly enables `required + fail_closed`.
5. **No forged model replies:** Never rewrite a policy block into a fake assistant message (unlike OpenGuardrails' `[OpenGuardrails] ...` `soft_block` rewriting). Return an honest, structured protocol error with a safe `reason_code` and non-sensitive policy reason.

## 4. Proposed Incremental Contract Evolution (`crates/plugin-api`)

Preserve backward compatibility with `niu.plugin.v1` / `niu.extension.v1` while adding the missing primitives needed by both built-in plugins and external bridges:

```rust
// Proposed additive contract sketch (not yet implemented)

pub enum FilterStage {
    PreDispatch,
    PostResponse,
}

pub enum ShadowStage {
    PreDispatch,
    PostResponse,
}

pub struct RedactEdit {
    pub json_pointer: String,
    pub start_byte: usize,
    pub end_byte: usize,
    pub replacement: String,
}

pub enum FilterDecision {
    Allow {
        reason_code: String,
    },
    Observe {
        reason_code: String,
        categories: Vec<String>,
    },
    Redact {
        reason_code: String,
        edits: Vec<RedactEdit>,
        /// Stateless placeholder/substitute -> original text map kept strictly
        /// in-memory for the lifetime of this single exchange (never persisted).
        restore_map: BTreeMap<String, String>,
    },
    Deny {
        reason_code: String,
        /// Safe caller-facing explanation; never echoes matched secret text.
        message: String,
    },
}

pub struct ShadowEvent {
    pub binding: PolicyBinding,
    pub stage: ShadowStage,
    pub protocol: Protocol,
    pub model_alias: String,
    pub payload: Option<Value>,
    pub dropped_prior_count: u64,
}

pub trait ShadowObserver: NiuExtension {
    fn observe<'a>(
        &'a self,
        event: ShadowEvent,
        context: &'a ExtensionContext,
    ) -> ExtensionFuture<'a, ()>;
}
```

### Coordinator Integration Points

1. **`pre_dispatch` (before bounds validation & hold commit):**
   - Run compiled local rules and authorized inline `FilterHook`s against the effective policy revision.
   - Apply `Redact` edits atomically to a request copy (rejecting overlapping or out-of-bounds spans; verifying block rules against **original** text before any redaction, preserving Niu's existing precedence rule).
   - Keep any `restore_map` strictly in request-scoped memory; recompute token bounds and commit admission against the transformed payload.
   - Bind inspected policy revisions and `configuration_fingerprint`s to the attempt so dispatch triggers reject concurrent policy changes.
2. **Async `shadow` tap (post-auth / post-settlement):**
   - Reuse the bounded-slot + `TaskTracker` discipline already proved in `apps/gateway/src/streaming/output_policy.rs` (`StreamOutputObservation`).
   - Enqueue a cloned, header-stripped snapshot via `try_acquire()` / bounded channel. When full, drop immediately, increment a counter metric, and carry `dropped_prior_count` on the next delivered event. Never await a shadow observer on the inference path.
3. **`post_response` & streaming (`StreamUse` negotiation + sliding-window restorer):**
   - Negotiate demand level (`None` / `TextOnly` / `Full`) before consuming upstream SSE—mirroring OpenGuardrails' `StreamUse` concept.
   - Default streaming mode is inline pass-through with zero extra per-request tasks or per-chunk channel hops.
   - **Zero-TTFT-penalty sliding-window streaming restorer (Phase 1 baseline, not deferred):** When a request carries a `restore_map`, emit ordinary SSE text immediately with zero buffering; hold back only the shortest possible trailing prefix (bounded by `max_placeholder_len`, typically 32–64 bytes, safe across UTF-8 and arbitrary chunk splits) when a potential `[` placeholder or configured substitute prefix is seen, then flush immediately once resolved or disproved. O(1) memory overhead, no full-response buffering required for reversible redaction.
   - Reserve bounded full-response buffering (`BufferedOutputPolicy`, `16 MiB` text / `32 MiB` event caps) strictly for workspaces that opt into synchronous semantic/regex `post_response` blocking/redaction.
4. **Unified pluggable guardrails (no special-cased built-in path):**
   - Move Niu's built-in guardrails (`apps/gateway/src/guardrails/`) into a pure crate (`crates/guardrails`) and package the default implementation as a built-in `FilterHook` provider (`niu-guardrails-basic`).
   - Re-express the existing external detector protocol (`schema_version: 1`, `detector_revision`, `verdict: clear|matched`) as an internal adapter implementing `FilterHook`, preserving its consent, `configuration_fingerprint`, `CostMode`, and `verdict` validation guarantees.
   - Operators and distributions can cleanly substitute or chain a professional implementation (`plugins/openguardrails-bridge`, or commercial `compliance` plugins in `niu-io/plugins`) in the exact same slot.
5. **Disconnect / cancellation accounting (decided):**
   - Adopt bounded background completion for **already-dispatched non-streaming** upstream calls when the client disconnects before reading the response: finish reading upstream up to the remaining request deadline, record canonical `usage`, and settle honestly instead of leaving an indefinite `may_have_executed` hold.
   - For **long SSE streams**, continue honoring upstream cancellation when the Provider stops billing on disconnect (per `docs/reference/current-chat-messages-cancellation.md`).

## 5. External Sidecar Security Boundary

Clearly separate two plugin trust tiers so community/self-hosted deployments can run an OpenGuardrails sidecar without weakening `niu-io/cloud` or `niu-io/enterprise` guarantees:

| Attribute | Build-Time Platform Plugins (`EnterpriseRuntime`) | Operator-Configured External Sidecars (New) |
| --- | --- | --- |
| Registration | Immutable `NIU_PLUGIN_MANIFEST_PATH`, pinned to `NIU_CORE_GIT_COMMIT` | Durable PostgreSQL config managed via Admin API/UI (plus TOML/env bootstrap defaults), disabled by default |
| Transport | Private Unix socket only | Private Unix socket, loopback HTTP, or allowlisted HTTPS (`redirect: none`) |
| Auth | Gateway-signed Ed25519 JWS (`aud`, method, path, body digest, `<= 60s` expiry) | Server-env bearer token (never client key, never raw user session) |
| Database / Routes | Own PostgreSQL role & `/api/plugins/v1/{id}/…` routes | Zero direct plugin DB access; config persisted by Niu core, zero public plugin routes exposed |
| Failure scope | Manifest declares `required` vs. optional | Always isolated behind per-sidecar semaphore, timeout, and half-open circuit breaker; never takes down `/readyz` |

### Admin API & Dashboard Surface (Phase 1 Requirement)

Ship management endpoints and UI in Phase 1 alongside deployment bootstrap defaults:

- **Admin API:** Single-word-per-segment routes under `/api/v1/admin/filters` (list/create/update/toggle/health-test external sidecar entries and view active `configuration_fingerprint`, circuit-breaker state, and dropped/error counters; bearer env var name is referenced, never raw secret material returned).
- **Workspace Opt-in:** Compact toggle and explicit consent review under the workspace Guardrails page (preserving `niu-imj` consent + SHA-256 fingerprint re-approval whenever processing semantics or sidecar endpoints change).
- **UI invariants:** Shared shadcn primitives only, `DropdownMenu` for choice controls, single-level `Dialog` for mutations, zero internal UUIDs displayed, durable PostgreSQL source of truth.

### Mandatory Sidecar Controls

- **Explicit consent & versioned fingerprint (`niu-imj`):** Keep `consent_to_external_processing: true`, `authorized_workspaces`, `CostMode`, and `configuration_fingerprint` (SHA-256 over `PROCESSING_REVISION` + normalized endpoint/limits/retention metadata). Any change to extracted fields, payload shape, or sidecar endpoint bumps the fingerprint and requires renewed workspace approval before live dispatch.
- **SSRF & credential hardening:** Validate URL scheme (`https`, or `http` only on loopback), forbid userinfo/query/fragment, disable HTTP redirects, resolve/reuse pinned client via `crate::upstream::client_for_endpoint`, cap request/response byte limits, and strip `Authorization`, `x-niu-api-key`, `X-Forwarded-*`, Provider keys, and procurement/margin metadata before sending.
- **Single-flight half-open circuit breaker:** Adapt OpenGuardrails' `holds.rs` pattern (`ArcSwap` read table + `AtomicU64` single-flight `probe_token` with `PROBE_TIMEOUT_MS` + tiered backoff respecting `Retry-After` and ±10% jitter) so a degraded sidecar neither piles up timeouts nor gets stampeded during recovery.
- **No silent raw-text retention:** Niu logs only safe metadata (`plugin_id`, `stage`, `decision`, `reason_code`, `categories`, `latency_ms`, `binding_revision`, `dropped_count`). Any raw-text finding storage remains inside the operator's external sidecar, outside Niu's core database.

## 6. Bridge Specification: `plugins/openguardrails-bridge`

Package the OpenGuardrails integration as a thin, standalone adapter speaking `POST /api/guardrails/evaluate` over Unix socket or allowlisted HTTP. **Do not** import `ogr-guardrails` or embed SQLite, Ngila, MCP Gateway, Edge CA, or Sandboxes into Niu.

### Protocol & Semantic Mapping

| OpenGuardrails Concept (`POST /api/guardrails/evaluate`) | Niu Mapping | Notes |
| --- | --- | --- |
| `apply_to: "input"` | `FilterStage::PreDispatch` / `ShadowStage::PreDispatch` | Extracts supported text only; preserves tool schemas, thinking, and media untouched |
| `apply_to: "output"` | `FilterStage::PostResponse` / `ShadowStage::PostResponse` | Opt-in only; never blocks settlement of paid upstream response |
| `apply_to: "tool_call" \| "tool_result" \| "mcp_tool_call" \| "mcp_tool_result"` | **Not intercepted** | Agent tool execution and MCP governance stay outside Niu's product boundary |
| `action: "detect_only"` | `FilterDecision::Observe` (or `ShadowObserver` noop-audit) | Recorded as safe metadata; payload unchanged |
| `action: "redact"` (`replace` / `mask` / `hash`, optional `restore: true`) | `FilterDecision::Redact` with `edits` + stateless `restore_map` | Bridge computes minimal byte-range edits against the sent text; `restore_map` never persisted |
| `action: "hard_block"` (OGR HTTP 446) | `FilterDecision::Deny` | Mapped to Niu's native protocol error envelope (e.g., Chat/Responses/Embeddings `403`, Messages `permission_error`, not raw 446) |
| `action: "soft_block"` | `FilterDecision::Deny` with `reason_code: "policy_soft_block"` and safe explanation | **Never** spoofed as an `[OpenGuardrails] ...` assistant message |
| `action: "ask"` (human approval queue) | Unsupported on gateway path (`Deny` in strict mode, `Observe` in shadow) | Gateway HTTP threads never block waiting on external human approval tickets |
| Timeout / 5xx / malformed JSON / oversized body | `PolicyFailureDisposition` (`AllowAndAudit` default in shadow/optional; `Deny` only if `required + fail_closed`) | Always increments error metrics and trips circuit breaker after threshold |

### Recommended Configuration Defaults

```toml
# Illustrative operator configuration (disabled unless explicitly configured)
[external_filters.openguardrails]
enabled = false
mode = "shadow"                  # "shadow" (default) | "filter"
endpoint = "http://127.0.0.1:8080/api/guardrails/evaluate"
api_key_env = "NIU_OGR_API_KEY"
authorized_workspaces = []       # Explicit UUID opt-in required
cost_mode = "declared_unmetered"
timeout_ms = 250                 # Tight default for inline filter; shadow may allow longer
max_concurrency = 16
max_request_bytes = 262144       # 256 KiB textual extract cap
max_response_bytes = 262144
fail_mode = "fail_open"          # "fail_open" | "fail_closed" (required rules only)
```

Rollout discipline for any deployment enabling the bridge: **shadow first** (measure latency, drop rate, and false positives) -> **opt-in `pre_dispatch` secret `redact` (+ `restore`)** -> **opt-in `deny` only where explicitly requested by the workspace owner**.

## 7. Phased Absorption & Architecture Plan

This roadmap sequences high-value, low-risk improvements before bridge integration. Once approved, create/claim individual Beads (`bd`) tasks rather than tracking status in this file.

| Phase | Scope | Key Deliverables |
| --- | --- | --- |
| **Phase 0: Pure Guardrails Extraction, Perf & CLI Foundations** | Zero plugin-API breakage; immediate Tier 1 wins | 1. Extract `apps/gateway/src/guardrails/` into a pure crate (`crates/guardrails`) behind a clean `FilterHook`-ready engine. Ship the built-in open-source `niu-guardrails-basic` rule pack with keyword pre-filter + Shannon entropy threshold secret rules (porting high-confidence Gitleaks MIT / OpenGuardrails Apache-2.0 patterns with `NOTICE` / `THIRD-PARTY-NOTICES.md` attribution) and stateless `redact` / `restore` (numbered placeholders, overlap resolution, digit-layout reshaping). Default active mode: non-mutating `observe` (metadata alerts only).<br>2. Add `ArcSwap` + `AtomicU64` single-flight recovery probe slot and failure-class tiered backoff (respecting `Retry-After` + ±10% jitter) for Provider/key cooldowns (modeling `holds.rs`).<br>3. Add a reproducible concurrent & SSE streaming TTFT benchmark harness (preflight request-count check, steady-state TTFT P99, cgroup CPU/req; separate "with PG ledger" vs. "proxy-only" profiles) and measure `mimalloc` + inline zero-hop streaming gains.<br>4. Build the unified non-interactive Rust CLI (`niu`, shipped via static release archives + thin npm launcher reusing `~/.config/niu/profiles/<name>.json` and `.niu-profile` from `@niu-io/agent-connect`): `-o json`, stable exit codes `0/1/2/3/4`, `doctor`, `launch <agent> --print`, concise `/v1/decisions` debug flag, and SOP updates in coding-agent skills. |
| **Phase 1: Unified Filter / Observer Pipeline + Admin UI** | Additive `plugin-api` evolution + coordinator wiring + management plane | 1. Extend `crates/plugin-api` additively with `ShadowObserver`, `FilterDecision::{Observe, Redact(edits + restore_map), Deny}`, and `StreamUse` negotiation while preserving `niu.plugin.v1` compatibility.<br>2. Wire `niu-guardrails-basic` (swappable default provider), adapted `detector.rs`, `StreamOutputObservation`, and `EnterpriseRuntime::hooks` into one `RequestCoordinator` across `pre_dispatch`, `post_response`, and async `shadow`.<br>3. Implement the **sliding-window streaming placeholder restorer** (O(1) memory, zero TTFT stall when no prefix matches, UTF-8 & chunk-boundary safe).<br>4. Implement bounded background completion for already-dispatched **non-streaming** client disconnects so exact usage settles instead of holding open reservations.<br>5. Ship durable sidecar config storage, `/api/v1/admin/filters` API, and Dashboard Admin + workspace opt-in/consent UI (preserving `niu-imj` SHA-256 fingerprint, SSRF checks, semaphore, timeout, single-flight circuit breaker, drop-on-full shadow queue). |
| **Phase 2: `plugins/openguardrails-bridge`** | Thin external adapter (replaceable Pro slot) | 1. Build standalone `openguardrails-bridge` mapping `POST /api/guardrails/evaluate` per Section 6.<br>2. Validate end-to-end against a real containerized OpenGuardrails instance in `shadow` mode, then opt-in `pre_dispatch` secret `redact` + streaming `restore`, then `deny`.<br>3. Keep all Tier 1 regressions (tool calling, extended thinking, `>= 20 MiB` multimodal, honest accounting) covered by automated tests. |

### What We Deliberately Do Not Adopt

- **Default-on content policing / semantic judging** (Ngila `prompt_injection`/`jailbreak`/`harmful` blocking, HTTP 446 defaults, `OpenAgentLaw`, forged `soft_block` assistant replies).
- **Agent tool-call gating, MCP Gateway, Edge MITM CA proxy (`ogr-edge`), Sandboxes, and A2A Gateway** (outside Niu's product boundary).
- **Semantic response caching, Thompson-sampling auto-routing, and complex CEL rule engines** (conflicts with Tier 2 freeze and explicit-model promise; see `docs/reviews/system-duo-routing-reference-2026-11-04.md`).
- **Enterprise RBAC/DAC/SCIM/gossip clustering and Skill Marketplace** (unnecessary complexity over Niu's single-PostgreSQL deployment model).
- **Core storage of raw flagged prompt text** (conflicts with Niu's privacy defaults).

## 8. Acceptance Criteria for Future Implementation

Before closing Phase 1 / Phase 2 implementation beads:

1. **Non-destructive, zero-overhead default:** Default `niu-guardrails-basic` runs in non-mutating `observe` mode with zero external calls and zero measurable TTFT regression on the SSE streaming benchmark; unconfigured workspaces send zero traffic to external sidecars.
2. **Protocol & multimodal fidelity (`niu-e8z1.27`):** Tool-calling, extended thinking, and vision/PDF requests across all 4 protocols succeed with `niu-guardrails-basic`, shadow observers, and `openguardrails-bridge` enabled.
3. **Sliding-window streaming `redact + restore`:** Arbitrary chunk splits and UTF-8 boundaries across placeholders restore accurately with O(1) memory and zero buffering stall on ordinary text.
4. **Consent & privacy (`niu-imj`):** Absent consent, unauthorized workspace, or stale `configuration_fingerprint` prevents live dispatch to external sidecars; outbound payloads contain zero Provider keys, client tokens, or commercial margin fields.
5. **Shadow isolation & Admin UI hygiene:** Hanging, 500ing, or unreachable shadow sidecars cause zero added error rate and zero tail-latency blowup; full queues drop and increment counters cleanly; Admin/workspace filter UI passes desktop (light/dark) and narrow (`390x844`) browser verification.
6. **Accounting truth:** Pre-dispatch `Deny` releases holds immediately; post-dispatch `Deny`/timeout/error still records usage and settles the attempt; already-dispatched non-streaming client disconnects settle usage via bounded background completion; circuit-breaker recovery admits exactly one probe flight after `Retry-After` expires.
7. **4-Client Live Gate:** Decken, Supen, unmodified Claude Code, and unmodified Codex CLI pass live end-to-end checks before promoting any `release/*` change containing these phases to `main`.

## 9. Resolved Design Decisions (2026-12-22)

1. **Sidecar configuration plane — Admin API & UI included in Phase 1:** Ship durable PostgreSQL-backed Admin API (`/api/v1/admin/filters`) and Dashboard management/workspace opt-in views in Phase 1 alongside TOML/env bootstrap defaults, preserving `niu-imj` consent + SHA-256 `configuration_fingerprint` verification.
2. **Streaming `redact + restore` — sliding-window restorer from day one:** Build the O(1)-memory, zero-TTFT-stall sliding-window streaming placeholder restorer directly in Phase 1 (emitting non-matching text immediately and holding back only potential placeholder/substitute prefixes across chunk and UTF-8 boundaries).
3. **Non-streaming disconnect settlement — enabled (bounded):** Complete already-dispatched non-streaming upstream reads in a bounded background task (capped by remaining request deadline) so exact usage settles instead of leaving open `may_have_executed` holds. Long SSE streams continue honoring upstream cancellation when the Provider stops billing on disconnect.
4. **Built-in guardrails unified & swappable — `niu-guardrails-basic` on in `observe` mode by default:** Extract built-in guardrails into `crates/guardrails` and wire `niu-guardrails-basic` through the exact same `FilterHook` slot as professional plugins (`plugins/openguardrails-bridge` or commercial `compliance` plugins). Enable `niu-guardrails-basic` by default strictly in **non-mutating `observe` mode** (high-confidence secret-leak metadata alerts using Gitleaks MIT / OpenGuardrails Apache-2.0 keyword pre-filter + Shannon entropy rules, with proper `NOTICE` / `THIRD-PARTY-NOTICES.md` attribution)—preserving Iron Law 1 and avoiding unexpected prompt mutation (`niu-e8z1.27`). Workspaces opt into `redact` (+ streaming `restore`), `deny`, or Pro replacement cleanly via the same interface.
5. **`niu` CLI runtime — Rust binary (`apps/cli`) with optional thin npm launcher:** Choose Rust over Node for the unified `niu` CLI so it shares Cargo workspace types/contracts directly (zero TS/Rust drift), ships as a zero-dependency single static binary with ~5 ms startup, integrates cleanly with CI/containers/sandboxes, and guarantees strict JSON/exit-code contracts (`0/1/2/3/4`). Keep `@niu-io/mcp` in Node/TS (MCP ecosystem standard) and preserve full profile compatibility (`~/.config/niu/profiles/<name>.json` and `.niu-profile`) with `@niu-io/agent-connect` (`niu-login` / `niu-profile`), optionally shipping a thin npm wrapper around the prebuilt Rust binary.
