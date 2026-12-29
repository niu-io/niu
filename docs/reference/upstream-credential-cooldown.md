# Upstream credential cooldown and evidence-only health recovery

## Contract

Migration 0234 introduced `openrouter-auth-cooldown-v1`, migration 0312 generalized it to `gateway-safe-cooldown-v2`, and migration 0491 upgrades both connection cooldowns (`vendor_cooldowns`) and per-model upstream health (`vendor_model_health`) to an **evidence-only recovery** contract shared across real routing, published snapshots, customer/public catalogs, and admin dashboards:

1. **Exact impact scope**:
   - Connection-wide cooldown (`vendor_cooldowns`) triggers on three new confirmed pre-execution failures (`HTTP 401/502/503/529` or connection errors) within a rolling 60-second window, on upstream `HTTP 503/529` with a `Retry-After` header, or on account-scoped `HTTP 402` / `insufficient_quota`.
   - Upstream `HTTP 429` rate limits (`rate_limited`) isolate **only** `(vendor_id, model_alias)` in `vendor_model_health` and respect both integer delta-seconds and RFC 9110 HTTP-date `Retry-After` values (including delays longer than 1 hour) without cooling down healthy sibling models on the same API key.
   - Upstream `HTTP 451` and regional `HTTP 403` (`region_unavailable`) isolate the affected `(vendor_id, model_alias)` and **never** fail over or route around regional restrictions.
   - Upstream `HTTP 403` (`refused`) and `HTTP 404` (`not_found`) isolate only `(vendor_id, model_alias)` across both primary and pooled sibling credentials (`niu_vendor_serves_model`).
   - Uncertain execution, timeouts after dispatch, partial streams, and `HTTP 500` never trigger cooldown and never double-bill.
2. **Cooldown expiry is NOT recovery**:
   - Expiry of `cooldown_until` or `unhealthy_until` only moves the entry from active wait (`cooling_down = true`) to `awaiting_verification = true`.
   - Isolated routes remain `callable: false` in `/catalog/v1/models`, `/v1/models`, `/api/v1/models`, routing pools, published snapshots, and admin provider summaries until new valid execution evidence is recorded for the current credential generation and target model dispatched strictly after the latest failure (`dispatched_at > last_failure_at` / `tripped_at`).
   - Stale in-flight completions dispatched before a newer failure, catalog metadata refreshes, and credential alias renames never clear an active isolation.
3. **No manual bypass, no PUT laundering & strict paid-probe authorization boundary**:
   - `DELETE /api/v1/admin/providers/connections/{vendor}/cooldown` and `DELETE /api/v1/admin/providers/connections/{id}/health` always return `409 verification_evidence_required` without modifying state.
   - `PUT /api/v1/admin/providers/connections/{id}` never clears `vendor_model_health` or `vendor_cooldowns`, never silently re-authorizes commercial offers, and preserves isolation across metadata edits (`name`, `api_base`, `enabled` toggles). Passing `api_key` on an already-configured connection (`has_credential = true`) is rejected with `409 safe_key_rotation_required` and directed to candidate-verified rotation (`POST /api/v1/admin/providers/connections/{id}/rotate`). Re-submitting an identical existing secret is rejected with `409 duplicate_credential`, and enabling a paused credential via `PUT` is rejected with `409 resume_reverification_required` (requiring `POST /resume`).
   - While an explicit upstream `Retry-After` hard wait (`retry_after_until > now()`) is active, **all** verification/probe entrypoints (`POST /health`, `POST /protocols`, `POST /verify`, `POST /resume`, and background `auto_recovery`) refuse probing and return the remaining wait (`429 upstream_retry_after_active` + `Retry-After` header) with zero upstream calls and zero spend.
   - By default, automatic recovery performs only free catalog checks and bounded verified-free execution. Paid checks require explicit consent. The worker never reuses a previous onboarding, verification or rotation budget.
   - A platform administrator can separately authorize automatic HTTP 429 recovery for one commercial key under **Limits & health**. Use the version from `GET /api/v1/admin/providers/connections/{id}/health` with `PUT /api/v1/admin/providers/connections/{id}/recovery`. Each decision is conditional on both the current credential revision and the latest authorization version. Set `authorize_rate_recovery` to true with an explicit USD or CNY total of at most 50,000,000 nanos. It applies to all enabled models on this key for 24 hours, without renewal. Revoke with false and zero. A key revision change invalidates the decision.
   - Only after the upstream wait and local backoff expire can a paid 429 recheck reserve its entire conservative bound. Every reservation reduces the shared limit permanently. Actual cost is recorded separately in platform expenses. Revocation stops new reservations. It cannot cancel already reserved checks. A missing or insufficient grant, currency mismatch, unresolved execution, an unverifiable cost bound or a changed target prevents dispatch. Paid recovery for other errors still needs a one-time verification.
   - When verifying a single saved route, bind approval to both revisions. On `POST /api/v1/admin/providers/connections/{id}/protocols`, `expected_revision` identifies the model and `expected_vendor_revision` identifies the credential. On `POST /api/v1/admin/providers/connections/{id}/health`, `expected_revision` identifies the credential and `expected_model_revision` identifies the model. The latter requires exactly one explicit alias. A stale approval for a new job returns HTTP 409 before a paid request. Refresh the saved model and review the scope again.
   - Use `apply_verified: false` to inspect protocol support without saving capabilities. Applying new protocol flags advances the model revision and leaves purchase prices intact. The prior verification no longer covers that revision. Review a separate one-time access check with the returned `model_revision` and the original credential revision. A replay with the same key and request returns the recorded outcome, including when that request advanced the model revision.
   - Explicit single-run verification via `POST /api/v1/admin/providers/connections/{id}/health` requires `probe_budget_authorized: true`, a client-supplied `idempotency_key`, verified procurement pricing, and a pre-dispatch reservation within `probe_budget_cap_nanos`. Every probe is reserved and settled in `vendor_onboarding_job_probes` and `platform_probe_expenses`; replays verify matching target/parameters and never cross-recover another model. `POST /api/v1/admin/providers/connections/{id}/check` remains a free read-only catalog inspection and never marks a model healthy.
4. **Failover & passthrough fidelity**:
   - When a qualified same-version healthy sibling credential or route exists and pre-execution failure is confirmed (never for `region_unavailable`), single bounded failover succeeds without double billing.
   - When no takeover candidate is available, Niu faithfully returns the original upstream error response and headers (including `Retry-After`), and exhausted pools with temporarily rate-limited or cooling-down candidates surface accurate `429 rate_limit_exceeded` / `503 upstream_credential_cooldown` with live remaining `Retry-After` instead of generic `503 route_pool_unavailable`.

A positive health observation requires a recorded execution or verification job for the current key, upstream model and compatible serving revisions. A legacy row with only a status and no execution evidence stays out of this list. Isolation history remains visible. `unhealthy` in a verification summary counts all dispatched requests that did not establish health, including unconfirmed or uncertain results. Check each result for the reason. Only a matching response with usable output and settled usage inside the reservation can recover the route. A native Messages stream also needs a complete terminal event and final usage. If actual cost exceeds one reservation, Niu records the full expense, stops further paid dispatches for that job and ends only the automatic grant that paid for the overrun. See [Provider onboarding](../product/provider-onboarding.md#read-a-verification-result).

Migration 0492 lets a resolved connection incident reference exactly one customer attempt or one verified probe for the affected model. A budgeted probe that cannot persist its recovery evidence returns an `uncertain` result and does not count as healthy. Its expense and idempotency record remain available.

## Administrative integration

`GET /api/v1/admin/providers/connections/{vendor}/cooldown` and `GET /api/v1/admin/providers/connections/{id}/health` require platform administration and expose:

| Field | Meaning |
| --- | --- |
| `active` / `active_unhealthy` | Whether selection and catalog discovery currently isolate this credential/model (true while waiting AND while `awaiting_verification`) |
| `cooling_down` | Whether the wait window (`cooldown_until` / `unhealthy_until`) is still in the future |
| `awaiting_verification` | Wait window elapsed, still isolated pending new valid execution evidence |
| `retry_after_seconds` / `retry_after_until` / `retry_after_remaining_seconds` | Parsed upstream `Retry-After` hard wait (supports integer seconds and RFC 9110 HTTP-date, including multi-hour/multi-day delays without truncation) |
| `recovered_at` / `recovery_evidence_source` | Timestamp and source (`live_execution`, `bounded_probe`, `onboarding_probe`, `auto_recovery`, `key_rotation`) of the latest verified recovery |
| `auto_recheck_state` / `auto_recheck_blocked_reason` | Bounded recovery status (`idle`, `scheduled`, `in_progress`, `budget_required`, `uncertain_stopped`) and reason |

Unknown credentials return `404`; non-platform callers receive `403`. SDK methods `NiuAdminClient.getVendorCooldown`, `NiuAdminClient.listVendorModelHealth`, and `NiuAdminClient.probeVendorModelHealth` implement this contract.

## Historical verification notes

Earlier live verifications of `openrouter-auth-cooldown-v1` (2026-10-11) validated per-credential PostgreSQL row locking, cross-gateway isolation, pinned in-flight stream continuity, and non-accounting of uncertain timeouts; under migration 0491, timer expiry no longer restores eligibility without new valid execution evidence.
