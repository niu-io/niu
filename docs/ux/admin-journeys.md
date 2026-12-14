# Niu administration design

Proposed interaction contract for niu-b5il. This describes target behavior. Implementation belongs to niux. The design owner resolves interaction questions, reviews rendered work and independently accepts or returns each journey. Beads tracks delivery.

## Decision rule

Keep an interruption only when the operator holds a missing secret, chooses a business outcome, or authorizes a consequential change. For each other decision specify the input signal, automatic action, explanation and recovery. If evidence goes missing, retain the last verified state with its timestamp, mark it stale and reconcile. Never infer a successful write from a closed dialog.

## Navigation and visual order

Keep existing readable links and redirects. Use one navigation rail with Overview, Providers, Pricing, Customers, Finance & usage, Activity and Settings. Activity opens incidents and audit history as sibling views. Custom routing lives under advanced model management. Preserve deep links, filters and back navigation. An incident opens the affected record, with a return path to the same incident.

Use one heading per page. Put the answer in the first line, the affected object and time below it, and at most one primary action beside it. Use a compact list for repeated objects. Reserve color for exceptions and the next action. Use existing shared primitives, theme tokens, and a single dialog. A 440 px key dialog contains a title, one masked input with a Get key link, a short consequence and Cancel / Confirm. At 390 px retain 16 px gutters, wrap actions below the status, and keep the outcome, identity and action visible without horizontal scrolling. Long technical details live in an expandable evidence section. No empty card above actionable content. Preserve focus on return, announce progress politely and associate field errors with inputs.

## Provider journey

1. From an empty overview the single action is Connect a provider. Open the directory with focus on search. Show official names and recognized model families in one searchable list. Search for Gemini finds Google AI Studio. Put custom endpoints last. An existing provider stays in the same list and keeps its Settings action.
2. Each row shows name, count of verified callable models, active key count and Settings. Expand an existing row in place to see key identities, latest verification and last business use. For one key show its masked identity directly. A saved key has a stable ordinal and a safe suffix. Show Never used separately from Never checked. No credential value, destination URL, internal alias or protocol in the preset form. Custom endpoints require an explicit destination and separate credential consent.
3. Settings with no key opens the one-field dialog. Link Google directly to https://aistudio.google.com/apikey. Confirm starts a durable operation. Show an inline pending row immediately and allow navigation away. With keys present the same action lists masked identities, Replace on each row and Add key. Never infer that a new key should replace the first one. The replacement title identifies the exact old key. Do not submit blank changes.
4. Before any chargeable check, deduplicate within authorized owner, provider and endpoint scope by protected equality of complete credentials. A repeated key focuses the existing row and announces that nothing changed. Equal suffixes remain distinguishable by stable label and creation time. Never expose cross-tenant existence. A paused duplicate stays paused. Rotation preserves existing service until verification succeeds. Pause and Resume are independent actions. Show affected models and automatic fallback before a service interruption.
5. Confirm authorizes bounded verification within existing policy. Disclose possible upstream cost at the point of confirmation. Use minimal probes, reuse current evidence, respect spending boundaries and never bill verification as customer traffic. Track discovery, model eligibility, verification, pricing and publication server-side. Resume across logout, refresh and interrupted writes. Reconcile uncertain outcomes before retry. Do not require a browser tab, manual import or user-managed backoff.
6. Present results incrementally. The first usable model produces a direct link to the authorized workspace model selector with that public ID selected. Show the usable count and automatically resolving exceptions separately. If the operator lacks workspace access, show the verified model list without granting access. Never trigger a paid customer request on navigation.
7. Consumers choose the manufacturer model once. Version and capability compatibility determine equivalence. Keep existing public IDs stable and route by permission, capability, verified health and cost within policy. Each request records the selected source privately. Never retry a potentially executed request without safe deduplication. Preserve paid responses and settle once.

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
| Branding | What will customers see? | Generate icon sizes and accessible palettes from one asset. Preview both themes and restore defaults. Keep expert overrides secondary |

## Observability and review

A receipt links the public model, time, billable categories, rate version, hold, release, settlement, currency and balance delta. Operators can additionally inspect credential label, source, attempts, supplier payable and margin. Enforce that boundary in serialization, exports and authorization. Preserve each historical settlement through future pricing or routing changes.

Review the entire journey without coaching. Start empty, connect Google, return mid-check, then identify the usable model and verify a real request against independent ledger records. Repeat with duplicate keys, matching suffixes, rejected rotation, provider outage, stale rates, a second source and replayed submissions. Inspect both customer and operator views. Require proof of continuity, financial correctness and recovery. Reopen design if a user must interpret a technical setting, reconstruct a result across pages or guess whether a write took effect. A prototype cannot establish production behavior.
