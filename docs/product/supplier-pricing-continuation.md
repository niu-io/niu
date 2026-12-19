# Provider pricing, customer charges and reconciliation

Product requirements · 15 December 2026. This is the pricing companion to [Provider onboarding](provider-onboarding.md). It defines the evidence needed to make a claim. It is not a release record.

A customer buys use of a model. Niu may buy that service from more than one source. A change of source can change Niu's costs without changing the price already promised to the customer.

## Which amount answers which question?

| Question | Use | What remains unknown |
| --- | --- | --- |
| What will the customer pay? | Published tariff and applicable customer terms pinned at admission. Settle with actual billable usage. | A reservation is temporary. Until usage is established, distinguish a hold from a charge. |
| What might this route cost? | Applicable account terms, the scoped quote and estimated quantities. | An estimate or spending ceiling cannot prove a final expense. |
| What should the Provider charge? | Actual endpoint, account, execution version, effective terms, billing instant and measured quantities for this attempt. | A missing meter leaves the total incomplete. Show only verified components as a subtotal. |
| What did the Provider bill? | Attributable charge receipt or statement, including later credits and adjustments. | A monthly statement alone cannot prove an individual call's exact share. |
| How much cash moved? | Top-ups, payments, refunds and wallet transactions with funding attribution. | Prepaid use, grants and credits do not necessarily move cash at invocation. |
| What margin can be confirmed? | Complete recognized net revenue and procurement cost for the same scope, period and currency basis. | Show coverage and unresolved items when funding, costs or conversion evidence is incomplete. Never substitute zero. |

These amounts can agree without being interchangeable. The platform separates recorded expense, Provider payable, payment and allocation. A receipt can establish a billed amount even when the expected rate is still in dispute. A verified correction appends a linked adjustment. A later price refresh never edits a settled attempt.

## A Provider brings its own price schedule

Niu maintains each integration's model identities and native price templates. The adapter reads documented sources and retains versioned evidence. Operators never have to construct a formula, map columns, select a tier or maintain a holiday calendar. Reuse arithmetic and evidence storage. Keep decisions about which terms apply with the integration that defines them.

For each price, preserve the service, billing account, executed model version, endpoint and service tier where relevant, original currency, unit, unit size, included quantities, conditions, source, observed time and effective interval. Distinguish the publisher's list price, an account-specific quote, contract terms and billed amounts. A public quote is a reference until its applicability is established.

### How a price sheet enters Niu

A preset connection starts price discovery on its own. Refresh the official schedule and authorized account terms independently. Preserve the original table, footnotes, conditions and effective dates. For each revision compare the affected models and meters with the last verified revision. Suppress duplicate revisions. Apply a verified change only where the agreement permits it, at the stated effective time. Keep the previous version for historical calculations.

If the only copy of a private agreement is held by an authorized administrator, offer **Add agreement** from the account's purchase details. Accept the original document or table in that account context. Never require retyping rows or mapping columns. Show the recognized scope, effective period and changes alongside the source. An incomplete screenshot can supply evidence for visible cells but cannot establish omitted headings, exceptions or account applicability. Retrieve missing information from authorized sources first. Request only a missing original or an actual authorization when necessary. An extraction, including one produced by an agent, cannot authorize spending.

### What an administrator sees

On Provider detail, lead with available models. A compact **Purchase prices** row opens the applicable account schedule. Keep agreement entry off the connection form. Put the payable unit rates and conditions next to each model. Show the exact version, currency and unit, share identical calendar notes once and keep the original source accessible. An unverified list price must be labeled as a reference. Never present one editable discount for the whole Provider.

For example, a December agreement may apply 80% of the current direct list rate to Flash text input, cache reads and output only. Show the six adjusted Flash rates across the two time bands. Leave Pro, separate search services, another account and the customer tariff unchanged. Affected rows link to the original clause, list rates and effective dates. An administrator can see which lines change without entering percentages or defining exclusions. Reimporting that agreement changes nothing. An unsigned or ambiguous amendment leaves the last valid terms in force only within their verified scope and period.

### Select the applicable basis

1. Resolve the actual account and version. Keys that pay through one verified account can share that account's entitlements. A second key with an unknown owner cannot inherit the first key's terms.
2. Apply the authorized agreement for the covered account, model, dimensions and effective period. A fixed net schedule stays fixed. A discount tied to a specific list version uses that version. A floating discount follows official changes at their effective time. Fetch time alone does not establish that time.
3. For verified direct accounts on standard terms, use the matching official schedule. For intermediary accounts, use the intermediary's applicable quote or agreement. Identical amounts are insufficient evidence of identical calendars, meter definitions or contract scope.
4. Establish whether a feed presents gross or net prices before applying any discount. Retain both the contractual calculation and the Provider's observed charge when they disagree. Do not automatically apply a second discount, overwrite the discrepancy or change the customer's charge.
5. On conflict, stale evidence or an unknown dimension, isolate the affected calculation. Refresh from authorized sources automatically. Keep unaffected routes working. If no route has a defensible bound within existing authority, keep the model pending with the actual reason. An unknown cost is neither a zero price nor permission to incur unbounded liability.

**Worked example.** Suppose an agreement charges 80% of a list price of 100. The expected cost is 80. A net invoice of 80 reconciles without another discount. An invoice of 85 leaves a difference of 5 for investigation. Neither case changes a customer tariff. This example establishes no live rate.

### Preserve native conditions

| Pricing family | Required interpretation |
| --- | --- |
| Time of use | Use the Provider's clock, time zone, calendar, effective dates and defined billing instant. Preserve both start and finish. If a call straddles a change and the governing instant is unknown, retain the alternatives pending reconciliation. |
| Quantity tiers | Distinguish one rate for an entire request, marginal slices and period-to-date accumulation. Preserve strict versus inclusive boundaries and the exact quantity used to select the band. |
| Cache and reasoning | Partition overlapping counters only when the Provider defines their relationship. Separate read, write duration and storage. Count reasoning already included in completion once. |
| Modalities and tools | Retain the billable unit for each service. Images can use tokens, pixels or images. Retrieval can use pages, results, requests or search units. Built-in tools may be included while returned context remains billable. |
| Explicit zero and unknown | A documented free output meter remains zero even on a paid model. An absent rate, variable-price sentinel, unrecognized unit or empty endpoint list cannot establish free usage. |
| Account and period charges | Apply bundles, expiry, minimum commitments and shared allowances at their real account and period scope. Charge an account minimum once across keys. Keep fixed and allocated costs distinct. |
| Promotions and fees | Preserve eligibility, stacking rules, expiry and refund basis. Attribute a top-up fee to the purchase event. Recognize a rebate separately when earned. |

Preserve precise decimal values until the rounding boundary specified by the agreement. Sum only comparable amounts. Show original currencies side by side unless a documented conversion basis, rate and time support a converted total. When a unit or rounding rule is unknown, retain the evidence and mark the affected amount unresolved.

## Channel examples

### DeepSeek direct

Show one row for each version and period, with separate cache-hit input, cache-miss input and output columns. Include original unit, currency, applicable time windows, holiday policy and source. Do not substitute an intermediary's weighted average. The [CNY schedule](https://api-docs.deepseek.com/zh-cn/quick_start/pricing/) and [USD schedule](https://api-docs.deepseek.com/quick_start/pricing/) are separate references. Calendar exceptions need a verified calendar for the applicable year.

For a schedule per million tokens, let H, M and O be disjoint cache hits, cache misses and output. Compute `(H × hit_rate + M × miss_rate + O × output_rate) / 1,000,000` using the applicable period. If total input already contains H, derive M once. Concurrency limits control dispatch capacity and do not enter this formula. If a request spans two periods and the contractual billing instant is unknown, preserve both timestamps and the range of possible charges until evidence resolves the choice.

For example, take a Flash schedule in CNY with peak rates of 0.04, 2 and 8 per million and off-peak rates of 0.02, 1 and 4 in the same order. At 120,000 total input tokens including 100,000 hits and 10,000 output tokens, the peak cost is 0.004 + 0.040 + 0.080 = 0.124 CNY. Off-peak it is 0.062 CNY. Applying an 80% agreement across all three meters would yield 0.0992 or 0.0496 CNY respectively before contractual rounding. The example is illustrative. Resolve the actual schedule from the applicable version.

### OpenRouter

Use the [full catalog](https://openrouter.ai/api/v1/models?output_modalities=all) for discovery, retaining variants and following pagination. Fetch [individual endpoints](https://openrouter.ai/docs/api/api-reference/endpoints/list-endpoints) for the requested identity and use dedicated service price tables where applicable. A model summary can omit endpoint conditions. A weighted historical price describes past traffic. Neither determines a particular attempt's cost.

Bind the actual endpoint tag, tier, served version, request instant and matching account terms. The [OpenAPI pricing definition](https://openrouter.ai/openapi.json) specifies UTC windows with inclusive starts and exclusive ends, including overnight windows and weekday restrictions. Require every condition on a rule. Apply matching rules without a prompt threshold in order, then the single highest applicable threshold strictly exceeded by the total prompt. Retain unmodified dimensions. Preserve native discount semantics and explicit zeros. An unrecognized rule cannot be silently skipped.

Use [account usage evidence](https://openrouter.ai/docs/cookbook/administration/usage-accounting) to distinguish what the intermediary charged the account from the underlying inference expense. Do not sum them as two expenses for the same service. An exact amount can be known from a receipt even when a missing endpoint prevents an independent price calculation. Mark those facts separately.

### Google AI Studio and TypeSafe

Apply the [Google schedule](https://ai.google.dev/gemini-api/docs/pricing) for the actual model, service tier, modality and context. Preserve cached audio separately from ordinary audio, storage duration separately from reads, and avoid billing already included thought tokens twice. Missing modality detail can prevent a complete calculation even with a valid text price.

For [TypeSafe Jev](https://typesafe.ai/pricing), shared state in one request counts once and each question contributes its own input. The published self-service output price is explicitly zero. A [Jev Router](https://openrouter.ai/typesafe/jev-router) request can be billed at the serving model's price. Do not collapse the two products into one rate.

## From admission to reconciliation

1. **Admit once.** Bind the eligible customer-specific discount, otherwise the eligible global discount, otherwise the standard price. The two discounts never stack. Respect effective intervals, expiry, revocation and concurrent publication. A new price applies to future operations only.
2. **Reserve lightly.** Estimate prompt plus bounded output at the customer price. Enforce existing credit limits. A deterministic non-execution releases the hold immediately. Cancellation or timeout uses bounded release. A small output overrun settles to the authorized account as arrears.
3. **Record every attempt.** Capture credential revision, account, routing evidence and price version at dispatch. A safe pre-dispatch fallback preserves the customer's original operation price. Never blindly replay a possibly executed paid attempt. Release of a hold proves nothing about upstream execution.
4. **Return the answer.** Preserve upstream responses and errors. Missing cost evidence after dispatch cannot confiscate a paid result. Settle the customer once for the billable operation. Track all actual Provider liabilities separately.
5. **Reconcile without duplicating.** Match usage, receipts, statements and adjustments to the attempt or account period. A repeated receipt has no additional financial effect. Preserve original terms and previous amounts. Recompute coverage and explain any remaining difference. A customer refund requires its own basis and authorization. Where a Provider charge is known but customer funding attribution is missing, preserve the cost and withhold the confirmed margin.

### Present a count that adds up

Count distinct customer requests in the headline for the selected period. A request stays pending if any related attempt needs investigation. The detail view lists each attempt once and groups amounts by currency. Two attempts for one request count as one request and two attempts. Report account-level exceptions separately. Use a primary explanation by checking for uncertain execution first, then missing charge or payable evidence, cost discrepancies and unassigned funding. Only a fully supported record is reconciled. Retain every applicable secondary reason on drill-down. An explicitly non-billable attempt needs no paid receipt.

A charge and payable can match while funding attribution remains unknown. If one request appears in both lists, that is one request with two facts. Name the lists precisely. Never add their lengths, label the same request fully reconciled or infer a confirmed margin from a missing revenue field. Show what Niu has checked and when it will recheck only if a retry exists.

## Independent verification

Reproduce the real path from a current Provider quote and authorized request through the selected route, actual response, usage, historical price calculation, customer balance, hold release and Provider statement. Check the native source separately from Niu's projection. Verify a duplicate receipt cannot double-charge, an expired contract cannot reprice old work, and customer UI, APIs, agent tools, reports and exports omit procurement. Do not infer a live result from a design example, a fixture, an adapter response or a delivered release.

See [price discovery](../reference/provider-price-discovery.md), [Provider authorization](../architecture/provider-commercial-authorization.md) and [the staging gate](../development/branching.md).
