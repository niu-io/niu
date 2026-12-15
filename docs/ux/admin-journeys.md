# Niu administration design

Target interaction design. This document describes intended behavior. A running product still needs independent verification before acceptance.

## Decision rule

Keep an interruption only when the operator holds a missing secret, chooses a business outcome, or authorizes a consequential change. For each other decision specify the input signal, automatic action, explanation and recovery. If evidence goes missing, retain the last verified state with its timestamp, mark it stale and reconcile. Never infer a successful write from a closed dialog.

## Navigation and visual order

Keep existing readable links and redirects. Use one navigation rail with Overview, Models, Providers, Pricing, Customers, Finance & usage, Activity and Settings. Activity opens incidents and audit history as sibling views. Custom routing lives under advanced model management. Preserve deep links, filters and back navigation. An incident opens the affected record, with a return path to the same incident.

Use one heading per page. Put the answer in the first line, the affected object and time below it, and at most one primary action beside it. Use a compact list for repeated objects. Reserve color for exceptions and the next action. Use existing shared primitives, theme tokens, and a single dialog. A compact preset dialog contains the Provider name, one masked API key input with a Get key link, Cancel and Confirm. Only a replacement needs the existing key identity. At 390 px retain 16 px gutters, wrap actions below the status, and keep the outcome, identity and action visible without horizontal scrolling. Long technical details live in an expandable evidence section. No empty card above actionable content. Preserve focus on return, announce progress politely and associate field errors with inputs.

## Provider journey

1. From an empty overview the single action is Connect a provider. Open the directory with focus on search. Show official names and recognized model families in one searchable list. Search for Gemini finds Google AI Studio. Put custom endpoints last. A connected provider stays in the same searchable list, above unconnected presets. Its name opens provider detail and activity.
2. A new provider shows the name, model family and Settings. A connected Provider keeps Settings in place and identifies existing credentials by masked suffix, stable number and status. Show key identities directly with the latest verification and last business use. A saved key has a stable ordinal and a safe suffix. Show Never used separately from Never checked. No credential value, destination URL, internal alias or protocol in the preset form. Custom endpoints require an explicit destination and separate credential consent.
3. Settings with no key opens the one-field dialog. Link Google directly to https://aistudio.google.com/apikey. Confirm starts a durable operation. Open the same readable Provider detail URL as subsequent Settings visits. Show the exact key and its server-confirmed progress. Allow navigation away. With keys present, keep Add key beside the group heading. Each row opens its own details with Replace and the applicable Pause or Resume action. Keep both keys visible for a pair, including when their tails match. For larger groups retain a serving key beside the targeted key and disclose the total. Never infer that a new key should replace the first one. The replacement dialog identifies the exact old key. Do not submit blank changes.
4. Before any chargeable check, deduplicate within authorized owner, provider and endpoint scope by protected equality of complete credentials. A repeated key focuses the existing row and announces that nothing changed. Equal suffixes remain distinguishable by stable label and creation time. Never expose cross-tenant existence. A paused duplicate stays paused. Rotation preserves existing service until verification succeeds. Pause and Resume are independent actions. Show affected models and automatic fallback before a service interruption.
5. Confirm saves the credential. Perform bounded verification under existing platform authority. A missing spending grant requires a separate decision by its authorized owner. Use minimal probes, reuse current evidence, respect spending boundaries and never bill verification as customer traffic. Track discovery, model eligibility, verification, pricing and publication server-side. Resume across logout, refresh and interrupted writes. Reconcile uncertain outcomes before retry. Do not require a browser tab, manual import or user-managed backoff.
6. Present results incrementally. Put Use directly on each verified model beside the saved key group. Open a fresh conversation for the chosen model in the authorized workspace. Show the payer and customer rate before sending. Never select a payer by list order. Show the usable count and automatically resolving exceptions separately. If the operator lacks workspace access, show the verified model list without granting access. Never trigger a paid customer request on navigation.
7. Customers choose a model once. Version and capability compatibility determine equivalence. Keep existing public IDs stable and route by permission, capability, verified health and cost within policy. Each request records the selected source privately. Never retry a potentially executed request without safe deduplication. Preserve paid responses and settle once.

| Observed state | Visible result | System behavior |
| --- | --- | --- |
| No key | Set up access | Ask for the key only |
| Verification in progress | Checking access, started time | Resume after refresh and show independent per-model progress |
| Credential rejected | Replace key, previous service status | Preserve previous key and stop retries with rejected credentials |
| Temporary outage or quota | Affected models, fallback and next check | Back off, use a verified alternative and restore automatically |
| Partial availability | Available count and affected count | Keep healthy models usable, retry failed stages independently |
| Unverified price or cost increase | Affected models and financial protection | Keep valid terms, isolate unsafe supply, recompute and restore when safe |
| No valid source | Temporarily unavailable, no new charge | Prevent new dispatch, reconcile prior in-flight requests separately |
| Settled | Usage, charged amount and balance change | Link to an authorized receipt and immutable effective rate |

See [Provider onboarding](../product/provider-onboarding.md) for the detailed navigation, authorization and workspace selection rules.

## Purchase evidence and customer charges

The Provider detail page shows native purchase schedules to authorized administrators. A scheduled price refresh is automatic. If the only source is a private agreement, accept the original document in the relevant account. Keep list prices, discounts, expected cost, Provider bills, actual payments and allocated expenses distinct. Show the original units, effective dates and complete conditions, including time bands and per-meter prices. Never flatten a direct schedule to a historical intermediary average. Follow the [pricing and reconciliation requirements](../product/supplier-pricing-continuation.md).

Keep the answer visible during settlement. A customer sees one charge for a billable operation, the usage breakdown and any outstanding hold. A release timestamp needs explicit evidence. A cleared hold cannot establish whether an attempt executed. Count requests once in the reconciliation summary, preserve separate attempts in detail and keep account-only exceptions separate. Withhold confirmed margin when revenue or expense evidence is incomplete.

## Recovery and concurrency

Reserve protected credential equality within the authorized scope before any paid check. Concurrent submissions, including rotations on different rows, share pending progress. A repeat never resumes a paused key. An administrator can distinguish credentials with matching suffixes by their stable labels and creation times. An old key without a safe hint still has a durable identity. New or replacement secrets never enter history, analytics or error messages.

Keep candidate material encrypted and bound to the intended operation and credential revision. Revalidate the revision and job ownership immediately before writing. Pause, replacement or cancellation supersedes obsolete work. Reclaim expired jobs after restart. For unknown upstream outcomes, reconcile actual execution before any replay. An exhausted retry budget must produce a visible outcome and an accountable recovery path. Never leave a perpetual verification message or promise a retry without a scheduled job.

## Screen decisions

| Surface | First answer and action | Automated work and evidence |
| --- | --- | --- |
| Overview | Can customers use models now? Show impact first, then available models, last successful request and settlement | Collapse downstream symptoms under one cause. Separate no traffic, unknown and healthy. Show a human action only when recovery needs one |
| Provider details | Which key is working? Show key rows followed by models and usage | Link failed checks to their latest attempt and scheduled recovery. Keep disabled keys visible. Hide endpoint mechanics for presets |
| Provider usage | What ran, what is owed and what failed? | Separate verification and billable activity. Offer Record external payment only with a payable amount. Preview payee, currency and balance. Reconcile repeated receipts |
| Pricing | What will a customer pay? Search by model, show effective rate and coverage | Use verified exact rate schedules, currency, context tiers, cache, modalities and effective dates. Preserve contracts. Under authorized policy initialize missing terms automatically. Never silently overwrite a shared tariff, use a prefix guess or assume missing costs are zero |
| Routing | Which source served this model and why? | Default selection needs no pool. Advanced overrides start with the objective, simulate impact and allow rollback. Hide weights and expressions until explicitly requested |
| Customers | Who can use the service? Show balance, spending boundary and access | Keep filters on return. Mobile rows expand for workspace and price scope. Create with email and intended access. Default to prepaid and least privilege. Provision atomically and send a revocable one-time invite |
| Customer overview | What can this customer spend? | Preview debt offset, active holds and post-change exposure. Generate transaction identity server-side. Reconcile uncertain payments. Separate gifts from receipts. Require explicit unlimited credit approval |
| Customer pricing and access | What does this account inherit? | Resolve effective terms and accessible models. Show exclusions and reasons. Retain customer context while fixing a dependency. Keep custom prices optional |
| Registration and administrators | Who needs authorization? | Display actual registration policy with pending requests. Show changes in effective rights before grant, verify identity, retain reauthentication, record revocation and return to queue |
| Finance and usage | Are receipts, deductions and payables reconciled? | Show unmatched amount, age and automated recovery first. Keep period and timezone across statement, cash, model margin and export. Zero samples cannot establish reconciliation |
| Incidents and audit | What changed, who was affected and is it resolved? | One timeline across administrative actions, checks, routing, financial effects and recovery. Filter by time, actor and object. Deep-link to the related evidence. Hide secrets and internal identifiers |
| Settings | Which policies are effective? | Show currency, active billing mode, actual payment readiness and verification time. Keep setup details behind the relevant change action |
| Payments and units | Can money be collected and credited safely? | Check merchant configuration, callback and posting independently. Isolate test funds. A mode change previews affected balances, conversion and rollback in one review. Keep the previous mode until consistent |
| Legacy branding | What will customers see? | Keep this opt-in surface out of default navigation under the Tier 2 freeze. Preserve authorized existing previews and restoration |

## Changes with financial consequences

Show the receipt, amount, currency, counterparty and resulting balance before recording an external payment. An ambiguous payment remains under reconciliation and cannot be submitted a second time. Separate gifts, verified receipts, reversals, synthetic funds and actual business activity. A temporary upstream outage cannot turn missing cost into profit. Credit changes show current debt, outstanding holds, maximum new exposure and affected workspaces. Do not preselect an increase.

During unit conversion keep the previous mode effective until all accounts, conversion rules, prices and holds agree. Present one review covering affected balances and outstanding transactions. Preserve original currencies and units on historical statements. Recheck the preview immediately before publication, and keep existing terms on failure. Hide inactive unit tabs and recover old links into the effective pricing view.

## Observability and review

A receipt links the public model, time, billable categories, rate version, hold, release, settlement, currency and balance delta. Operators can additionally inspect credential label, source, attempts, Provider payable and margin. Enforce that boundary in serialization, exports and authorization. Preserve each historical settlement through future pricing or routing changes.

Review the entire journey without coaching. Start empty, connect Google, return mid-check, then identify the usable model and verify a real request against independent ledger records. Repeat with duplicate keys, matching suffixes, rejected rotation, provider outage, stale rates, a second source and replayed submissions. Inspect both customer and operator views. Require proof of continuity, financial correctness and recovery. Reopen design if a user must interpret a technical setting, reconstruct a result across pages or guess whether a write took effect. A prototype cannot establish production behavior.
