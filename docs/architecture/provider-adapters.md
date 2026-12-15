# Provider service adapters

Decision date: 2026-11-02. Feature scope: 0.3.0. Execution is tracked in `niu-9ju` and its dependent work; this document defines the architecture rather than a parallel task list.

## Responsibility boundary

`apps/gateway/src/providers/adapters/` contains Provider-specific implementation code. The service registry includes OpenRouter, FastRouter, BabelArk, Qiniu and official DeepSeek. A shared interface exposes service descriptors, model metadata normalization and price evidence. This is distinct from inference protocol adapters: using OpenAI-compatible JSON establishes no currency, price unit, discount or account entitlement.

Provider business configuration owns explicit service identity; individual credentials inherit it unless an existing compatibility override is deliberately saved. Neither the hostname nor the model developer chooses the pricing adapter. Historical configuration is not backfilled by guessing from URLs. Native identities extend the existing revision-checked integration contract and preserve its legacy New API, LiteLLM and custom values.

The dashboard's branded connection entry points, REST/SDK, MCP and coding-agent integrations must consume the same backend discovery contract. Presentation assets may remain bundled with the frontend; monetary parsing and price-source behavior do not belong there.

## Metadata and price evidence

A metadata read normalizes declared model names, context and output limits, modalities and parameters. Missing declarations stay unknown. Confirmation of a preset key starts discovery and idempotent association in the background. Check account entitlement and live readiness separately. Never make the administrator run a manual import.

A price result retains its normalization version, a digest of the fetched source, applicable conditions and native group/rule evidence. It has an observation timestamp only when a source was actually read, a source URL, evidence basis, availability state, monetary rates with explicit units/currency, unsupported dimensions, and separately typed native ratios. Preserve decimal values exactly; do not round through binary floating point or convert an unknown unit to money. An explicit zero quote differs from absent price evidence.

Use OpenRouter's full catalog for discovery and its endpoint and service-specific schedules for pricing. DeepSeek direct uses its own account currency, cache meters and calendar. Ratio-based sources need a monetary basis and group scope. A rounded aggregate bill cannot establish a unit price. Follow the [pricing contract](../product/supplier-pricing-continuation.md) and [source audit](../reference/provider-price-discovery.md).

Native ratios and an unqualified or changed official-page schema must never be labeled a ready monetary estimate. Return partial/unavailable evidence with a reason. A source schema change, empty inventory, unknown currency, unsupported dimension or rate plan is recoverable missing information, not a free model.

## Retrieval and authority

Reads are bounded by time and response size and reuse the gateway's endpoint safety controls. Public/console quote retrieval never forwards a saved inference credential to a different API surface. Metadata reads using a key retain current credential-scope authentication and response validation. Source failures are sanitized and do not erase saved keys, mappings, previous quote evidence or existing tariffs.

Prepared-service discovery and Provider price inspection currently require platform administration. This does not implement end-user BYOK, tenant reseller administration or a public procurement API. Advertised public quotes, effective account rates, agreed Provider purchase rates and Niu customer selling tariffs remain distinct. Preserve ownership and serialization checks when exposing account-specific evidence.

## Durable estimates and refresh

Advertised quote versions must be immutable when used for a historical estimate. Persist the Provider/adapter identity, source/normalization version, time, units, currency, coverage and applicable conditions. A later refresh must not rewrite previous request estimates or posted customer charges. Provider-reported expenses remain separate evidence and must not be added to an estimate as if they were another charge.

Refresh should be explicit or bounded and scheduled, revision checked against the saved service identity, and recoverable after uncertainty. Cached source results are disposable; historical product evidence is backend-owned. Manual overrides and centrally maintained official-source catalogs must retain their own provenance and precedence. Avoid requiring each installation to enter every model's price, but do not claim an unqualified price feed is supported.

## Deployment policy

Follow the [unified credit policy](../product/product-focus.md). The account's credit grant controls payment terms. It never grants platform authority, changes historical ownership or converts an existing route into free supply. Payment environment selection remains independent.

## Management interfaces and implementation limits

All endpoints below require platform administration. They expose procurement evidence only to that scope; workspace administrators and Provider membership alone do not authorize access.

- `GET /api/v1/providers/presets` lists supported service descriptors without creating inventory or contacting an upstream.
- `GET /api/v1/providers/{provider}/metadata?credential={credential}` reads the selected connection's bounded model catalog after checking Provider ownership.
- `GET /api/v1/providers/{provider}/pricing` discovers current advertised evidence using the explicitly saved Provider integration.
- `POST /api/v1/providers/{provider}/pricing` captures an immutable version only while the saved integration identity and revision still match.
- `GET /api/v1/providers/{provider}/pricing/history` lists captured versions. After an uncertain capture response, inspect history before retrying.
- `GET /api/v1/providers/{provider}/pricing/{revision}` reads the original captured evidence without refetching.
- `POST /api/v1/providers/{provider}/estimate` accepts a captured revision, upstream model ID and disjoint billable meter quantities. It returns exact decimal totals by currency, unknown meters and coverage; it performs no inference or ledger mutation.

### Earlier adapter behavior and gaps

The original normalizers covered only selected dimensions. BabelArk retained ratios, FastRouter could return an empty anonymous inventory, and Qiniu retained complex native rules. An incomplete quote permits connection and discovery but cannot establish a complete estimate.

The earlier estimator expected explicit conditions. The product requires the adapter to determine them from recorded evidence. Use each service's versioned calendar, unit, account and price rules. Missing evidence must produce a scoped pending amount with automatic recovery. Do not add a condition selector to setup. Provider-specific tool and media charges require independent meter coverage. These requirements do not establish that a deployed adapter already meets them.
