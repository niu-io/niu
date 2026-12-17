# Provider onboarding and direct upstream payment

Decision date: 2026-11-01. Implementation tracking: `niu-5sx`.

## Mode terminology

Use **Internal use** / **自用模式** and **Resale** / **转售模式**. The distinction is whether Niu charges downstream customers, not who enters an upstream API key. Administrators may supply the same kind of upstream credential in either mode. Internal use covers an individual or authorized internal team: the owning account funds upstream execution, while Niu manages routing and usage/cost evidence without downstream tariffs, collection or settlement. Resale additionally requires commercial supply, customer pricing and billing. BYOK describes a credential-supply arrangement and is not the mode name. Passthrough describes forwarding behavior and is also not the mode name. Neither mode bypasses authorization or rewrites historical funding attribution.

**End-user BYOK is a separate future capability and is not implemented by this work.** It would allow a platform's downstream users to add and manage their own upstream credentials under a dedicated authorization, ownership, quota and cost-visibility contract. Current preset connections remain platform-administrator operations. Internal use does not imply end-user credential self-service. Do not expose this future capability in installation or marketing as available.

New API documents a self-use mode as an alternative to configuring model prices (https://doc.newapi.pro/support/faq/). Niu preserves its own explicit account-ownership boundary rather than treating an installation-wide switch as authority to share private keys or rewrite historical billing.

## Deployment policy

`NIU_OPERATING_MODE` is a deployment environment variable, not a mutable dashboard setting. Missing, empty or `internal` selects Internal use; only `resale` enables Resale. Other values fail startup. Niu Cloud production and release staging explicitly set `resale`; customer workspace administration never grants platform administration or reseller authority. Tenant-operated resale and end-user BYOK require separate future authorization and accounting designs.

Internal use does not require payment collection and can serve authorized internal workspaces. Existing shared/static commercial routes cannot silently become free when the variable changes: Internal use refuses that incompatible startup configuration. Historical ownership, attempts, tariffs and invoices remain unchanged. Coordinate any deliberate migration outside this setting and keep all replicas consistent. Live/test payment configuration is an independent axis; mock receipts do not select an operating policy.

## Default experience

Niu's default connection experience is Internal use. A platform administrator or an appropriately authorized coding agent chooses a supported Provider and supplies a private API key. Niu discovers and imports available models where the integration supports it; discovery failures require a clear retry or recovery path. Model pools are optional configuration for specific scenarios. The account pays the upstream Provider directly and maintains the upstream balance, subscription, credentials, and access rights. Niu does not require customer selling prices, collection, prepaid credit, commercial qualification, or settlement configuration for this path.

Niu supplies routing, model-management controls, usage and performance evidence, and clearly attributed cost information. It does not guarantee an upstream service's continued validity or that the resulting configuration offers the best value.

## Access scope

Internal use separates the **funding account** from **who may use the connection**. A platform administrator creating a connection chooses one explicit scope:

- **Internal** (default in the connection dialog): every organization on the Internal-use installation may discover and invoke the imported models through its authorized workspaces and keys. The recorded funding account pays the upstream Provider directly. This is installation-internal sharing, not public supply or commercial qualification.
- **Personal**: only the funding account may discover or invoke the imported models. This preserves the previous private-credential behavior for existing connections.

The choice is explicit in the API (`access_scope`). Internal use rejects a creation that supplies neither `access_scope` nor an explicit funding account instead of silently binding the credential to the administrator's current account. On Resale installations, administrators create commercial connections without a funding account or access scope. The gateway rejects directly funded connection creation, assignment of a funding account, and activation of historical directly funded connections. Administrators can still disable a historical connection. Historical connections keep their recorded personal ownership; the migration adds a scope column with a `personal` default and does not rewrite ownership, attempts, tariffs, invoices or audit records.

Visibility and funding attribution are enforced by the backend:

- Internal-scope models are visible to authorized organizations and their model-granted keys; personal-scope routes remain isolated to their funding account.
- Both scopes remain owner-funded. They are excluded from shared commercial supply, customer tariffs, retail media, settlement and Provider offers.
- `public_catalog` is enabled by default for internal-scope and commercial routes on import (while commercial routes stay disabled until configured for selling). `GET /catalog/v1/models` and unauthenticated `/models` display enabled shared/commercial routes with `public_catalog` enabled. Personal scope never publishes.
- Catalog responses contain model metadata only. Credentials, endpoints, upstream mappings and procurement prices remain server-side. Route readiness still requires an enabled credential, enabled mapping and a matching scope; catalog visibility does not qualify supply or prove inference access.

## Administrator-managed Provider presets

Provider management must include a prepared directory even when no connections have been saved. The initial required entries are **OpenRouter**, **FastRouter**, **BabelArk**, **Qiniu**, and official **DeepSeek**. Retain custom Provider setup and make the directory extensible without changing the connection workflow. This directory is a separate deliverable from the default Internal use funding and cost-accounting changes.

Present common supported services as connection presets even when no connection has been saved. Presets are configuration instructions, not saved Provider businesses, credentials, available inventory, or commercial offers. Browsing or cancelling a preset must not create records.

Each preset identifies the supported adapter, canonical endpoint, relevant region or service variant, and an official credential-management destination. Prefer a key-first form with these values prefilled. Keep custom endpoints and advanced configuration available. Do not imply that API compatibility establishes full feature support, model entitlement, successful inference, or catalog availability.

Saving creates the credential, its explicit funding ownership and its explicit access scope together. A failed or uncertain write must not leave an apparently shared credential behind or invite blind retries. Preserve existing records and stable references; presets must not generate duplicate business records on startup or overwrite user configuration.

The platform-administrator authorization boundary remains in force. End-user BYOK requires a separate future self-service authorization contract. Presets do not grant ordinary accounts platform administration. Private funding ownership and Provider business identity are separate relationships.

## Activation and recovery

Distinguish credential saved, upstream authentication/catalog discovery, selected model routes, pool readiness, and actual inference verification. A saved key alone does not make a model usable. The explicit “Connect and import models” action imports the bounded catalog as private owner-funded mappings. This does not publish a public catalog, grant access to unrelated accounts or keys, configure resale, or initiate paid inference. Existing disabled routes and user edits survive repeated imports.

When an administrator enters a missing procurement cost, **Verify only** saves the cost and checks the selected model. **Verify and publish at cost** uses the same check to publish a missing standard price on success. Neither action replaces existing selling prices or grants customer access. Each check has a platform budget of 0.002 in the agreement currency (USD or CNY). API clients must explicitly set both `verify_model` and `publish_at_cost_consent` for this combined action. Both default to false.

Readiness should explain the next connection or model action. Missing or expired credentials, depleted balances, missing model entitlement, catalog failures and unavailable prices need distinct, recoverable states where evidence permits. Otherwise state that the upstream cause is unknown.

Allow people and agents to revisit, replace or disable a key without losing historical requests or their original ownership and cost attribution. Keep secrets write-only and out of URLs, logs, browser persistence and evidence artifacts.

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

A probe reserves the fee plus a bounded token estimate in the authorized currency. If that exceeds the cap, the quote remains available for manual verification. The operator can choose a higher cap within the platform limit. No automatic retry increases the authorized amount.
