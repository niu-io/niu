# Agent-Oriented Product Principles

Status: active normative principles, reconciled 2026-12-05 with [product-focus.md](product-focus.md) and [`AGENTS.md`](../../AGENTS.md). Decision record: `niu-aw8`; live execution state stays in Beads (`bd`). Release readiness remains governed by the 4-Client Real E2E Release Gate and [release matrix](../releases/first-release.md).

## Product North Star

> **Simple on the surface, structurally sound and powerful underneath, built Agent-first: connect once via `/connect` and hand workspace configuration, model selection, routing, and usage over to your coding agent; humans only approve boundaries and spot-check status (via the agent or in the dashboard).**

## Positioning and Ownership

**The Model Platform for Agents**

Product terminology: use **workspace** (工作空间), **Provider** (供应商), **Routing** (路由), and **routing policy** (路由策略). Retain `project`, `supplier`, and `pool` only where required by existing API/storage compatibility contracts.

The core promise is giving coding agents trustworthy information and authorized controls so they can configure and operate Niu around their workload. Coding agents own task completion, output judgment, and quality/cost tradeoffs; Niu owns trustworthy model and pricing truth, faithful pass-through transport, authorized configuration execution, and verifiable billing evidence.

| Responsibility | Owner |
| --- | --- |
| Goals, acceptance criteria, spending tolerance, `/connect` approvals, and spot-checking | Human |
| Task planning, model selection, quality/latency/cost tradeoffs, and authorized workspace/routing configuration | Coding agent or application |
| Verified model truth (`callable: true`), faithful 4-protocol pass-through, lightweight-hold billing, authorized controls, and request/usage evidence | Niu |
| General task orchestration, external tools, subagents, and host schedules | External agent host or application |

## Alignment with the Five Iron Laws and Scope Tiers

These principles operate strictly inside the Product Design Charter defined in [`AGENTS.md`](../../AGENTS.md) and [product-focus.md](product-focus.md):

1. **Gateway Pass-Through Charter**: Never act as a content referee, never impose closed parameter allowlists, never confiscate paid upstream responses (`502`/`403` after dispatch), support `>= 20 MiB` multimodal payloads, and pass upstream errors faithfully.
2. **Lightweight Hold + Post-Settlement Accounting**: Reserve prompt estimate plus bounded default output hold (never full-context worst-case), release holds immediately on deterministic non-executing failures across all providers, auto-release via bounded TTL on cancel/timeout, and settle small overruns honestly as negative balance/arrears.
3. **Callable-Model Truth & Open Public Discovery**: Only mark models `callable: true` when end-to-end readiness and live smoke checks pass. Keep `/catalog/v1/models` and `/models` publicly browsable without login so both humans and unauthenticated agents can inspect capabilities, limits, and standard pricing before connecting.
4. **Tier 1 Priority & Tier 2 Freeze**: Focus agent ergonomics on **Tier 1** (4-protocol gateway + image generation, honest billing/holds, public catalog, `/connect` + lean core MCP, and workspace/key/provider/logs inspection). Keep **Tier 2** (Video orchestration, Media Assets, Evaluations, Events, Auto Decider, Codex OAuth, White-label theming) frozen against feature expansion and excluded from the default MCP toolset unless explicitly opted in.
5. **4-Client Real E2E Release Gate**: Decken, Supen, unmodified Claude Code, and unmodified Codex CLI must pass real live end-to-end tests before `release/* -> main` promotion.

## Three Product Pillars

The public narrative is **Agent-friendly · Cost-efficient · High-performance**.

- **Agent-friendly**: Connect once via `/connect` (defaulting to `invocation_allowed = true`, `allowed_models = ["*"]`, 30-day TTL with explicit Never/7d/90d/365d options), discover models and limits directly via `/llms.txt`, `/catalog/v1/models`, `/v1/models/{id}`, `/v1/credits`, `/v1/auth/key`, and lean MCP tools, and recover cleanly from errors without human relaying.
- **Cost-efficient**: Agents inspect published customer prices, balance/credits, and settled request evidence to pick models and configure routing within user constraints—without platform guarantees of optimal value or silent model substitution.
- **High-performance**: Faithful pass-through execution with inspectable latency, reliability, usage, and streaming reasoning/usage telemetry (`stream_options.include_usage`).

## Information Sufficient for Decisions

Expose structured, scoped interfaces so agents never need a human to copy-paste dashboard state:

- **Catalog & capabilities**: Public `/catalog/v1/models` and key-scoped `/v1/models` / `/v1/models/{id}` exposing verified `callable` status, protocols, context/output limits, and customer retail pricing.
- **Account & key readiness**: `/v1/auth/key` and `/v1/credits` exposing active key scope, remaining balance/credit mode (`unlimited_credit` vs. prepaid/credit limit), and spending limits.
- **Execution & billing evidence**: Request and attempt outcomes, latency, token usage, upstream failure codes, and settled customer charges with stable correlation references.

Missing information remains unknown. A saved configuration is not a live capability check; catalog listing is not authorization; a low token price is not proof of lower task cost. Confidential Provider purchase prices and platform margins never enter customer interfaces.

## Unified Credit-Governed Onboarding (No Internal vs. Resale Split)

Niu does not split Provider onboarding, billing, or dashboard navigation into separate `"Internal use"` vs. `"Resale"` modes. Every installation uses one unified credit-governed model (`Providers -> Standard Pricing -> Customers -> Workspaces -> Ledger`):

- **Self-use / internal teams** run on **`unlimited_credit = true`** accounts so they can operate continuously without configuring an online payment gateway while preserving workspace and API key spending limits.
- **Prepaid / commercial customers** run on **`unlimited_credit = false`** accounts funded via verified balance top-ups or an explicitly approved credit limit, governed by lightweight pre-dispatch holds and honest post-settlement accounting.
- **Built-in Provider presets** supply correct adapter and endpoint defaults without fabricating unconfigured inventory; unconfigured Providers clearly report **Pending setup** rather than **Disabled**.

## Management Sufficient for Action & Lean MCP

Design management APIs and MCP tools so an authorized agent can inspect, configure, and verify state directly within its granted scope:

- **Lean default MCP surface**: Default MCP toolsets expose high-signal Tier 1 workflows (key/credit inspection, catalog discovery, inference/comparison, request diagnostics, and authorized core management). Frozen Tier 2 domains (Video, Media Assets, Evaluations, Events) stay behind opt-in toolset configuration so agent tool context stays fast and uncluttered.
- **Safe mutations**: Enforce authorization server-side; support idempotency, revision/conflict handling, atomic multi-entity provisioning, and readback verification. An agent integration never elevates a workspace key into administrator authority.
- **Clean approval handoffs**: `/connect` presents one unified consent panel where the human approves workspace, model scope, invocation permission, and TTL once, then hands execution back to the agent.

## Native Integrations & Host Boundaries

Host-native coding-agent plugins and configurations (Claude Code, Codex CLI, Cursor) complement MCP using the same underlying gateway and authorization contracts:

- Keep optimization and model-selection policy with the agent rather than hard-coding rankings inside plugins.
- Keep MCP, API, and SDK untranslated; distinguish **coding-agent plugins** from server-side Niu plugins and distinguish host lifecycle hooks from Tier 2 platform events.
- Connecting an agent to Niu never requires intercepting unrelated subscriptions or collecting external agent telemetry.

## Human Surfaces & Agent Documentation

Design for a human who will not read a manual before starting:

1. **Minimal human reading**: Short orientation + agent-led onboarding (`/connect` and copy-paste quickstarts). Remaining reference material (`/llms.txt`, `/docs/inference.md`, OpenAPI, SDK guides) primarily serves coding agents ([agent-documentation.md](../development/agent-documentation.md)).
2. **Focused spot-check dashboard**: Keep `/models`, Generations/Playground (with collapsible streaming reasoning and untouched default temperature), API Keys (defaulting to Never expiry with tabbed SDK quickstarts), Activity/Logs, and Admin Providers/Pricing clean, scannable, and free of form sprawl ([ui-consistency-standard.md](../ux/ui-consistency-standard.md)).

## Refactoring Acceptance Criteria

Evaluate every Tier 1 change against these checks and track evidence in Beads:

- Can a new coding agent discover capabilities, pricing, prerequisites, and limits directly (via `/llms.txt`, `/catalog/v1/models`, `/v1/auth/key`, `/v1/credits`, or lean MCP) without human relaying?
- Does the gateway pass modern requests, multimodal payloads (`>= 20 MiB`), streaming reasoning/usage, and upstream errors faithfully without closed allowlists or response confiscation?
- Do lightweight holds, immediate failure releases, TTL expiry, and post-settlement arrears behave honestly and reconcile cleanly?
- Can the human approve boundaries once via `/connect` and spot-check status cleanly in the dashboard?
- Do Decken, Supen, unmodified Claude Code, and unmodified Codex CLI pass live end-to-end before release promotion?
