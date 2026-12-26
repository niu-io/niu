# Product Focus: The Model Platform for Agents

Active product charter. Administration positioning reviewed on 2026-12-15 alongside [agent-oriented-principles.md](agent-oriented-principles.md) and [`AGENTS.md`](../../AGENTS.md). Implementation readiness and release promotion remain governed by the live release gate below and the [release matrix](../releases/first-release.md).

## Product North Star

> **Simple on the surface, structurally sound and powerful underneath, built Agent-first: connect once via `/connect` and hand workspace configuration, model selection, routing, and usage over to your coding agent; humans only approve boundaries and spot-check status (via the agent or in the dashboard).**

## Positioning and Promise

**The Model Platform for Agents**

Give your agent permission to use models for a task. Keep control of who pays, what the agent may spend and how to check the result.

Coding agents already aim to complete user tasks while balancing quality, latency, reliability, and cost within the user's constraints. Niu supplies trustworthy model and pricing truth, faithful multi-protocol transport, authorized management controls, and verifiable billing/usage evidence. The agent owns task completion and quality/cost decisions; Niu never promises optimal value or task success, and never silently rewrites prompts or substitutes models.

Humans set goals, approve access and spending boundaries through `/connect`, and check results through their agent or the dashboard. An authorized agent must be able to complete ordinary work without sending someone back to configure the dashboard.

## Administration product definition

**A team should be able to make a model available once, keep using it as its sources change, and account for every use.** The person operating the service supplies access and business authority. Niu takes responsibility for making that access work, keeping it within the approved limits and explaining the result.

This defines the target for [step 01 of the administration design plan](admin-design-plan.md). It is a product decision. Evidence of the delivered experience is assessed separately.

### Who benefits and when

The primary operator is responsible for model access on behalf of other people or agents. A small team may have one person doing all of this work. A larger service may separate purchasing, customer administration and finance. The promise must hold in both cases without assuming the person knows how a model company bills or how to recover from a failed request.

| When | What that person needs | Work Niu takes on |
| --- | --- | --- |
| An operator brings a model account to the team | Let authorized people use it without distributing its secret | Establish what can actually be used, apply existing commercial authority, verify the service and maintain it |
| A member or coding agent wants a result | Choose a model suitable for the task and know which workspace pays | Keep the chosen model stable, use an eligible source, deliver the result and account for the charge |
| A service owner changes supply or loses a source | Know who is affected and what continues working | Protect existing service, recover where authorized and identify the exact remaining impact |
| A customer owner delegates use | Know who can spend, under what terms and with what remaining capacity | Apply those boundaries consistently across people, agents and applications |
| An operator checks the business | Explain receipts, charges, costs, liabilities and unresolved differences | Match each amount to its evidence, protect confidential terms and follow up on missing evidence |

### Why use Niu over direct access?

A person with one working key, one application and no need for shared controls may reasonably prefer direct access. The value of Niu must be visible when someone else needs access, the business acquires a second source, an account fails or a bill needs explaining. Those changes should no longer require changes to every application, a round of key distribution, manual switching or a spreadsheet assembled from unrelated records.

Consider a team already using a particular model. The operator connects a second account offering a lower advertised price. The team keeps the same model, integration, permissions and agreed price. Until its terms and eligibility are verified, the second account contributes no usable capacity. The first account keeps serving as long as it remains eligible. When the new account can serve the same request under the same constraints, Niu can use it. The next customer charge follows the customer agreement. The purchase cost follows the account that actually served the request. Both changes are explainable without disclosing procurement to the customer.

This also matters before the team has a second source. When a colleague starts, they should be able to use a permitted model without taking possession of the team’s Provider key. When they leave, their access can end without replacing that key for everyone else. A person operating Niu for their own agent gets the same protection against spending outside the approved scope.

### Product choices and limits

- **One model promise.** A different source is acceptable only when it can honor the selected version, capabilities and applicable restrictions. A similar name alone cannot justify substitution. Preserve native differences in costs even when the customer experience is identical.
- **One ordinary connection decision.** For a supported Provider with existing authority, the operator supplies the missing key and confirms. Niu owns the rest. Requiring the operator to import models, choose a protocol, calculate costs or invent a recovery policy defeats the purpose. Required public schedules and routine commercial preparation belong to Niu. If a supported account cannot run because Niu has not prepared them, that is a product gap. Only a private original or a new grant that Niu cannot obtain under existing authority goes to its owner.
- **One clear owner for each decision.** People set intentions and boundaries. A coding agent can make task tradeoffs within them. Niu chooses among eligible sources of the selected model, manages execution risk and accounts for the outcome. The service must remain usable without asking a person to instruct an assistant to perform routine work.
- **Evidence before confidence.** A saved key, an available model, a permitted customer, a delivered answer, a settled charge and a matched upstream bill answer different questions. Preserve useful results while resolving missing evidence. Never transfer a purchase discrepancy to a customer by silently changing a charge.

An inventory manager would simplify setup but leave continuity and accounting to each team. A broker optimized solely for price could sacrifice the requested capability or conceal a billing condition. An opaque automatic service would make a disputed bill hard to resolve. Niu prioritizes continuity of the chosen service and verifiable money movements within authority. Lowest price, uninterrupted availability and the quality of every model answer are outside that promise.

### How to judge value

Use the same work, authority and observation period when comparing direct use and Niu. Include every started task, including failures, waits, abandonments and unresolved charges. Record the manual decisions and time to a verified result separately. A shorter successful path cannot hide a higher failure rate.

| Test of value | Evidence that matters | What would disprove the benefit |
| --- | --- | --- |
| First authorized use | Time and decisions from an available Provider key to a real answer, the right payer and an explainable charge | A second configuration task, unexplained wait, wrong payer or unusable result |
| A change in supply | Changes required of existing callers, affected requests and time until verified recovery | A duplicate model, a required client edit, an avoidable interruption or a silent substitution |
| One customer request | One request history, all attempts, the applicable tariff, the balance change and release of any reservation | Paying twice for a retry, losing a paid answer or calling an uncertain execution free |
| Operating a service | Proportion and value of charges and costs supported by evidence, age of exceptions and work still required from the operator | An unexplained difference hidden in profit, manual matching of routine transactions or a recurring technical decision |
| Delegated use | The actual principal, authorized scope and result for the same job across clients | Exceeding authority, leaking a secret or making a person repeat a decision already covered |

Count completion by the original user task. Count service impact by distinct customer requests. A source retry adds an attempt, never a new customer task. For money, report separately the share of records with complete evidence, the known amounts by currency and the count of amounts still unknown. Unknown values cannot enter a denominator as zeros. Keep the observation interval and population visible, including first connections that never become usable.

These are evaluation criteria. No adoption, cost saving or reliability result is assumed. The [agent ownership principles](agent-oriented-principles.md), [Provider onboarding requirements](provider-onboarding.md) and [pricing evidence rules](supplier-pricing-continuation.md) define the relevant boundaries.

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

- **Providers (`/admin/providers`)** — Platform administrators manage model supply and inspect the accounts that provide it. Keep Provider member administration out of this scope. A preset supplies its own connection details. A catalog listing or an assumed list price cannot establish account rights or purchase terms. The administration redesign determines presentation after the business design is reviewed.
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
