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

## Acceptance

Start with a clean authorized account and a real Google AI Studio key. Confirm once, use a discovered model, receive its response and independently match the workspace record, balance movement, released hold and upstream billing evidence. Repeat with a second source, duplicate submission, failed replacement and loss of the first route. Verify persistence after reload and denial of procurement access through customer APIs and exports.

Review desktop light and dark, intermediate width and 390 × 844 with current data. Inspect the [staging requirements](../ux/staging-acceptance-test-requirements.md) and [release gates](../development/branching.md) separately. Missing upstream evidence leaves procurement unverified.
