# Connect a Provider and use a model

Product requirements · 15 December 2026. This replaces the earlier deployment-mode and manual-import instructions. It describes the intended experience. It does not certify a deployed build.

An authorized administrator opens **Providers → Google AI Studio → Settings**, enters an API key and confirms once. The first usable Gemini model has a **Use** action in the existing workspace. A person using the model need not know which connection supplied it.

## One workflow and one permission boundary

Every installation uses [the same credit policy](product-focus.md). Providers supply models. Standard prices apply to customers. Customers authorize workspaces. The ledger records usage and charges. This sequence describes ownership. It is not a setup wizard.

- Use `unlimited_credit = true` for approved internal or postpaid accounts. External accounts default to prepaid with `unlimited_credit = false` and `credit_limit_nanos = 0`. An authorized credit grant can change this limit.
- Only platform administrators and agents acting within delegated platform authority can connect supply or inspect procurement. Workspace administration alone grants neither permission. Preserve existing ownership and access restrictions when migrating a connection.
- Resolve the authorized account, workspace access and existing commercial limits on the server. Saving a key cannot widen access, authorize unlimited spending, publish a new customer price or make a paid service free.
- A person should only have to supply a missing secret, access decision or spending authorization that Niu cannot obtain otherwise. Explain the exact consequence and scope of any new grant. Never bundle a grant with credential confirmation.

## First connection

| Moment | What the administrator sees | What Niu does |
| --- | --- | --- |
| Open Providers | Search by Provider or model. One Settings action per entry, including those without a key. | Present prepared integrations even on an empty installation. Do not create business records until confirmation. |
| Open a preset | Provider name, one masked API key field, Confirm and Cancel. Offer an official key link when useful. | Supply service identity, protocol, address and defaults. Cancel writes nothing. Never ask for an alias, inference switch, import, route, tariff or pricing template. |
| Confirm | Show the saved key tail and current progress. The page can be closed. | Authenticate, bind the credential to its authorized account, discover models, resolve identity and pricing, and verify live readiness. Resume unfinished work after interruption. |
| Some models are ready | Show usable models first. A pending model names the outstanding check and its last update. | Activate each independently within existing authority. A slow model cannot hold back the rest. Only report a scheduled retry if one is recorded. |
| Choose Use | Show the applicable customer price and open the current workspace. | Reuse authorized workspace access. No extra workspace key creation, model import or manual publication step for already covered supply. |
| Receive the first answer | Show the result and customer charge or a precise pending status. | Record actual attempts, settle customer usage and separately reconcile procurement under the [pricing contract](supplier-pricing-continuation.md). |

This applies to Google AI Studio, TypeSafe, DeepSeek, OpenRouter, FastRouter, BabelArk, Qiniu and other prepared integrations as they become available. The presence of a preset makes no claim about its availability. A genuinely custom service may require an address or protocol that the system cannot determine. Keep those controls in the custom path.

### From confirmation to the first answer

After confirmation, present the saved key and the first ready models together. Use the Provider detail page and keep it current after reload. Put **Use** directly on a ready model. Keep pending work below usable results without sending anyone to an administrative model filter. Put requirements for a new grant only in the authorized owner's view.

Open a fresh conversation with the exact model. Show the workspace and applicable customer rates before sending. A click on **Use** cannot send a message or spend money. Honor an explicit authorized workspace. If the caller has no current workspace, reuse the sole eligible one. When several payers are possible and no prior choice exists, ask which workspace to bill. Do not infer a payer from list order. If an explicit choice is no longer eligible, preserve the draft and identify the access problem. Never silently charge another account. Revalidate that choice and the price when sending, including after a workspace change in another tab.

A refresh alone cannot interrupt sending. Compare the effective customer terms for the same payer, including currency, units, rates, tiers, discounts, minimums and fixed charges. The time a quote was fetched, serialization order and a change of upstream source have no independent effect on that decision. The server must enforce the applicable authority at admission. Continue within the existing mandate. Before exceeding it, show the concrete difference and its effect to the person who can authorize it. Keep the draft. Never ask someone to confirm an unchanged price or repeat a send to clear an internal check.

If access disappears, protect the unsent message. Stop dispatch, hide prior conversation data and keep only the current author’s unsent input in the active editor while their session remains valid. Do not move text, attachments or a billing choice to another workspace. Keep a safe draft in place through internal navigation where permitted. Guard against losing the last copy on departure. Provide optional copy or export of permitted local text. Say “Saved” only for the exact acknowledged revision. Never save through revoked access. Recheck safely on reconnection or access restoration and resume editing in the original workspace without sending. An uncertain dispatch must be reconciled before offering another send.

Keep the answer visible while the charge settles. Link the actual charge to its usage breakdown and show any remaining reservation separately. Never expose purchase terms or an upstream credential in this view.

### What counts as ready

A public catalog can be browsed without credentials. Its contents do not prove that an account is entitled to invoke a model. A callable model needs an active credential, an enabled route, published pricing and live verification for the relevant execution identity. Check the caller's authority and available credit separately. Never label a saved credential or a successful catalog request as successful inference.

Reuse valid authorization for its exact scope. If a commercial prerequisite is missing, Niu first looks for an already authorized source of the same model. When none exists, retain the connection, preserve other working models and show the real outstanding step to the responsible role. No speculative grant, unpaid upstream commitment or request to guess a price. Verification expenses belong to platform operations and must stay within approved bounds.

## Key management

The directory shows recognizable masked tails and distinguishes active, paused, checking and failed states. Multiple keys have stable local numbers. With one or two keys, show each without expansion in both the directory and detail. For larger groups keep the targeted or recently added key and a serving key visible, with a count revealing the full group. Keep search matches reachable. Show last successful use, distinguish a known absence of use from unavailable history, and separate business use from verification. Keep a ready model and **Use** visible in the first phone viewport for the two-key case. Only masked identifiers leave the server. A tail is a display hint and cannot establish equality.

For example, a second key with the same suffix may belong to a different billing account. Show “Key 1 · •••• 4826 · In use” and “Key 2 · •••• 4826 · Not in use yet”. Explain that Key 1 continues to serve requests and give the specific reason for the delay in Key 2 details. Niu checks account coverage from authorized records. If a check is scheduled, show when. If only a private agreement can resolve the issue, ask its authorized owner for that document in purchase details. A generic pending label with no recovery path is insufficient. Never claim a retry or successful use without evidence.

| Situation | Required outcome |
| --- | --- |
| Same key submitted twice, including concurrent saves | Compare the complete credential securely within the authorized scope. Return the existing row without a second connection or second verification charge. Never disclose another account's key. |
| Different keys with the same tail | Keep both. Distinguish by stable number and date. Never reorder the numbers when one pauses. |
| Replace a key | Identify the current masked key and ask only for its replacement. Verify the candidate against its own account and terms before switching. A failed or cancelled replacement leaves the prior key, availability and billing intact. |
| Confirmation response lost | Recover the saved operation and its actual outcome. Do not invite a second save. A late result cannot revive a cancelled or superseded candidate. |
| Pause a key | Show which models continue elsewhere and which lose their final route before confirmation. Keep the historical owner, contract and attempt references intact. |
| Provider temporarily unavailable | Retry bounded safe reads automatically. Preserve verified alternatives. Do not automatically resend a potentially executed paid request. |

## One model across sources

Use a stable customer identity when the execution version, capability and protocol semantics match. A name or matching rate alone is insufficient. Keep distinct versions visible when the distinction matters. Use readable names for people and preserve stable API identifiers. Never require a customer to select a Provider-prefixed route or expose an internal route key.

For example, a verified direct and an intermediary route may serve one Gemini model. Removing the first route must leave the second usable at the existing customer price. Different purchasing terms stay with each source. A routing product that may delegate to other models is distinct from a fixed model. If an alias changes target, qualify the new execution identity and retain the old history.

## What belongs on each surface

- **Providers** shows key health, usable models and the applicable native purchase table for authorized administrators. Put the source, time, currency and scope next to the rates. Keep reconciliation details one level away.
- **Models** shows one usable entry per verified identity, capabilities, customer pricing and Use. Route selection is automatic within granted constraints.
- **Usage and billing** shows the customer's own charge. A separate platform-authorized view explains each attempt, its purchase calculation, the evidence still missing and any later adjustment.
- **Agent and API access** follows the same decisions and disclosure boundaries. An assistant can explain evidence or prepare a request. It cannot supply a missing commercial fact or grant itself authority.

When an administrator enters a missing procurement cost, **Verify only** saves the cost and checks the selected model. **Verify and publish at cost** uses the same check to publish a missing standard price on success. Neither action replaces existing selling prices or grants customer access. Each check has a platform budget of 0.002 in the agreement currency (USD or CNY). API clients must explicitly set both `verify_model` and `publish_at_cost_consent` for this combined action. Both default to false.

Readiness should explain the next connection or model action. Missing or expired credentials, depleted balances, missing model entitlement, catalog failures and unavailable prices need distinct, recoverable states where evidence permits. Otherwise state that the upstream cause is unknown.

## Acceptance

Start with a clean authorized account and a real Google AI Studio key. Confirm once, use a discovered model, receive its response and independently match the workspace record, balance movement, released hold and upstream billing evidence. Repeat with a second source, duplicate submission, failed replacement and loss of the first route. Verify persistence after reload and denial of procurement access through customer APIs and exports.

Review desktop light and dark, intermediate width and 390 × 844 with current data. Inspect the [staging requirements](../ux/staging-acceptance-test-requirements.md) and [release gates](../development/branching.md) separately. Missing upstream evidence leaves procurement unverified.

## Quoted and settlement currencies

On a previously imported route, **Look up rates** requests pricing without a paid inference or publication. When a price is missing, enter the source rates per million tokens. A context tier applies to the entire request starting at its inclusive input threshold. Each tier has its own input, output and optional cache or reasoning rates.

If the source currency differs from the platform currency, use **Confirm settlement** only when the Provider accepts settlement at a fixed rate in the platform currency. Enter the number of platform currency units per source unit, review the converted costs and confirm. Niu keeps the original quote and rate on the agreement. It rounds each converted unit price up to the next whole nano when needed. The verification budget, procurement payables and new selling price use the platform currency. Niu never fetches an exchange rate or revalues existing payables.

For a fixed schedule, send `settlement_quote` instead of `terms` on an active, single-model `custom_net` agreement with `verify_model` enabled. Set the agreement currency to the platform currency. Supply `currency`, `rate` as a positive decimal string with up to nine fractional digits, `confirmed` as true and `bands` as complete token rates in source nanos per million. The first band starts at zero. Use rate `"1"` for same-currency tiers. Publication requires separate consent.

## Cost evidence

Track usage and Provider-based cost without charging the customer's Niu balance for owner-funded calls. Do not create customer tariffs, settlement liabilities, cash receipts or commercial revenue from this evidence.

A Provider catalog quote is an advertised price, not an invoice. Record its source, currency, billing units and observation time. Where usable quantities and a matching quote exist, retain the price snapshot associated with the request and label the result as an estimate. Handle cached input, output, reasoning and other billed units according to that Provider's documented semantics. Unsupported or unpriced units leave coverage incomplete; missing prices are unknown rather than zero.

A Provider-reported cost may be presented as reported cost only when the evidence identifies its scope and currency. Do not label an estimate as an actual charge, silently replace historical snapshots when prices change, mix currencies into one total, or treat incomplete subtotals as full coverage. Keep estimated and reported amounts separate to prevent double counting retries or attempts.

An account may inspect its own owner-funded usage and expense evidence. This does not authorize access to platform procurement, other accounts' costs, Provider agreements or margins. Enforce ownership and serialization boundaries on the backend, including exports and agent APIs.

## Optional commercial operation

Commercial resale remains a separate workflow. An authorized platform administrator must enable an offer at its current agreed purchase rates; a connected key alone does not authorize resale or prove upstream access. Customer prices, workspace authorization, collection and settlement remain separate. Historical qualification reviews retain their original meaning and expiry. Do not migrate existing shared routes, invoices, prices or historical accounting into the default Internal use mode.

## Observed implementation boundary

The 2026-11-01 implementation adds the prepared directory, key-first setup with atomic personal ownership, explicit idempotent private model import, and Internal use service eligibility without payment setup. Existing shared-creation defaults and commercial accounting remain compatible. This does not establish an actual upstream invoice or implement historical Provider-cost estimation. Staging deployment and live credentials remain separate acceptance evidence.

Acceptance requires a fresh account with no configured Providers, preset selection and cancellation, ownership-safe save and uncertain-write recovery, model selection and pool use without resale setup, account isolation, usage/cost provenance, and unchanged commercial behavior. Inspect the actual desktop and narrow workflows and verify agent readback contracts before declaring this journey delivered.

Price-source evidence and unverified adapters are documented in [Provider price discovery](../reference/provider-price-discovery.md).

### Reviewing direct channel prices

Use **Import and review prices** to bring in a model without paying for a probe or publishing a sale price. This is the default for cross-currency quotes. Review the original schedule at 100%, apply a purchase discount or edit individual rates. Confirm the fixed settlement conversion before authorizing verification. Existing imports can look up prices from the model list.

Qiniu's public model directory quotes CNY per thousand tokens. Niu uses complete continuous input bands and displays prices per million tokens. A band following (0, 32000] starts at 32001. Conditional, incomplete and ambiguous schedules require review. The OpenRouter comparison stays separate from the direct quote. A missing comparison does not establish that a model is profitable.

### First connection and additional keys

Check the destination shown next to the API key. Quick add uses the provider preset, or the shared endpoint and protocol of an unambiguous custom provider. Use **Custom endpoint** to specify another destination. This path saves the key and checks the catalog without paying for a probe.

When the platform currency is missing or differs from the channel currency, **Connect and review prices** saves the key and runs discovery with no verification budget or publication consent. Open **Models & Costs** and select **Review quotes** to find models with rates. Search and status filters keep the key selected. Confirm the settlement terms for the models you want to verify. A saved key and a discovered model do not establish access to inference.

### Shared model routes

A matching provider, protocol, endpoint and funding scope can make another key a candidate for an existing model. The gateway checks the exact upstream model, alias, credential revision, verified pricing and successful probe before sending requests to a sibling key. Pause impact counts eligible alternatives only. The route owner manages the shared offer. Open another key to confirm its own purchase terms and run a bounded verification without changing the owner's price. If the shared route is inactive, follow the owner link to activate it first.

### Price precision and request charges

OpenRouter token quotes retain the original decimal in the source snapshot. The working rate rounds up to the next billionth of a currency unit per million tokens when necessary. Models & Costs marks this rounding and shows the applicable cache and reasoning rates. A saved price still requires verification.

A request or song charge remains visible after discovery. A zero token price does not cover this charge. Song generation and unresolved conditional charges stay in review. Their units and verification protocols differ from completed text requests.

OpenRouter reference prices can cover text while leaving image, audio, web search or other charges unquantified. Discovery and bulk activation hold these new prices for individual review. Review the listed exclusions in Models & Costs before authorizing a bounded check on a single model. A successful text check establishes no settlement coverage for those extra units. Existing explicit purchase terms and credential rotations retain their own qualification rules.

### Fixed fees for completed text requests

In **Edit rates**, set the fee per completed request in the quote currency. Enter zero for token-only billing or zero token rates for a flat charge. The fee applies once per completed provider attempt, independent of the selected context band. Discount and agreed currency conversion round up separately, just as for token rates. The provider payable breakdown includes a request line. Attempts lacking required usage evidence remain pending reconciliation.

The provider API uses `purchase_request_fee_nanos` for the fee on a text offer or a source `settlement_quote`. A revision with an existing positive fee requires explicit resubmission, including an explicit zero to remove it. The separate customer field is `request_fee_nanos`. Publishing at cost includes the fee when creating a missing price. Editing a purchase never rewrites a customer price or historical attempt.

A probe reserves the request fee plus a token allowance in the authorized currency. If the reservation exceeds the remaining authorization, the gateway skips the request. An operator can choose a higher cap within the platform limit. No automatic retry increases the authorization.

### Read a verification result

A model edit while a check is running can leave the new configuration awaiting verification. Niu keeps the expense for each request already sent. It skips any remaining requests for the changed route and checks both the connection and model revisions before publishing readiness. The health API returns `skipped_changed` with zero cost for a skipped target. A `409 protocol_apply_conflict` means the protocol checks ran but their results could not be applied. Review the recorded expenses and reopen the current model before authorizing another check.

OpenAI-compatible chat probes and native Messages and Responses checks allow for up to 128 input tokens in their reservation, including the Provider's chat template. An OpenRouter Qwen3 check with optional reasoning requests a short visible reply and limits generation to 32 tokens including reasoning. It sends the template instruction and asks OpenRouter to disable reasoning on Chat and Responses. These instructions apply only to verification. Normal client requests keep their own choices.

Provider-added input can exceed the allowance. A paid response can therefore cost more than its reservation. Niu records the actual cost even when a reply contains only reasoning, is from a different model or exceeds the token allowance. None of these replies qualifies the route. Missing settlement evidence leaves the expense pending reconciliation. If the actual cost exceeds the reservation, the job stops making paid requests and an automatic recovery grant that funded the overrun expires. Review the expense before starting a new job. Repeating the same idempotency key reads back the recorded result.

### Reconcile a platform probe

A completed job can still have an uncertain expense. The original probe result
describes the verification attempt. Read the current expense separately using
`GET /api/v1/admin/providers/connections/{id}/expenses`. The default page
contains pending platform expenses. Follow `next_before` as `before` for older
entries. Use `status=reconciled` to read completed corrections.

Niu sends the opaque expense reference as `X-Client-Request-Id` on bounded
probes. Match the reference recorded by the Provider, job, connection revision,
exact model alias (including any protocol suffix), upstream model and currency.
Leave the reservation open if the Provider cannot correlate the request,
the original reference is absent, or any charge or required meter is unknown.
A timeout, local disconnect or absence on a partial statement is inconclusive.

An authorized platform administrator or its authorized agent can call
`POST /api/v1/admin/providers/connections/{id}/expenses/{expense}/reconcile`.
Retain the original per-request receipt outside Niu. Send its SHA-256 and
the SHA-256 of the Provider request identifier encoded as UTF-8, both as
lowercase hex. The caller attests the source with `provider_confirmed`. The
digests detect reuse and allow subsequent comparisons. Niu does not verify
the issuer's signature. Never send credentials, prompts or responses.

- For `executed`, supply the exact purchase amount in currency nanounits
  as a decimal integer string and all five usage meters. Prompt tokens include
  cache reads and writes. Completion tokens include reasoning. The amount must
  match the saved purchase schedule, including tiers and request fees.
- For `not_executed`, require explicit Provider confirmation that the request
  did not execute and incurred no charge. Send `"0"` and null usage.

Only terminal jobs can be reconciled. An identical retry returns the original
result. A conflicting statement or reused receipt is rejected. The correction
updates the probe expense and job budget together. It does not grant new
spending authority, qualify a route, retry inference or change a customer's
balance. Recheck the expense after an interrupted administrative request.
