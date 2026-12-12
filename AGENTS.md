# Niu Public Repository

## Product North Star

> **Simple on the surface, structurally sound and powerful underneath, built Agent-first: connect once via `/connect` and hand workspace configuration, model selection, routing, and usage over to your coding agent; humans only approve boundaries and spot-check status (via the agent or in the dashboard).**

Niu is **The Model Platform for Agents**. Coding agents own task completion and quality/cost tradeoffs; Niu owns trustworthy model/pricing truth, faithful multi-protocol transport, authorized controls, and verifiable billing evidence. Dashboard surfaces prioritize clarity, boundary approval, and fast spot-checking — never manual form sprawl. Follow [product-focus.md](docs/product/product-focus.md), [agent-oriented-principles.md](docs/product/agent-oriented-principles.md), and [agent-documentation.md](docs/development/agent-documentation.md).

## Product Design Charter: 5 Iron Laws

1. **Gateway Pass-Through Charter**: Niu is faithful transport + accounting, never a content referee. No closed parameter/model/feature allowlists, no confiscation of paid upstream responses (`502`/`403` after dispatch), default-allow modern chat/reasoning/tool/structured-output capabilities, `>= 20 MiB` multimodal transport, and faithful upstream error passthrough.
2. **Lightweight Hold + Post-Settlement Accounting**: Estimate prompt tokens plus a bounded default output hold (never worst-case full context window). Release holds immediately on deterministic non-executing failures across all providers, auto-release on cancel/timeout via bounded TTL, and settle small output overruns as negative balance/arrears rather than blocking ordinary requests.
3. **Callable-Model Truth & Open Public Discovery**: `callable: true` requires end-to-end readiness (active credential, enabled route, published pricing, and live smoke verification). Commercial `/catalog/v1/models` and `/models` are publicly browsable without login, showing capabilities, limits, and human-readable pricing.
4. **Agent-First Ergonomics & Tier 1 / Tier 2 Scope Freeze**:
   - **Tier 1 (sole priority)**: 4-protocol gateway (OpenAI Chat/Responses, Anthropic Messages, Gemini `v1beta`) + image generation, honest lightweight-hold billing, open public catalog, `/connect` + lean core MCP, and clean workspace/key/provider/logs spot-check views.
   - **Tier 2 (frozen)**: Video orchestration, Media Assets, Evaluations, Events, Auto Decider, Codex OAuth, and White-label theming are frozen against feature expansion and hidden behind opt-in MCP toolset flags.
5. **4-Client Real E2E Release Gate**: Live end-to-end verification with **Decken**, **Supen**, **unmodified Claude Code**, and **unmodified Codex CLI** is mandatory for promoting `release/*` to `main`. Empty-workspace static screenshots or unit tests alone never constitute release acceptance.

## Operator Decisions

- **Unified credit-governed model**: No `"Internal use"` vs. `"Resale"` product/UI split. Every deployment runs one unified flow (`Providers -> Standard Pricing -> Customers -> Workspaces -> Ledger`); self-use/postpaid accounts use `unlimited_credit = true`, external customers default to prepaid (`unlimited_credit = false, credit_limit_nanos = 0`).
- **Tier 1 focus, Tier 2 freeze**: Spend engineering effort on Tier 1 reliability, gateway compatibility, honest billing, and agent onboarding. Keep Tier 2 out of default paths and MCP defaults.
- **Honest accounting & real-client verification**: Lightweight holds + post-settlement arrears keep real agent sessions running; the 4-client real E2E gate blocks `release/* -> main` promotion until all four clients pass live.

## Brand & Public-Repository Boundary

- Write product docs in English. Product name is **Niu** (never `niu.io` or `NIU.IO`; reserve `niu.io` for URLs/config). Chinese brand name is **牛元** (`Niu 牛元` when paired; `牛刀` is retired).
- Marketing source lives in `niu-io/website`; Niu owns catalog, dashboard, docs, and APIs under `niu.io` (`docs/architecture/repository-ownership.md`). Community builds never depend on website or private source.
- Public tree only: never commit internal research, enterprise source, private issue URLs, local paths, customer records, or secrets. Keep selectively reused modules small, traceable, and license-attributed.

## Workflow, Branching & Operations

- **Beads (`bd`)**: Primary work tracker (`docs/development/beads.md`). Run `bd prime` at start/compaction; use `bd ready`, `bd show <id>`, `bd update <id> --claim`, and a distinct public-safe `BEADS_ACTOR`. Search before creating review beads; never maintain a second live backlog in Markdown. Close beads only with acceptance evidence; keep Dolt + issue snapshots synchronized.
- **Branch model (`docs/development/branching.md`)**: Branch product work from `release/0.4` (`release/<minor>`), merge verified work back into `release/<minor>`, and push to `origin`. `main` is production and receives only staging-accepted `release/<minor>`. Never commit product changes directly to `main` or force-push `main`/`release/*`.
- **API routes**: Single word per route segment unless a compound is strictly needed for meaning or external compatibility. Keep handlers, OpenAPI, SDKs, tests, and docs synchronized.
- **Staging acceptance**: Verify deployed behavior through public or authenticated APIs, the dashboard, and real clients. Start without SSH. If host access is unavailable, continue all independent checks and mark only the checks that require host access as unverified. The four-client release gate still applies.
- **Host operations**: Use SSH for authorized host-level inspection and configuration. Keep credentials outside git. Coordinate through Supen only when explicitly requested.
- **Staging cleanup**: After staging tests, clean up all synthetic orgs/workspaces/users/keys/records and disable temporary qualification connections while preserving baseline providers, offers, prices, and prior ledgers.

## UI & Product Engineering Hard Rules

All detailed visual, CSS, layout, copy, and interaction invariants live in **[docs/ux/ui-consistency-standard.md](docs/ux/ui-consistency-standard.md)**. Core non-negotiable rules:

- **Shared shadcn primitives**: Use installed shadcn components (`Button`, `Input`, `Textarea`, `Checkbox`, `Label`, `Dialog`, `DropdownMenu`, `Popover`, `Sidebar`, `Tabs`, `Card`, `Badge`, `Alert`, `Table`, `Tooltip`) directly. Never build parallel wrappers or substitute raw native controls.
- **Choice controls (`DropdownMenu` only)**: NEVER use native `<select>`/`<option>`, shadcn `Select`, or custom select abstractions anywhere in the UI (`docs/ux/menu-review-2026-11-01.md`). Compose shadcn `DropdownMenu` directly with right-aligned checkmarks.
- **Dialogs & tabs**: Keep management pages scannable; page-level mutations open single-level shadcn `Dialog`s (never nested dialogs, inline edit takeovers, or full-dialog loading skeletons). Promote top-level section tabs to `#dashboard-page-tabs` and scope nested `<Tabs>` inside content/dialogs with `<PageHeaderTabsTargetContext.Provider value="">`.
- **Icons**: Lucide React and Tabler Icons only (no Phosphor/IconPark); never append trailing arrows to button labels.
- **Terminology, URLs & privacy**: Use **workspace** (never `project` in UI) and **Provider** (never `Supplier` in UI). Never display internal UUIDs/GUIDs in UI. Use durable readable `slug` URLs (`docs/reference/readable-product-urls.md`).
- **Durable backend truth & security**: Backend DB is the source of truth (never browser-only persistence). Multi-entity onboarding (`customers`, `members`) commits atomically in one transaction. Passwords enforce `MIN_PASSWORD_CHARACTERS = 8` (max 1024 UTF-8 bytes). Never display raw SQL/storage/HTML/fetch errors in UI (`user-facing-error.ts`).
- **Commercial data boundaries**: Provider purchase prices, upstream expenses, and platform margins are admin-only and strictly excluded from customer UI, APIs, reports, and exports at backend serialization/authorization boundaries.
- **User-reported issues are global requirements**: Fix the systemic root cause in the shared primitive/stylesheet/contract, sweep all sibling occurrences repo-wide, codify the invariant in `docs/ux/ui-consistency-standard.md`, and add an automated regression test (`PrimitivesConsistency.test.tsx` or Rust tests). Verify rendered desktop (light/dark) and narrow (`390x844`) views in a real browser before completing UI work.
