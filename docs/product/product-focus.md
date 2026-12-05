# Product Focus: The Model Platform for Agents

Status: active product charter, reconciled 2026-12-05 with [agent-oriented-principles.md](agent-oriented-principles.md) and [`AGENTS.md`](../../AGENTS.md). Implementation readiness and release promotion remain governed by the live release gate below and the [release matrix](../releases/first-release.md).

## Product North Star

> **Simple on the surface, structurally sound and powerful underneath, built Agent-first: connect once via `/connect` and hand workspace configuration, model selection, routing, and usage over to your coding agent; humans only approve boundaries and spot-check status (via the agent or in the dashboard).**

## Positioning and Promise

**The Model Platform for Agents**

Discover and compare models, configure routing, and manage performance and cost—all through your coding agent.

Coding agents already aim to complete user tasks while balancing quality, latency, reliability, and cost within the user's constraints. Niu supplies trustworthy model and pricing truth, faithful multi-protocol transport, authorized management controls, and verifiable billing/usage evidence. The agent owns task completion and quality/cost decisions; Niu never promises optimal value or task success, and never silently rewrites prompts or substitutes models.

Dashboard surfaces prioritize clarity, boundary approval, and fast spot-checking—not manual form sprawl. Humans set goals and authority, approve `/connect` and spending/access boundaries, and spot-check status either through their agent or in the dashboard.

## Five Product Design Iron Laws

1. **Gateway Pass-Through Charter**: Niu is faithful transport plus accounting, never a content referee. No closed parameter/model/feature allowlists, no confiscation of paid upstream responses (`502`/`403` after dispatch), default-allow modern chat/reasoning/tool/structured-output capabilities, `>= 20 MiB` multimodal transport, and faithful upstream error passthrough.
2. **Lightweight Hold + Post-Settlement Accounting**: Reserve estimated prompt tokens plus a bounded default output hold (never worst-case full context window). Release holds immediately on deterministic non-executing failures across all providers, auto-release on cancel/timeout via bounded TTL, and settle small output overruns as negative balance/arrears rather than blocking ordinary requests.
3. **Callable-Model Truth & Open Public Discovery**: `callable: true` requires end-to-end readiness (active credential, enabled route, published pricing, and live smoke verification). Commercial `/catalog/v1/models` and `/models` are publicly browsable without login, exposing capabilities, context/output limits, and human-readable retail pricing.
4. **Agent-First Ergonomics & Tier 1 / Tier 2 Scope Freeze**: Concentrate engineering on Tier 1 core reliability, gateway compatibility, billing honesty, and agent onboarding. Freeze Tier 2 against feature expansion and keep Tier 2 tools behind opt-in MCP toolset flags.
5. **4-Client Real E2E Release Gate**: Live end-to-end verification with **Decken**, **Supen**, **unmodified Claude Code**, and **unmodified Codex CLI** is mandatory for promoting `release/*` to `main`. Empty-workspace static screenshots or unit tests alone never constitute release acceptance.

## Scope Tiers: Tier 1 Priority vs. Tier 2 Freeze

| Tier | Status | Scope |
| --- | --- | --- |
| **Tier 1** | **Active sole priority** | 4-protocol gateway (OpenAI Chat Completions, OpenAI Responses, Anthropic Messages, Gemini `v1beta`) + image generation; lightweight-hold billing, ledger, and spending limits; open public catalog (`/catalog/v1/models`, `/models`) with verified `callable: true` truth; `/connect` consent flow & lean default MCP server; core workspace, API key, Provider, and request Logs spot-check views. |
| **Tier 2** | **Frozen (opt-in only)** | Video orchestration, Media Assets, Evaluations, Events, Auto Decider, Codex OAuth, and White-label theming. Preserve existing compatibility and security fixes only; no feature expansion; excluded from default MCP toolsets unless opted in via toolset flags. |

## Unified Credit-Governed Model (No Internal vs. Resale Split)

Every Niu deployment runs **one unified workflow**: `Providers -> Standard Pricing -> Customers/Organizations -> Workspaces -> Ledger/Billing`. Never split dashboard navigation, settings, billing, or Provider setup into separate `"Internal use"` and `"Resale"` modes:

- **Self-use and internal postpaid teams** use **`unlimited_credit = true`** (`无限授信`), allowing continuous negative-balance arrears without requiring online payment-gateway setup while still honoring workspace and API key spending limits.
- **External commercial customers** default to prepaid (**`unlimited_credit = false, credit_limit_nanos = 0`**) and may optionally receive an explicitly approved credit limit (`credit_limit_nanos > 0`).
- **Non-spending configuration is never blocked**: Workspace setup (API keys, guardrails, limits, routing, billing reads, saved history) stays usable even before online checkout is configured; readiness checks gate only actual paid model invocation.

## Lightweight Hold + Post-Settlement Accounting

Prepaid accounts fund a shared organization balance across workspaces (credit cards are not a prerequisite; domestic EPay-compatible gateways and Stripe remain supported when configured and qualified). Workspace and API key spending limits apply uniformly across prepaid and `unlimited_credit` accounts.

- **Available capacity**: `balance + approved_credit_limit - outstanding_holds` (unbounded for `unlimited_credit = true` accounts, subject to workspace/key limits).
- **Lightweight pre-dispatch hold**: Estimate prompt cost plus a bounded default output hold so ordinary requests against large-context models are never rejected by worst-case full-context holds.
- **Immediate & bounded release**: Deterministically non-executing failures (4xx validation/auth/upstream rejections before execution across all providers) release holds immediately; cancelled or timed-out streams auto-release via bounded TTL.
- **Post-settlement reconciliation**: Settle actual usage after completion. Small output overruns are recorded honestly as negative balance/arrears on the account ledger rather than hidden, forgiven silently, or used to cripple normal requests.
- **Suspension scope**: Exhausted capacity stops new paid inference only—never sign-in, billing inspection, or top-ups.

## Product Navigation, Providers, and Public Catalog

- **Providers (`/admin/providers`)**: Platform administrators manage upstream model supply under **Providers** (never `"Suppliers"` in product UI; legacy `supplier` identifiers stay internal/compatibility only). Provider detail exposes strictly two tabs—**Configuration** (`配置`: profile, default integration, API keys, model access/discount defaulting to All models at `100%`) and **Analytics** (`统计`: usage, payables, settlements)—with zero Provider member UI.
- **Open Public Catalog (`/models`, `/catalog/v1/models`)**: Unauthenticated visitors browse commercial models, capabilities, context/output limits, and standard retail pricing directly without a login redirect, with a clear Sign-in / Try call to action. Authenticated workspaces preserve scoped `/workspaces/:workspace/models`.
- **Workspaces & API Keys**: Use **workspace** consistently (never `"project"` in product UI). New API keys default to **Never** expiring (`ttl_seconds: null`, with explicit 7d/30d/90d/1y choices) and include tabbed copy-paste quickstarts (`cURL`, `OpenAI JS`, `OpenAI Python`, `Anthropic`, `Gemini`, `Claude Code`, `Codex`, `Cursor`).
- **Global Settings & Admin**: Account, Appearance, Billing, Payments, and About live in the stable global Settings dialog; installation-wide Providers, Customers/Registrations, Standard Pricing, Authentication, Payments, and Platform Settings live under the additive Admin sidebar section. See [ui-consistency-standard.md](../ux/ui-consistency-standard.md).
- **Commercial data boundaries**: Provider purchase prices, upstream expenses, and platform margins are strictly admin-only and never leak into customer UI, APIs, reports, or exports. Enforce boundaries in backend authorization and serialization.
- **Brand & ownership**: Product name is **Niu** (`牛元` in Chinese; never `niu.io` as a brand name). Marketing lives in `niu-io/website`; Niu owns the catalog, dashboard, docs, and APIs under `niu.io` ([repository-ownership.md](../architecture/repository-ownership.md)).

## Product Boundary

| Responsibility | Niu | External Applications & Coding Agents |
| --- | --- | --- |
| Model resources | Verified catalog truth (`callable: true`), 4-protocol pass-through APIs, authorized routing, and access controls | Choose models and policies for task requirements within granted authority |
| Consumption & billing | Lightweight holds, post-settlement customer charges, latency, failures, and verifiable request Logs | Decide what work is worth performing and balance quality/cost tradeoffs |
| Execution | Faithful multi-protocol transport, `>= 20 MiB` multimodal payloads, bounded retries, explicit limits | Task planning, subagents, tools, environments, and schedules |
| Governance & review | `/connect` boundary approvals, workspace/key limits, guardrails, durable audit history | Own host lifecycle, prompt construction, and acceptance criteria |

Niu does not own external LLM telemetry, agent tool logs, subscription quota trading, prompt rewriting, or silent model substitution. External clients use the same public interfaces; community builds never depend on private source.

## Verification & Evidence of Product Value

Product readiness is proven by real end-to-end traffic and reconciled ledger records—never by mock fixtures or empty-workspace screenshots:

1. **4-Client Live Gate**: Decken, Supen, unmodified Claude Code, and unmodified Codex CLI complete real multi-turn/tool/streaming workflows through Niu before promoting `release/*` to `main`.
2. **Callable-Model Truth**: Every model marked `callable: true` in `/catalog/v1/models` and `/v1/models` passes live end-to-end smoke verification.
3. **Accounting Accuracy**: Holds, immediate failure releases, TTL cleanups, and post-settlement charges reconcile cleanly with zero orphaned reservations.
4. **Staging Hygiene**: Clean up all synthetic test orgs, workspaces, users, keys, and records after verification while preserving baseline providers, offers, prices, and prior ledgers.
