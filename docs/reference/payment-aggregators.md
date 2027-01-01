# Payment aggregator integration

## Recovering a Stripe creation with no saved session

A creation claim is durable before the merchant request. If creation times out
or saving the response fails, reopen the original order with the same
idempotency key. The status exposes `creation_unconfirmed`. A replay leaves
that claim in place and sends no new creation request.

A signed Checkout event can recover the missing session. A platform
administrator can also provide the merchant dashboard session identifier as
the optional `Stripe-Checkout-Session` header to the existing order
reconciliation endpoint. The identifier only locates the merchant record.
Recovery requires the original claim, merchant configuration digest and an
independent authenticated query matching order reference, amount, currency,
payment mode, environment and session. Conflicting references fail. A paid
callback must also agree with the query's payment intent. Pending sessions
grant no funds. Inconclusive results remain available for operator review.
Never use browser return parameters to authorize a credit.

## Hosted 0.3 funding

Stripe is the only gateway for new online top-ups. Customers see the methods available for the configured Stripe merchant. A verified payment credits the organization balance. Returning from checkout alone does not add funds.

An installation administrator can enter a beneficiary, bank, account number and currency in payment settings. Once configured, the customer billing page shows those details and a stable transfer memo for the customer's organization. Customers include the memo when transferring funds so the operator can reconcile the payment. Removing the configuration hides the transfer instructions. Displaying the instructions does not credit a balance.

EPay and native Zhifux are closed to new hosted orders. The dated implementation notes below document earlier adapter work and historical order handling.

## Payment recovery update — 2026-10-25

The recovery authorization described in older implementation checkpoints below
has been expanded: installation credentials and organization-wide billing
owners/admins can query their saved orders through
`POST /api/v1/organizations/{organization}/billing/topups/{order}/reconcile`.
Workspace-scoped credentials and other organizations cannot use this operation.
The server queries the original merchant under the existing bounded admission;
the customer cannot supply a paid flag, merchant identity or replacement amount.
Paid and closed orders retain their durable terminal status on repeated queries.

Signed Stripe `checkout.session.expired` and
`checkout.session.async_payment_failed` notifications trigger independent
merchant verification after binding the saved session identity. Only verified
expired evidence closes an unpaid order. An asynchronous failure is not itself
proof of expiration; an open merchant session stays pending. Stale unpaid events
cannot undo settled funding. See Stripe's
[event types](https://docs.stripe.com/api/events/types) and
[Checkout Session lifecycle](https://docs.stripe.com/api/checkout/sessions).

In Credits, **Check payment status** queries the merchant for unresolved orders
when the integration supports recovery. Closed checkout details offer **Start a
new top-up**. EPay retains local status reads because its query transport remains
unsupported. Mock decline and cancellation scenarios expire their checkout and
exercise the same signed-notification and merchant-query path.

## Historical adapter inventory (October 2026)

Niu separates supported payment integrations from the methods enabled on a
particular installation, following the structure of
[New API payment settings](https://docs.newapi.pro/zh/docs/guide/console/settings/payment-settings).
Supporting an adapter does not require opening a merchant account or completing
a real transaction with every payment operator. Merchant onboarding and live
collection are deployment-specific checks, not prerequisites for internal backend
readiness or performance work.

| Integration | Configuration required | Implemented scope | Deployment-specific checks |
| --- | --- | --- | --- |
| Classic EPay-compatible gateways | API address, merchant PID/key, callback/return addresses, enabled channel identifiers | Checkout creation and signed notification handling for saved CNY orders; encrypted administrator configuration | Operator compatibility, enabled Alipay/WeChat or other channels, public callback delivery |
| Stripe | Merchant configuration alias, API and webhook secrets, explicit test/live mode, return address, enabled methods | Checkout creation, signed notifications and bound-session query recovery | Merchant eligibility, enabled methods/currencies and live webhook delivery |
| Native Zhifux / PaymentFM | Native API address, merchant credentials, checkout origins, enabled payType values and callback configuration | Native order creation, signed notifications and order-query reconciliation | Merchant API entitlements, enabled channels and callback delivery |

The native Zhifux adapter is separate from EPay compatibility; neither establishes
that the other interface is enabled for a given merchant. Other New API gateways
are references, not supported Niu adapters unless implemented here.

Administration may list supported integrations even before configuration.
Customer checkout exposes only explicitly enabled, completely configured methods.
Listing an integration never grants balance or claims a successful live payment.
Internal acceptance still requires configuration validation, authorization,
protocol handling, durable order identity, exact amount/currency validation,
signed evidence, duplicate protection and safe failure/recovery behavior. Browser
returns never authorize funding. Unsupported refund or recovery capabilities
remain explicit; fixture outcomes do not establish readiness. Historical
checkpoints below describe implementation work, not blanket acceptance.


The October design considered 支付FM (zhifux.com), using signed merchant channels. Its [official compatibility documentation](https://docs.zhifux.com/read/zhifufm/api-epay) explicitly describes an EPay-compatible interface. The existing Zhifux code uses its native API; the generic classic EPay protocol foundation is separate and has not been qualified against Zhifux’s compatibility interface. Its [product guide](https://docs.zhifux.com/read/zhifufm/paytype) distinguishes signed merchant channels from monitoring-based personal collection methods. Merchant eligibility, actual enabled methods, settlement and end-to-end acceptance still require qualification.

The October proposal considered EPay and Stripe. The hosted 0.3 funding scope above supersedes that proposal.

Stripe also supports Alipay and WeChat Pay, so customer methods can overlap. Merchant onboarding, settlement currency and availability determine which integration to use. See [Stripe merchant availability](https://stripe.com/global), [Alipay](https://docs.stripe.com/payments/alipay), [WeChat Pay](https://docs.stripe.com/payments/wechat-pay), and [New API’s EPay configuration explanation](https://docs.newapi.ai/zh/docs/guide/feature-guide/admin/system-setting-advanced).

Existing gateway code supports native Zhifux and Stripe creation, signed callbacks and reconciliation subsets. Classic EPay now has a callback route at `/payments/epay/notify`, accepting bounded GET queries or POST form notifications against saved CNY orders. It requires both `NIU_EPAY_PID` and `NIU_EPAY_KEY`; malformed or incomplete configuration fails startup. Durable merchant checkout creation is implemented; original-merchant query recovery, refunds and full live EPay payment acceptance remain open. Preserve exact amounts, currency matching, durable idempotency and callback replay protection across adapters; browser returns never grant balance.

## Classic EPay protocol boundary

### Current-input inventory and inactive-installation check — 2026-10-10

An actual gateway process using backend `5a2449d` and a separate native
PostgreSQL database was started without merchant configuration. Through HTTP,
installation administration listed EPay, Stripe and native PaymentFM support.
The returned inventory explicitly reported no refunds, unsupported EPay query
recovery, Stripe bound-session recovery and native PaymentFM saved-order recovery.
An ordinary company owner received 403 for the platform inventory; an invalid
credential received 401.

The company owner separately requested each integration through customer method
discovery. All returned unavailable, with no methods and no selected gateway.
Explicit checkout requests were refused. Independent database reads confirmed
zero top-up orders, provider bindings, funding receipts and balance entries.
After stopping and restarting the gateway, the support inventory was unchanged
and no order had appeared. Temporary access was revoked and the isolated
processes stopped; existing merchant configuration and databases were untouched.

This verifies the separation between supported integrations and enabled customer
payment methods on an unconfigured installation. It does not verify positive
checkout, signed payment acceptance, merchant activation or funding recovery.
No external payment or fixture response was used. Historical fixture outcomes
below are not evidence of integrated correctness or readiness.

Callback parsing regression verified on 2026-10-07: malformed raw percent escapes
are rejected before form decoding, even when the permissively decoded fields
would have a matching signature. Correctly percent-encoded literal percent values
remain accepted when all saved-order and signature checks pass. All 21 payment
tests and all-target Clippy passed. This does not qualify merchant query recovery
or live payment collection.

The original `niu-payments::epay` module implements the classic checkout and
callback conventions used by [go-epay v0.0.4](https://github.com/Calcium-Ion/go-epay/tree/v0.0.4/epay),
the library referenced by New API. No upstream source was imported. This is a
bounded protocol subset, not universal EPay operator compatibility.

Checkout uses HTTPS, a fixed `submit.php` path, exact two-decimal CNY, the saved
merchant order and configured notification/return URLs. The secret is never
included in the checkout URL. Callback verification sorts decoded fields for the
classic MD5 signature, rejects duplicate fields and checks merchant, saved order,
payment method, exact amount and `TRADE_SUCCESS`. Signatures are compared in
constant time. Empty/short secrets, malformed signatures, unknown fields and
ambiguous parameter values are rejected. The verified receipt contains the
platform reference; it does not fund an account. Browser return handlers must not
use it to credit balance.

Fresh payment tests passed on 2026-10-07: all 20 tests, including an independently
computed classic signature vector, tampering, correctly signed wrong-order/method/
amount/state evidence, duplicate fields and HTTPS checkout bounds. Payment Clippy
passed with warnings denied. The gateway verifies saved merchant/order/method/amount
before binding the immutable provider payment reference and using the durable
funding ledger. The isolated PostgreSQL/router acceptance test passed on 2026-10-07:
signed wrong amounts and duplicate fields cannot bind a payment; an injected ledger
failure produces no settlement; reconstructed application state and concurrent
POST retries plus GET replay produce exactly one funding entry. This is local
state reconstruction, not live merchant collection or process-restart qualification;
original-merchant query recovery, refunds and live collection remain unfinished.
Durable checkout creation is covered by the subsequent checkpoint below. No EPay payment method is exposed in the customer UI yet.

The expanded callback acceptance also passed on fresh PostgreSQL: correctly
signed evidence for a different saved adapter or merchant is rejected before
binding, and reusing a provider payment reference for a second saved order returns
conflict with no second binding or credit.

Classic EPay merchant checkout storage is now separate from payment identity:
migration 0148 allows its immutable URL to reference the saved intent before a
provider reference exists. Other adapters still require a provider binding at
insertion. `save_epay_merchant_checkout` accepts only scoped CNY EPay intents and
bounded HTTPS `submit.php` URLs; the trusted integration must validate its configured
gateway origin and signed fields before calling it. Saving the URL grants no funds.
The PostgreSQL acceptance passed for concurrent identical saves, reopening storage,
foreign-company denial, URL replacement rejection, zero credit before identity,
and hiding the checkout from history after verified settlement. This storage
foundation now supports gateway checkout creation when `NIU_EPAY_ENDPOINT`,
`NIU_EPAY_NOTIFY_URL`, `NIU_EPAY_RETURN_URL` and comma-separated
`NIU_EPAY_METHODS` are all configured with the merchant credentials. Supported
method identifiers are `alipay` and `wxpay`; actual merchant entitlement remains
unqualified. The existing company top-up route saves a deterministic signed URL
and returns the immutable order on retry. No upstream creation request occurs.
Both EPay gateway PostgreSQL acceptance tests passed: repeated initiation saves
one pending order with exact signed amount and no provider binding or funding;
callback isolation, rollback and concurrent replay still pass. Customer UI, simultaneous
multi-currency checkout UI, original-merchant query recovery and live
collection remain open. Discovery returns one currency per response and now accepts
an optional uppercase `currency` query. It selects only a matching configured
gateway; unsupported currencies return their own explicit unavailable state.
Omitting the query retains the default behavior. The JavaScript SDK exposes this
query without changing transport cancellation or existing calls. All 145 SDK tests
passed; fresh gateway PostgreSQL tests passed for CNY availability and USD
unavailability with only EPay configured, alongside initiation/callback checks.
Simultaneous live domestic/international acceptance remains unqualified.
Configuration acceptance passed for omitted integration, missing credentials,
callback-only credentials, incomplete checkout fields, valid checkout and rejected
HTTP endpoints. Checkout settings without credentials now fail startup instead of
being silently ignored. Commented setup fields are documented in `.env.example`.
Gateway all-target Clippy passed with warnings denied; public-boundary checks passed.
Expanded initiation acceptance passed using an ordinary organization owner:
invalid credentials and a foreign company are denied, zero and fractional-cent
amounts are rejected, identical retries retain one order, and changing the amount
under the saved idempotency key returns conflict. No rejected case creates a
second top-up, payment binding or funding entry. Callback acceptance still passes.

Migration 0149 aligns EPay provider references with the verifier's bounded ASCII
alphanumeric/underscore/hyphen format (1–128 characters). Stripe and other adapters
retain their existing constraints. All ten top-up PostgreSQL tests passed, including
funding/replay after reopening with an EPay reference containing punctuation and
direct database rejection of empty, slash-containing and non-EPay punctuated
references. This is protocol/storage consistency, not additional merchant qualification.

The public billing OpenAPI contract now documents both classic EPay notification
methods and is referenced by the root contract. It specifies signed fields,
bounded input, saved-order validation, conflict/retry responses and the no-store
acknowledgment. Both YAML documents passed duplicate-key parsing and all 238
references traversed from those documents resolved. The contract describes the
implemented callback subset; it does not establish live merchant compatibility.

Currency-contract correction: discovery and the JavaScript SDK no longer declare
every response to be CNY. Top-up documentation now distinguishes domestic CNY
precision from Stripe's configured currency and records the unresolved shared-method
routing priority. Both YAML documents parsed with duplicate-key validation; all 145
SDK tests passed. This corrects the public contract, not the remaining gateway-choice
or multi-currency UI workflow.

Top-up creation now also accepts optional uppercase `currency`. Gateway selection
filters on it before saving any intent; a requested non-CNY currency cannot fall
through to domestic CNY creation. Omission preserves existing default behavior.
The saved order still binds its integration, merchant, currency, amount and method;
no conversion or account provisioning occurs. The SDK allowlists this field and
rejects malformed currency before transport. Both EPay gateway PostgreSQL tests
passed, including explicit CNY initiation, USD/lowercase rejection before extra
intent creation, immutable retries and callback recovery. All 145 SDK tests passed.
Explicit selection between gateways sharing the same currency/method and
the complete multi-currency checkout UI remain unfinished.

Explicit integration selection is now implemented: discovery queries and top-up
creation accept optional `payment_gateway` (`epay`, `stripe`, `zhifux`) alongside
currency. Explicit selection cannot fall through to another integration; omitted
selection preserves compatibility priority. The SDK forwards only these allowlisted
selectors and rejects unknown gateways before transport. Both EPay PostgreSQL
tests passed, including unavailable-Stripe rejection without an EPay order,
unknown gateway rejection, explicit EPay initiation and unchanged callback replay.
All 145 SDK tests passed at this checkpoint. Subsequent positive simultaneous-gateway
acceptance is recorded below. Customer UI selection, merchant reconciliation and
live qualification remain open;
the earlier same-method API limitation above is superseded by this increment.

Discovery now also returns nullable `payment_gateway` with its currency and
methods. A configured EPay or Stripe result identifies that integration; native
Zhifux identifies itself when it matches; no matching integration returns null.
Clients should freeze this identity and currency with their selected method when
creating a top-up, rather than rediscovering adapter priority during submission.
This exposes no merchant credentials and is not a customer-facing method label.
All seven payment PostgreSQL cases and 146 SDK tests passed, including explicit
CNY EPay/USD Stripe discovery with the same `alipay` method. The SDK type check
and billing schema parse passed.

The customer top-up dialog now freezes discovered gateway, currency, method,
exact amount and receipt together. CNY/USD labels follow discovery, and an
available response without a known gateway is rejected. All 15 focused dialog
tests and dashboard type checking passed. An isolated browser fixture using the
production component verified the existing dialog and open menu at desktop and
390px widths, with bound CNY intent submission at both widths; no merchant
request, saved configuration change or funds transfer occurred. The temporary
fixture was removed.

For companies with multiple existing supported balances, Settings now passes
their currencies to funding and shows a CNY/USD choice beside Add funds. Choosing
a currency clears the unsubmitted draft, reloads matching methods and rejects a
discovery response for another currency. The choice is disabled while the dialog
is open or a mutation is running; submission retains the discovered gateway.
Single-currency accounts omit the extra choice. This does not provision accounts
or perform FX. All 37 billing tests and dashboard type checking passed. Desktop
and 390px isolated browser checks covered the open currency menu, switching to
USD, updated dialog labels and a USD/Stripe intent. The fixture was removed;
no merchant request or funds transfer occurred. Gateway configuration,
merchant-query recovery and live payment acceptance remain open.

Positive simultaneous integration acceptance passed on fresh PostgreSQL: one
company has existing CNY/USD accounts, EPay and Stripe are both configured with
`alipay`, and explicit discovery returns each gateway's matching currency/method.
Repeated explicit initiation retains three CNY EPay orders and three USD Stripe
orders. Stripe creation occurs exactly three times despite retries, and its
paid/pending/expired lifecycle checks remain valid. EPay checkout creates zero CNY
funding entries. Stripe traffic uses a controlled authenticated local HTTP fixture;
this does not qualify live collection or Settings UI selection.

EPay post-input processing now has a two-second deadline for both notification
methods. Fresh PostgreSQL acceptance held the company row lock, received retryable
HTTP 502 within the test's four-second outer bound, and confirmed no payment binding
or credit. After releasing the lock, settlement failure recovery and concurrent replay
still produced exactly one funding entry. The deadline covers verification/database
processing after body/query extraction; it is not a complete connection/read timeout
or live delivery qualification. The callback contract records retry behavior.
All nine top-up storage integration tests passed on fresh PostgreSQL, including
the existing Stripe reference limits, immutable checkout, closure, receipt replay
and settlement rollback cases.

## Zhifux protocol boundary

The original `niu-payments` implementation follows the documented [order creation](https://docs.zhifux.com/read/zhifufm/startorder), [callback](https://docs.zhifux.com/read/zhifufm/notify) and [merchant-order query](https://docs.zhifux.com/read/zhifufm/querybyoutno) protocols. No vendor demo code was copied.

Creation uses an exact two-decimal CNY amount, a saved merchant order reference and a configured HTTPS notification endpoint. The callback signature covers success state, merchant identity, merchant order and requested amount. Actual paid amount and platform order identity are not included. Niu therefore requires independent authenticated server-query evidence before funding: merchant, both order identities, payment method, paid state, requested amount and actual amount must match the saved order. Query access requires merchant-side enablement. Differences require reconciliation rather than silently funding the requested amount.

The protocol module creates encoded request parameters and verifies evidence. The separate transport module performs bounded server requests; neither module performs accounting writes. Its credential type is not serializable or Debug. Decimal conversion uses checked integer arithmetic; signatures are compared in constant time. Signed callback evidence alone is not permission to fund an account.

## Required end-to-end implementation

- Durable storage now saves company-owned top-up intent in an existing currency account, with exact amount, merchant, aggregator, method and idempotency key. Immutable provider identity binds the platform reference. Pending intent grants no capacity. Gateway authorization, merchant configuration revisions and checkout orchestration remain required.
- Bounded HTTPS transport is implemented with certificate verification, checked/pinned public DNS addresses, no proxies, no redirects, explicitly disabled retries and safe errors. Creation responses require a configured HTTPS checkout origin. Gateway orchestration must preserve uncertain creation for reconciliation instead of creating another payable order.
- Verify callback signatures and independently query the saved order before invoking settlement. Storage commits funding, a globally unique receipt and immutable order settlement atomically; concurrent replay returns the original entry. The HTTP callback must acknowledge only after durable processing.
- Offer top-up and status recovery in global Settings → Payments. Browser return URLs only navigate; they cannot mark payment successful.
- Establish CNY account/customer-price configuration explicitly. Existing USD accounts cannot receive CNY credit without an approved, versioned conversion design. No implicit exchange rate is implemented.
- Qualify actual merchant methods, callbacks, pending/failed/expired payments, retry recovery, reversal/refund handling and restart durability before enabling production checkout.

Live qualification requires a configured merchant API endpoint, merchant credentials, enabled payment methods, query permission and a publicly reachable HTTPS callback. Keep these outside the public repository. Current local protocol tests do not establish merchant access, real collection or F05 acceptance.

Verification: all four protocol tests passed, including independently calculated creation/query/callback signatures, exact amount boundaries, unsuccessful payment states, altered identities and partial payment rejection. Clippy passed with warnings denied; public source/build-input boundary checks passed. No live payment was initiated or account credited.


Durable-storage verification: isolated PostgreSQL fixtures prove concurrent intent/settlement replay, immutable identity, cross-company rejection, no account creation for an unsupported currency, provider-reference collision and rollback after injected settlement failure. A preexisting funding receipt cannot be credited again through an order. This is controlled integration evidence, not an actual payment or complete callback acceptance.

Callback integration can resolve saved intent only under its configured aggregator and merchant identity, then recover the immutable platform reference within the saved company scope. These internal reads do not authorize funding. Fresh PostgreSQL checks passed for missing orders, incorrect merchant/aggregator scope, cross-company identity reads and persistence across store reopening; all 15 billing/top-up integration tests passed with none ignored. All-target storage Clippy passed with warnings denied. HTTP orchestration remains unfinished.

Order creation now has an immutable, durable claim that must commit before the external request. Only one concurrent caller can acquire it; a subsequent process must reconcile the saved order instead of creating another payable order. A saved provider identity also suppresses creation for older bound orders. A crash before dispatch intentionally requires recovery; the claim does not prove that the aggregator received a request. PostgreSQL fixtures verify concurrent acquisition, process replacement, foreign-company rejection and claim immutability. The gateway must still invoke this contract and implement reconciliation before checkout is qualified.


## HTTP transport checkpoint — 2026-10-06

The transport uses a three-second connection bound and five-second request/body deadline, with a 64 KiB decoded response cap. Production endpoints require HTTPS without URL credentials, query or fragment; private/non-global resolved addresses are rejected and DNS results are pinned for the client instance. Rebuild the client when endpoint/DNS configuration needs refresh. Checkout origins are explicit trusted merchant configuration; no browser-provided callback or provider-response host can redefine them.

Provider status/body/URL errors become fixed messages without signatures, merchant secrets or raw response bodies. The client explicitly disables the HTTP library's default retries. A failed or ambiguous creation is a reconciliation event for the saved order. Independent queries accept funding evidence only for matching paid orders with a known exact actual amount; pending, closed, missing-amount and partial payments fail verification.

Controlled loopback HTTP fixtures cover accepted/foreign/insecure checkout URLs, real redirects without following, failed status, malformed and oversized responses, chunked body limits and delayed-body timeout. These fixtures bypass HTTPS only through private test construction; production exposes no insecure-client constructor. Real merchant TLS/API entitlement, public callbacks, durable worker recovery and complete checkout remain unqualified.

Verification: all nine payment tests passed, and all-target Clippy passed with warnings denied. The public source/build-input boundary check passed for 1,015 files. No live payment was initiated.

Uncertain-creation recovery now queries the saved merchant order without issuing another creation request. A matching authenticated paid response can supply a previously unknown platform identity; saved merchant order, merchant, method and both exact amounts still must match. Already bound orders reject a different platform identity. The recovered reference must be durably bound before settlement. Ten payment tests and all-target Clippy passed, including altered identity/method/amount/state rejection; these loopback fixtures do not qualify real merchant recovery or the gateway worker.

## Gateway reconciliation checkpoint — 2026-10-06

`POST /admin/v1/organizations/{organization}/billing/topups/{order}/reconcile` is an installation-only recovery operation. It reads company-scoped saved intent, requires its original Zhifux merchant and CNY currency, independently queries by the saved order's 32-character merchant reference, binds the authenticated platform identity and atomically settles funding. Browser-supplied paid flags, amounts or platform references are not used. The response reports paid status only after storage commits; it does not expose ledger identifiers, credentials or procurement information.

The optional `NIU_ZHIFUX_CONFIG_FILE` points to private JSON containing `api_root`, `merchant`, `secret`, `checkout_origins`, `notify_url` and `payment_methods`. Notification configuration requires a HTTPS URL without query/fragment or URL credentials. List only merchant-enabled, qualified methods (one to sixteen, without duplicates). Keep the file outside the public tree, readable only by its owner on Unix. Symlinks, oversized files, malformed/unknown fields and insecure transport configuration are rejected. Configuration must retain the original merchant for unresolved orders. Each gateway instance serializes reconciliation queries. PostgreSQL additionally admits at most one query start per aggregator/merchant every three seconds across replicas, using database time. Failed requests consume the slot; restart does not clear it. No unbounded queue waits for admission.

A fresh PostgreSQL gateway test proves unauthenticated rejection, company-owner rejection, safe unconfigured-integration errors, zero balance change and no provider binding. All-target gateway Clippy passed with warnings denied. Successful merchant query-to-ledger processing is not yet qualified as one end-to-end integration test or actual payment. Merchant configuration version retention, checkout creation/status, callback acknowledgment and complete worker restart/merchant qualification remain required. This endpoint does not close F05.

Shared-query admission verification: all 16 billing/top-up PostgreSQL tests passed, including concurrent independent store callers, restart-equivalent reopening, separate merchant/aggregator scopes and expiry/reacquisition. All-target gateway/storage Clippy passed with warnings denied. This is a database admission check, not actual merchant traffic or complete checkout acceptance.

## Background recovery checkpoint — 2026-10-06

A separate gateway worker now traverses unresolved claimed or bound orders for the configured merchant, one keyset-selected order per five-second tick. Unsent intent alone is excluded; successful settlement removes an order from recovery. Unresolved orders do not starve later orders, and completing a traversal resets the cursor. Restart begins a new traversal from durable records. The worker independently queries and settles; it never creates a payable order. Shared database query admission still governs replica traffic. Shutdown aborts this worker independently from customer-charge recovery.

All 16 billing/top-up PostgreSQL tests passed after migration 0093, covering recovery selection before/after claims, merchant scope, cursor exclusion, settled-order exclusion and a reopened store recovering an older bound order. Gateway/storage all-target Clippy passed. This proves durable selection and compilation, not successful merchant-to-ledger worker processing or a real process-restart payment journey. Expired/closed order lifecycle, configuration retention, checkout and callbacks remain unfinished.

Private configuration loading now checks the opened file descriptor and bounds the actual read to 16 KiB plus an overflow byte. Unix opening uses no-follow and nonblocking flags, preventing path replacement from turning the read into a symlink or blocking special-file read. A filesystem test passed for owner-only permissions, symlinks, directories, missing files, oversize input, malformed JSON and unknown fields. Errors include neither fixture credentials nor source paths. All-target gateway Clippy passed. This check does not qualify merchant entitlement or payment processing.

## Durable checkout checkpoint — 2026-10-06

Validated platform identity and checkout URL can now commit atomically. Checkout URLs are immutable, company-scoped and backend-owned; exact replay succeeds, while replacement identity/URL and cross-company writes fail. Storage rejects insecure URLs, URL credentials and fragments; the trusted integration must still validate the configured checkout origin before writing. A checkout response grants no spending capacity.

All 17 billing/top-up PostgreSQL tests passed after migration 0094. The checkout fixture proves concurrent replay, persistence across store reopening, foreign-company rejection, immutability, zero funding and rollback of provider binding after injected checkout-write failure. All-target storage Clippy passed. Customer checkout browser recovery and live endpoint qualification remain unfinished; this is durable storage evidence rather than a working self-service payment flow.

## Customer endpoint checkpoint — 2026-10-06

Company-scoped `POST /admin/v1/organizations/{organization}/billing/topups` accepts exact `amount_nanos`, an enabled `payment_method` and `idempotency_key`. Company-wide billing write permission is required. It uses the existing CNY account, commits a durable creation claim before contacting the aggregator and saves the validated platform identity/checkout URL atomically. Repeated intent returns saved status; an uncertain creation is never automatically reissued. No account, credit or FX conversion is created implicitly.

Company-authorized `GET /admin/v1/organizations/{organization}/billing/topups/{order}` reads durable status without an upstream request: unresolved, pending checkout or paid. Paid orders withhold the checkout URL. The API retains the order identifier for routing and excludes merchant, platform and ledger identity from the customer response; product displays must not render internal identifiers.

Gateway fixtures verify company-owner status access, cross-company rejection, unconfigured creation failure and unresolved/pending/paid transitions backed by real PostgreSQL records. Funding in the status fixture is an explicit trusted storage operation, not actual collection. Live creation/replay, full callback qualification, status history, configuration retention and browser checkout remain unqualified. F05 remains open.

## Signed notification receipt checkpoint — 2026-10-06

`POST /payments/zhifux/notify` accepts the configured `post_form` callback with an 8 KiB body limit. The handler verifies signed success state, configured merchant, the exact saved merchant-order reference and requested amount, then commits an immutable receipt before returning `success`. Post-body processing has a two-second deadline; rejection, timeout or storage failure returns no successful acknowledgment. Unsigned actual amount, platform identity and method are ignored. Receipt means accepted for reconciliation, not paid or funded.

A verified receipt makes the order eligible for the existing durable worker. Independent authenticated query evidence still establishes actual amount and platform identity before atomic funding. Concurrent replay preserves one receipt. A fresh PostgreSQL fixture uses an independently calculated signature and checks altered state/amount/merchant/signature rejection, wrong configured merchant, zero funding, no unsigned provider binding, durable recovery selection and immutable receipt. An injected receipt-write failure prevents acceptance and permits retry after repair.

The actual gateway router was also exercised against that database: a valid form returns exactly `success` without authentication or funding; a changed signed amount returns 400; an oversized form returns 413; JSON returns 415; GET returns 405. An injected receipt-write failure returns 503 without acknowledgment. Holding an exclusive database lock triggers the handler's two-second processing deadline, returns 502 within three seconds, and permits a valid retry after releasing the lock. The transport is configured but sends no upstream request in this test. All three gateway payment tests passed on a fresh database through migration 0095. Public network delivery timing and complete merchant callback-to-query settlement remain unqualified; F05 is still open.

## SDK checkpoint — 2026-10-06

The JavaScript SDK exposes `createCustomerTopup` and `getCustomerTopup`, with exported input/status types. Creation requires exact positive CNY nanounit strings in whole cents, a valid method and UUID idempotency key. It forwards only supported intent fields, preserves cancellation and never retries an uncertain creation automatically. Status is a bodyless company-scoped read. All 89 SDK tests passed, including values above JavaScript's safe integer range, rejected coercion/overflow/precision, excluded funding flags and single-attempt failure. A fresh npm archive includes the methods and types; controlled transport exercised both from the extracted package. No real payment or live installed checkout was performed.

## Verified lifecycle transport — 2026-10-06

The authenticated query transport now distinguishes pending, paid and closed results using the [documented query states](https://docs.zhifux.com/read/zhifufm/querybyoutno). Every result must match the saved merchant, merchant-order reference, requested amount and payment method, with a valid platform reference. Missing or unknown state and mismatched identity remain unresolved errors. Pending/closed results convey no funding authority; paid results additionally require the exact actual payment amount. Existing paid-only callers continue rejecting pending and closed results.

All 11 protocol/transport tests passed, including both non-paid states with missing actual amount, altered identity/amount/method/platform reference and missing/unknown states. Payment and gateway all-target Clippy passed. These tests use controlled upstream responses; this checkpoint does not close F05.

## Durable closure checkpoint — 2026-10-06

The recovery worker now uses verified lifecycle evidence. A matching closed query binds the immutable platform identity and records closure; pending remains eligible for a later query. Immutable closure excludes the order from recovery and prohibits settlement. Storage serializes closure and funding with the same company/order lock order, and database triggers additionally reject contradictory terminal records. A late paid/closed contradiction requires investigation rather than replacing either immutable result. Notification alone and errors never close an order.

Company status returns `closed` and withholds the checkout URL without exposing merchant/platform details. Retried creation for a closed intent returns its saved status without issuing another checkout. The installation reconciliation response reads the resulting durable status, rather than always claiming payment succeeded. The JavaScript SDK type includes `closed`.

Fresh PostgreSQL tests through migration 0096 passed: all 18 billing/top-up tests and all three gateway payment tests. Closure tests cover missing/bound identity, company scope, immutable replay, reopening, exclusion from recovery, paid-first/closed-first outcomes and a concurrent closure/settlement race. The gateway verifies customer closed status and withheld checkout. All 89 SDK tests passed. Actual merchant query-to-closure worker execution, process restart and complete checkout/paid lifecycle remain unqualified. F05 remains open.

## API contract checkpoint — 2026-10-06

The composed OpenAPI contract now includes company top-up creation/status, installation-only reconciliation and the public signed notification endpoint. Schemas preserve exact string amounts, idempotency, all four saved statuses and nullable checkout URLs. Authorization descriptions keep company billing separate from installation reconciliation; the callback explicitly overrides bearer authentication, documents ignored unsigned fields and returns plain `success` only for a durable verified receipt. Missing merchant configuration, storage failure, timeout and uncertain creation remain errors rather than fabricated payment success.

Both changed YAML documents parsed with duplicate-key rejection; 165 local references resolved, including all four new paths. Explicit checks verified the callback's unauthenticated signed boundary, exact acknowledgement and closed-status enum. Public-boundary and whitespace checks passed. This is contract structure verification alongside the preceding gateway fixtures, not complete OpenAPI conformance testing or live payment qualification.

## Checkout availability checkpoint — 2026-10-06

Company-authorized `GET /admin/v1/organizations/{organization}/billing/payment-methods` reports the configured checkout method codes only when integration exists and the company has a CNY account. Missing integration or account produces an explicit unavailable reason and empty choices. It performs no upstream query, creates no account and exposes no merchant credentials or account identifiers. Discovery requires company billing read access; creation still independently requires write permission and rechecks configuration/intent. Availability is not live collection qualification.

Fresh PostgreSQL gateway fixtures verify configured CNY availability, missing CNY account, unavailable integration, unauthenticated rejection, foreign-company rejection and absence of merchant/secret fields. All three payment gateway tests passed; all 90 SDK tests passed, including the new bodyless scoped discovery method, cancellation and invalid-route rejection. The exported SDK type and OpenAPI operation match the response. YAML and 167 local references passed. Customer checkout UI and actual merchant collection remain open; F05 is not complete.

## Backend checkout recovery history — 2026-10-06

Company-authorized `GET /admin/v1/organizations/{organization}/billing/topups` returns saved intents with creation dates, customer amounts, status and pending checkout URLs. It uses bounded 100-row keyset pages; `next_cursor` is passed as `before`. Foreign/missing cursors fail. The backend remains the source of truth across reconnecting and browser changes; no browser storage is needed to rediscover unfinished checkout. Paid/closed orders withhold checkout URLs. Internal routing/cursor references remain API-only values, not product labels; merchant/platform identity and procurement data are excluded.

All 19 billing/top-up PostgreSQL tests and three gateway payment tests passed. The history fixture creates 101 company orders plus a foreign order, verifies the 100/1 page split, exact cursor exclusion, foreign/missing cursor rejection, reopened-store checkout recovery and closure hiding. Gateway fixtures check company-owner list access and foreign-company rejection. All 91 SDK tests passed; storage/gateway all-target Clippy passed. Both YAML documents and 168 local references passed. No customer checkout UI changed: the existing global settings pattern and actual OpenRouter Credits page were inspected, but browser checkout, live merchant settlement and complete F05 remain open.

## Packaged recovery example — 2026-10-06

The npm package includes `examples/inspect-topups.mjs`, a read-only company checkout availability/history client. It preserves exact customer amounts, follows explicit bounded cursors with `--all` and omits internal references, checkout URLs and unrecognized confidential fields from output. Missing dates, contradictory terminal checkout links, invalid amounts, missing continuation and pagination loops fail without successful partial output. Authorization failures publish the HTTP status without the private response body. This client creates no order and claims no external payment reconciliation.

All 96 SDK tests passed. A fresh npm archive was extracted and all five recovery-example tests passed against its packaged example and runtime using controlled local HTTP responses. The archive contains the availability/history methods, types, README and executable example. No live merchant request or customer browser checkout was performed. The standard development service was stopped during this checkpoint; global Billing & payments UI wiring and rendered acceptance remain open.

### Global funding UI checkpoint — 2026-10-06

Global Settings → Payments reads payment availability and saved company top-ups. Authorized customers can enter an exact CNY amount, choose a configured payment method and create one checkout. An uncertain response never automatically reposts the creation request; customers can inspect saved orders and resume a pending checkout. Status checks read the selected saved order, terminal orders have no payment link, and observed paid orders refresh account balance and transactions. History pagination remains company scoped. Internal identifiers and merchant details are not displayed.

All 273 dashboard tests across 48 files passed, including six funding tests for exact amounts, configured choices, pending recovery, uncertain responses, read-only/unavailable states and paid status refresh. Type checking passed. The live global settings dialog was inspected at desktop and 390px: unavailable funding offers no fabricated Add funds action, the close control is reachable, and document width stays within the viewport. A source copy change appeared in the same open dialog without navigation or reload, verifying development HMR on port 2566.

Configured Add funds, its open payment-choice menu and pending checkout were inspected at desktop and 390px using a clearly labelled, isolated UI fixture mounting the real component. The temporary fixture was removed. This proves rendering and controlled interactions only: no merchant payment was made and no production balance was fabricated. Live merchant collection, paid settlement, worker/process restart recovery, refunds and complete F05 acceptance remain open.

### Pending-order identity recovery — 2026-10-06

Merchant query recovery now persists the verified platform reference even when the order is still pending. Previously this evidence was discarded until a paid or closed response arrived. The shared query-evidence application path now rejects any later platform-reference substitution before settlement or closure; a pending response still grants no funding authority.

All four gateway payment tests passed on fresh PostgreSQL through migration 0096. The new test applies controlled, already-verified query evidence to the production persistence path: pending identity survives reopening, mismatched paid and closed identities produce neither settlement nor closure, and repeated matching paid evidence creates exactly one settlement. Existing authorization, private configuration and durable callback tests also pass. Gateway all-target Clippy passed with warnings denied. This is controlled query-evidence and database coverage, not real merchant HTTPS traffic or process-restart payment qualification; F05 remains open.

## Stripe authentication foundation — 2026-10-07

Current implementation scope reviewed 2026-10-12. Historical fixture commands
were executed; their outcomes are disregarded. This section describes code and
contracts, not successful merchant transactions or runtime acceptance. Earlier
notes that gateway initiation, callbacks or bound-session recovery were unwired
are superseded by the current implementation below.

The protocol module authenticates exact raw webhook bytes with HMAC-SHA256,
constant-time signature verification, rotation signatures and a five-minute
past/future timestamp window. Body and signature/header counts are bounded;
safe failures omit payloads and credentials. Paid evidence must match the saved
session, order, merchant, amount, currency and test/live mode. Connected-account
events remain unsupported without explicit account binding.

`POST /admin/v1/organizations/{organization}/billing/topups` is wired to Stripe
creation when the selected integration has an enabled configured method and the
company has the matching currency account. The implementation validates exact
minor units, saves the intent and commits a durable creation claim before remote
contact. Replaying an uncertain claimed order does not create another session.
API-key configuration is required for creation; callback-only configuration does
not advertise checkout methods. Explicit integration selection never falls
through to another adapter.

`POST /payments/stripe/notify` is wired to bounded raw-signature verification,
saved merchant/session/order checks and atomic funding/receipt settlement.
Browser return URLs grant no funds. The endpoint acknowledges success only after
durable handling. This implemented contract is distinct from actual signed
merchant callback qualification; no fixture outcome proves funding correctness.

`POST /admin/v1/organizations/{organization}/billing/topups/{order}/reconcile`
is wired to fixed-origin authenticated retrieval of an already bound Stripe
session. It requires the saved merchant alias, amount/currency and test/live mode;
it never creates another checkout. Confirmed paid or closed states use their
existing durable settlement/closure paths; pending state grants no balance.
Unknown session identity after uncertain creation remains outside bound-session
recovery. Refund initiation remains unsupported.

Hosted URLs retain their bounded Stripe HTTPS-origin and fragment contract;
other adapters retain their own URL/reference rules. Native methods, signatures
and merchant activation cannot be inferred from the other adapters. See the
[administration inventory](#administration-support-inventory-api) for supported
versus locally enabled state and the generated `createCustomerTopup` /
`reconcileCustomerTopup` operations for current authorization and request schemas.
Full real Stripe creation/callback/restart qualification remains unverified;
activating every external merchant is not an internal-readiness prerequisite.

## Administration support inventory API

`GET /admin/v1/platform/payments/integrations` returns the three supported adapter
identifiers, display names, configuration mechanisms and capability boundaries.
Use `admin.listPaymentIntegrations()` in the JavaScript SDK. Installation credentials
and members with an explicit platform-administrator grant can read this inventory.
A company owner or viewer without that grant cannot inspect platform payment
administration. The response exposes no merchant secrets and requires no upstream access.
Saved EPay settings are read privately to resolve the current local checkout state.

`query_recovery` is `unsupported` for EPay, `bound_session` for Stripe and
`saved_order` for native Zhifux. `refunds` means initiating refunds, which is not
implemented by these adapters. `checkout_enabled` indicates an enabled local checkout configuration, while
`enabled_methods` lists its configured method identifiers (empty when disabled).
These fields refresh after a saved EPay change without restarting. Stripe and
native Zhifux reflect the process configuration. They do not establish merchant
approval or funding. The inventory is not the customer checkout menu: continue
to use company `payment-methods` for account-currency eligibility. No inventory flag
claims merchant activation or a successful real transaction.

Current-input verification used the built SDK against the restarted gateway:
installation access returned exactly the documented fields and three adapters;
company owner/viewer access returned 403 and an invalid credential returned 401.
The company balance was unchanged before/after and temporary operators were
revoked. This verifies inventory serialization and authorization, not settlement.

### Local checkout state verification

A fresh isolated Gateway was exercised through the administration API with all
integrations initially disabled. Saving enabled EPay settings immediately added
`alipay` and `wxpay` to its inventory entry; the other entries remained disabled.
Restart preserved the response. Disabling EPay emptied its enabled methods while
retaining the support inventory, also after restart. Responses excluded merchant
identity, URLs and secret values. An ordinary company viewer was denied; an
explicit platform grant allowed access and revocation removed it immediately.

Independent reopening of the stopped database confirmed configuration revision 2,
audit revisions 1 and 2, and no top-up orders or balance entries. This checks local
configuration and authorization, not merchant activation or payment settlement.

### Unsupported reconciliation routing

The installation reconciliation endpoint dispatches only native Zhifux orders to
its native runtime and Stripe orders to bound-session recovery. Saved EPay orders
return HTTP 501 with `unsupported_operation_error` before native runtime access;
other unsupported adapter identifiers also return 501. Authentication and saved
order lookup precede this decision. EPay signed notifications remain the available
settlement mechanism. This aligns the endpoint with the support inventory rather
than reporting a missing native merchant configuration as an EPay upstream fault.

The implementation and contract were inspected and compiled. The current local
database has no saved top-up orders, so the new EPay order branch has not been
verified by a current-input end-to-end run. No fake paid order or fixture outcome
is used to claim that verification.

## Platform grant and EPay secret lifecycle checkpoint

On 2026-10-10, a current native run exercised EPay configuration with a company
viewer explicitly granted platform administration by a database administrator.
The same member session could save a disabled configuration, retain its key by
sending an empty key field, change a supported method, restart the gateway, and
explicitly replace the key. All three configuration events retained that member's
audit identity. Independent AES-GCM decoding of the saved database ciphertext
confirmed original-key retention and replacement; response inspection found no
secret values. The supplied keys were fresh private configuration inputs, not
asserted activated merchant credentials.

Before the grant, both the viewer and an ordinary company owner were denied
configuration reads. After grant revocation, both reads and writes through the
same viewer session were denied again. Denied writes left the saved revision and
ciphertext hash unchanged. Independent database reads found three configuration
events, no checkout orders and no balance entries. Original development data and
credentials were preserved; isolated processes were stopped.

This verifies the actual local configuration, encryption, audit and authorization
workflow. It does not establish merchant eligibility, upstream payment success,
callback delivery or external settlement, and none was required for this check.

### Platform-member inventory consistency — 2026-10-10

A current native request reproduced a permission mismatch: a company viewer with
an explicit platform-admin grant could use platform payment configuration but
received 403 from the support inventory. The inventory now uses the same shared
platform authorization helper. Customer company roles alone still grant no
platform access, and no merchant configuration is included in the inventory.

On a fresh isolated gateway/database, a viewer initially received 403. After an
explicit database-administrator grant with its immutable event, the same session
received 200 and exactly the installation-visible adapter/field inventory.
Restart retained access. Revoking the grant with its event immediately restored
403 for that session. Independent database reads confirmed both grant events,
zero top-up orders and zero balance entries. The original development database
and encrypted credential identity remained unchanged. This verifies the exercised
permission and serialization boundary, not payment activation or settlement.

## EPay checkout and configuration concurrency

EPay checkout admission carries the configuration revision read with its runtime
settings. Before saving payment intent, it takes a shared PostgreSQL advisory
transaction lock and rechecks that revision. Configuration replacement uses the
same lock exclusively and retains its pending-order guard. Concurrent checkouts
can share the lock; a configuration write cannot pass an unfinished checkout.
Revision zero denotes deployment configuration and conflicts if saved database
configuration appeared meanwhile. Runtime reads now obtain the revision and
configuration from one database snapshot instead of two separate lookups.

If checkout commits first, replacement sees the pending order and returns 409.
If replacement commits first, stale checkout returns 409 before creating an
order; retry reloads the current configuration. No HTTP fields or database schema
change. Deployment-provided merchant configuration must still be consistent
across replicas; a database revision cannot version independently edited process
environments. This change does not rotate historical payment secrets.

Two current-input native Gateway runs exercised both orderings on independent
PostgreSQL instances. Database locks gated the actual HTTP mutations. In the
checkout-first run, checkout returned 200 and replacement returned 409, retaining
revision 1 and its merchant; replay retained one order. In the replacement-first
run, revision 2 committed and stale checkout returned 409 with zero orders; a
new request created one checkout for revision 2's merchant. Both survived restart.
Independent reopening confirmed the matching merchant, configuration revision
and audit-event count, one order/checkout, and no settlements, closures or balance
entries. The temporary verification trigger was removed.

These are local configuration/intent operations with verification-only merchant
settings and an unvisited example checkout URL. No external merchant was
contacted, no payment was made, and no callback or funding receipt was invented.
This verifies cross-process admission/configuration consistency, not successful
external payment, merchant activation or callback settlement.

### Shared checkout admission across companies

A further current-input run used two native Gateways and two company accounts.
The first checkout held the configuration `ShareLock` while deliberately blocked
on its company row. The second company's checkout completed through the other
Gateway before that row lock was released. Only then did the first complete.
Replaying the first request retained exactly two orders, and process replacement
preserved both checkouts and configuration revision 1.

Independent reopening confirmed two distinct company orders/checkouts using the
same configured merchant, one configuration event, and no settlement, closure or
funding records. This checks that the new shared configuration lock does not
serialize independent company admissions. It is not a throughput benchmark or
external payment qualification. No checkout URL was visited.

### Concurrent EPay intent replay and company isolation

A current-input native run sent 16 simultaneous identical checkout POSTs across
two Gateway processes for one company. All returned the same saved response,
and the database contained one order and one checkout. Reusing the idempotency
key with a different amount returned 409 without changing that amount. A second
company used the same idempotency key and received its own independent order.
Restarting the Gateway and replaying the original request returned the same
response without adding another order.

Independent reopening confirmed two distinct company orders/checkouts sharing
one client idempotency key, each with the intended CNY amount, one unchanged
merchant configuration revision and no settlement, closure or balance entries.
This is actual HTTP/database intent processing with unvisited verification-only
checkout URLs; no external payment or funding evidence was simulated. It covers
concurrent pending-intent replay, not replay after merchant rotation on a paid
or closed historical order.

### Runtime saved-configuration corruption

A current native Gateway ran with valid deployment EPay settings and a different
valid configuration saved through the management API. In its isolated database,
a one-byte ciphertext fault was introduced while the process remained running.
Configuration GET, payment-method listing and checkout POST each returned 502
without merchant keys, encryption key or ciphertext in their response bodies.
No order or balance entry was created; the valid deployment settings were not
used as a fallback.

Restoring the exact original ciphertext recovered the APIs and allowed one
checkout using the saved merchant, not the deployment merchant. Process
replacement preserved the saved configuration. Independent database reopening
matched its SHA-256/revision, one configuration audit event, the correct merchant
on the single order, and no funding, settlement or closure records. This checks
runtime failure handling after the configuration-snapshot change, separately
from startup rejection. It neither contacted a merchant nor exercised a payment
callback, and did not modify the original installation's database or keys.

### Consistent checkout detail and history — 2026-10-11

Checkout detail now reads intent, payment/closure status and the customer checkout
URL in one database statement. It shares the customer-safe SQL projection with
history, replacing separate status reads while preserving the existing detail
response fields. History alone includes the creation timestamp. Merchant secrets
and procurement fields are excluded from this projection.

A fresh isolated current-input run created 105 pending EPay checkout intents
through the actual management API. Each detail matched its history row, excluding
that timestamp. Pagination returned 100 then 5 distinct orders; cursor replay and
identical checkout replay survived restart. A changed amount under the same
idempotency key returned 409. Detail requests addressing a real order under a
different company, or a missing order, returned 404.

An independent verifier reopened the stopped database, matched all 105 saved
HTTP detail/history artifacts to the stored intents and checkout URLs, and
independently checked their signatures and exact amounts. There were no
settlements, closures, funding receipts or balance entries. Checkout URLs were
not followed. This verifies local checkout creation, persistence and pending-state
reads; paid/closed transitions and concurrency with a real payment callback remain
unverified by this run. No merchant activation or payment success is claimed.

### Checkout recovery after lost commit acknowledgement — 2026-10-11

A current native gateway (`3bb165b`) created a locally signed EPay checkout in a
fresh isolated PostgreSQL database. A protocol proxy withheld the database's
successful COMMIT acknowledgement for the initial order transaction. The actual
checkout API returned 503, while detail exposed the saved intent as
`reconciliation_required` with no checkout URL.

Eight concurrent retries with the original intent/key produced one identical
pending checkout for the original order. A changed amount returned 409. Gateway
restart preserved the same order and checkout URL. No checkout URL was followed,
no merchant was contacted, and no paid evidence was generated.

An independent process reopened the stopped database, matched the stored intent,
amount/currency/idempotency key and checkout to saved HTTP responses, and
independently recomputed the checkout signature. It confirmed one order and
checkout and no settlement, funding receipt or balance entry. This verifies the
local EPay intent-to-checkout recovery window; remote Stripe/PaymentFM creation,
payment callbacks and received-cash funding require separate evidence. Original
merchant configuration, database and encryption identity were unchanged.

### Checkout authorization after database waits — 2026-10-11

A current-input native run reproduced a revoked-session race: an owner submitted
checkout while another transaction held its company row lock; the session was
revoked before releasing the lock, but checkout returned 200 and saved an order.
No payment was made and no balance was credited.

Gateway checkout creation now supplies the authenticated member to shared intent
storage for EPay, Stripe and native PaymentFM. After configuration and account
lock waits, the transaction locks the current member/session rows and verifies
company scope, owner/admin role, revocation and expiry before reading an existing
intent or inserting a new one. Installation/internal callers retain their explicit
separate authorization path. This is intent-creation authorization, not a promise
to cancel remote work whose authorized intent has already committed.

Repeating the actual EPay lock/revocation sequence returned 401 after the change.
Independent reopening confirmed the revoked session and zero orders, checkouts,
provider bindings, funding receipts and balance entries. A separate run kept the
owner session valid during the same lock wait and returned 200; independent
reopening confirmed one order/checkout and no funding. The lost-acknowledgement
checkout run above was also repeated and independently reconciled after this
change. These runs do not qualify remote Stripe/PaymentFM execution, signed paid
callbacks or received-cash funding. No fixture result supports these conclusions.

The same current-input authorization check also covered a role downgrade from
owner to viewer during the company-lock wait. A separate run set a short future
session deadline before starting checkout, observed the checkout transaction
waiting, and held the lock until that deadline elapsed. Both requests returned
401 and created no order. Independent reopening verified the downgraded role or
expired session and absence of orders, checkouts, provider bindings, funding
receipts and balance entries. The expiry run crosses the deadline while the
transaction is open; it does not rely on a transaction-start timestamp or merely
submit an already-expired credential. These controlled changes affected isolated
databases only.

### JavaScript SDK query recovery

`admin.reconcileCustomerTopup(companyId, orderId)` calls the installation-only
saved-order reconciliation endpoint. Unlike `getCustomerTopup`, it may query the
original merchant. It never creates a checkout or automatically retries. Handle
unsupported recovery (501), unavailable/unresolved evidence (502), and permissions
explicitly; a successful response describes durable status, not necessarily a
paid order. EPay remains notification-driven and returns 501.

A current-input SDK run against an isolated native gateway returned 501 for an
existing EPay order, 403 for a company owner, and 404 for a missing order. Reads
before and after matched. Independent database reopening confirmed the original
pending checkout and no settlement, closure, funding receipt or balance entry.
This checks SDK wiring and refusal behavior, not successful merchant recovery.

Company-scoped workspace and checkout creation now share the internal
`authorize_company_writer_in_tx` storage helper. Each caller retains its own
business-lock order and explicit installation/internal path. The shared helper
locks current member/session rows, checks company-wide owner/admin scope and
revocation, then checks expiry using wall-clock time after lock acquisition.
This avoids maintaining divergent copies of the same transactional policy.

After extraction, actual native runs repeated revoked-member workspace replay,
checkout expiry during a company-row wait, and an authorized waiting checkout.
Independent database reopening confirmed the two denials preserved records and
receipts, while the authorized request produced one pending order without funding.
Compilation and Clippy completed separately; fixture outcomes are not evidence.

### Served reconciliation documentation — 2026-10-11

The running documentation site's implemented-operations page was inspected in a
browser at desktop width and 390px. The reconciliation section, authentication
and path parameters were readable; the narrow navigation opened and the document
had no horizontal overflow. Its description explicitly preserves EPay's 501
query-recovery boundary and separates successful status retrieval from funding.
An independent HTTP read of the downloadable annotated OpenAPI found the
reconciliation operation exactly equal to the committed contract. This verifies
that operation's documentation delivery, not merchant activation or settlement.

## EPay checkout endpoint normalization — 2026-10-11

EPay configuration accepts either the HTTPS gateway base or its complete
`submit.php` endpoint. A base such as `https://merchant.example/pay/` produces
`/pay/submit.php`; a supplied `/pay/submit.php` (including a trailing slash) keeps
that same endpoint instead of appending another `/submit.php`. Queries, fragments
and URL credentials remain prohibited by the existing configuration validation.
Previously, supplying a complete checkout endpoint produced
`/submit.php/submit.php`. An actual management HTTP checkout reproduced that
incorrect saved URL. Earlier hostname/signature checks did not verify this path.

After the correction, four isolated native runs created actual pending CNY 12.34
orders for a root base, subdirectory base, full endpoint and full endpoint with a
trailing slash. The configured example host was never contacted: classic EPay
checkout construction is local. Each returned URL had the expected path, exact
amount and independently calculated signature. Replaying the same intent after
restart returned the identical saved order; conflicting amounts remained 409.
Independent stopped-database reopening matched the stored checkout URL to each
HTTP artifact, with exactly one order and no settlement, balance entry or funding
receipt per run. Malformed notification requests did not credit funds.

These observations qualify local checkout construction and persistence in the
changed development binary, not merchant acceptance or received-cash settlement.
Existing immutable checkout URLs are not rewritten by this change. No fixture
outcome supports the observations.

## Reject oversized checkout configuration before creating orders

Enabled EPay configuration now validates the complete encoded checkout URL against
the 2,048-byte durable storage limit. The probe uses the actual 32-character order
reference width, the largest representable two-decimal CNY amount and every enabled
method. The protocol builder also enforces the limit. This includes percent-encoded
notification/return URLs and signing parameters, not just the endpoint length.

An actual management run reproduced the previous defect: a long notification URL
saved successfully, but checkout creation returned 400 after creating one pending
order with no checkout. Such an order also prevented ordinary configuration edits.
After correction, the same configuration returned 400 before configuration or
order persistence. A separately calculated exact-boundary configuration produced
a 2,048-byte checkout for CNY 9,223,372,036.85; adding one byte was rejected before
any order existed. The boundary order's encoded amount and signature matched
independent calculations, and replay after restart returned the same saved order.
Independent reopening matched the HTTP checkout artifact and found one order,
one checkout and no settlement, balance entry or funding receipt. No payment URL
was followed or external payment initiated. These are local construction and
persistence observations from the changed development binary, not merchant
acceptance. Existing saved orders and links are not automatically rewritten.

A follow-up repeated the 2,048-byte boundary, oversized rejection, signature and
restart replay on clean committed `e3263df`; independent reopening again matched
the saved checkout with no funding. Before refreshing the native development
service, a fresh backup restored into isolated PostgreSQL retained six complete
business-data fingerprints, schema 276 and authenticated encrypted identities
across startup/restart. The native service then became ready on that clean binary
with configuration, encrypted credential revisions and durable record counts
unchanged. This closes the shared-development-binary limitation for this boundary;
it does not qualify merchant activation or alter existing checkout records.

## Atomic local EPay checkout persistence

EPay intent and locally signed checkout now commit in one authorized storage
transaction, under the existing company/account and configuration locks. The
protocol signer is a synchronous local formatter; no upstream network work runs
inside the transaction. Existing checkout links remain immutable on replay.
Older pending intents without links can be completed under their original order
and idempotency identity. Paid/closed records are not given new checkout links.
This does not change remote creation semantics for Stripe or native Zhifux.

An actual isolated PostgreSQL write fault on checkout insertion reproduced the
previous state: HTTP 503 with one intent and no link. After the change, the same
fault returned 503 with neither record retained. Removing the fault and retrying
the original client intent saved exactly one order/link; restart replay was
identical. Separately, clean pre-change `e3263df` produced a real incomplete
intent under that fault. The changed binary opened a stopped copy and recovered
its link under the same original order ID, preserving replay after restart.
Independent reopening matched the saved HTTP checkout artifacts and found no
settlement, balance entry or funding receipt in either recovered database.

The 2,048-byte configuration boundary and exact maximum-amount checkout were also
rechecked on the changed binary. Release compilation and all-target gateway/storage
Clippy completed; no fixture outcome is used as behavioral evidence. These runs
qualify the exercised local transaction failure/recovery, not merchant funding,
every database commit-acknowledgment failure or all payment adapters.

### Clean two-gateway contention and native integration

Clean `b6ec01f` repeated the local checkout contract across two native gateways.
Sixteen simultaneous identical requests in one company returned identical order
and checkout data, with one stored pair. A changed amount returned 409. Reusing
the idempotency value in another company created its separate pair. Restart
preserved exact replay. Independent reopening confirmed the two company-scoped
orders/links and no settlement or balance entries.

A separate actual database-lock interleaving held checkout admission while a
second gateway attempted to replace the merchant configuration. PostgreSQL
inspection confirmed the shared configuration lock and waiting replacement.
After checkout committed, replacement returned 409; the order, signed link and
configuration remained bound to the original merchant/revision. Restart and
independent reopened-database checks retained one order/link and no funding.
These observations apply to local checkout; no external payment was requested.

Before native integration, a fresh backup/restore and independent full-row
fingerprint comparison preserved Supplier credentials, organizations, workspaces,
ledger entries, media jobs and transport timings on schema 276. The clean binary
authenticated retained encrypted records with the existing key and restarted without rotation.
The existing native service was then refreshed to `b6ec01f`; its original
configuration, encrypted credential revisions and durable record counts remained
unchanged.

### Client disconnect during checkout admission

On clean `b6ec01f`, an actual HTTP client submitted an EPay top-up while its
company row was locked by a separate database session. PostgreSQL inspection
confirmed that admission held the shared configuration lock before the client
closed its socket without reading a response. After releasing the row lock and
restarting the gateways, the database contained neither order nor checkout for
that request. Replaying the same client intent and idempotency key created one
complete pair; further replay and another restart returned the identical order.
Independent reopening matched the saved checkout response and exact CNY amount,
with no settlement, closure, funding receipt or balance entry.

This qualifies the observed cancellation timing, not cancellation after every
possible commit boundary. Clients must retain the original idempotency key and
input after connection loss: absence of an HTTP response never proves that an
order was not committed. The server may return an already saved order on replay.
No external payment was initiated and no fixture outcome was used.

### Revocation while checkout waits

On clean `b6ec01f`, an actual company-owner checkout acquired the shared payment
configuration lock and waited on a separately held company row lock. The
installation administrator revoked that owner through HTTP before the row lock
was released. Checkout then returned 401 without an intent, checkout link or
balance entry. Restart continued to reject the revoked token. Independent
reopening confirmed the revoked owner, unchanged configuration audit count and
zero top-up, settlement, funding or balance records.

The verification initially used a row lock that also blocked the revocation audit's
foreign-key check. That run did not establish the intended ordering. It was
replaced with `FOR NO KEY UPDATE`, which still blocked checkout's `FOR UPDATE`
while allowing the revocation audit to commit. The successful run explicitly
observed guarded admission before revocation; no fixture outcome is evidence.

### Forged callback against a retained checkout

On pinned backend `e655a37`, a fresh isolated installation saved an actual pending
EPay checkout through its management/customer HTTP APIs. Sixteen concurrent
unauthenticated GET/POST notifications named that saved order and exact amount
but supplied a forged signature. Each returned HTTP 400. Two further deliveries
after Gateway restart were also rejected. Responses exposed neither the merchant
key nor the saved checkout signature, and customer reads retained the original
pending checkout unchanged.

A separate process reopened the stopped database and matched the saved HTTP
checkout artifact, exact CNY amount and configuration revision. There was one
order/link and no provider payment binding, settlement, closure, funding receipt
or balance entry. The checkout URL was not followed; no merchant payment or
successful payment evidence was fabricated. This current-input run verifies the
exercised invalid-signature rejection and restart boundary, not positive signed
payment acceptance, every malformed-input case or payment throughput.


### Bounded top-up intent recording — 2026-10-12

Top-up intent creation now uses the shared recording transaction budget: each
lock wait is limited to 250 ms and each statement to 2 seconds. This includes
configuration-generation locking, company/account locking, authorization checks,
and atomic saving of a locally signed classic EPay checkout. Existing input
validation, idempotency and transactional rollback are retained. A storage
failure is returned through the existing sanitized error mapping; it is not an
empty successful checkout. These settings do not bound pool acquisition, the
complete HTTP request, or separate merchant network operations.

The available restored installation's EPay configuration was inactive, so a
current-input checkout contention run could not reach this recording boundary.
Its contention, partial-write rollback and retry behavior therefore remain
unverified for this change. Compilation and existing other financial-path
checkpoints do not substitute for that evidence. Supported integration capability
remains distinct from external merchant activation, and no configuration, paid
callback, receipt or balance credit was fabricated to fill this gap.


The clean committed `cefd284` binary built successfully. A current-input run
restored the existing inactive configuration, created a CNY company through the
normal API, and submitted an explicit EPay checkout intent. It received HTTP 400
with the enabled-method/currency denial before recording, both before and after
restart. Independent database reopening and saved response inspection confirmed
unchanged order, checkout-link, ledger and funding-receipt counts. This verifies
the inactive deployment's safe denial on the changed binary, not contention in
the recording transaction. The original installation was untouched.


### Native integration refresh after intent-budget change — 2026-10-12

The clean `cefd284` binary completed a fresh isolated Supplier streaming journey
with the saved personal OpenRouter credential: three actual completions, first
configuration rotation/disablement and second-configuration calls before and
after restart. Independent original-SSE parsing and database reopening matched
reported usage, explicit configuration ownership, pinned customer tariffs and
exact debits, with released reservations. Internal approved test credit was used;
no funding or Supplier earnings was produced. This checks the current text path,
not the unverified checkout transaction contention or commercial settlement.

The existing native integration service then refreshed to that same binary after
a fresh backup, isolated restoration and full-row comparison. Target executable
hash and retained previous executable were checked before graceful replacement.
Readiness returned 200 and authenticated published-routing status matched.
Configuration and secrets file hashes, vendor ciphertexts/revisions and durable
organization, workspace, video and ledger counts stayed unchanged on schema 277.
The refresh did not enable payments or alter the saved integration configuration.


### Actual Zhifux top-up recording contention — 2026-10-12

The clean `cefd284` binary loaded the owner's saved real Zhifux merchant
credentials privately in an isolated restored native installation. A CNY company
was created through the normal API. While another PostgreSQL session held its
company row lock, an explicit Zhifux top-up intent returned sanitized HTTP 503
within the recording budget. No order, checkout link, funding receipt or balance
entry was added. After releasing the lock and restarting Gateway, those original
counts were unchanged. No checkout retry or payment was initiated.

Independent reopening matched the retained counts, saved error body, PostgreSQL
lock-timeout diagnostic and clean executable hash. The merchant credential was
absent from the response and Gateway log. This verifies lock refusal in shared
intent recording for an actual configured integration; it does not verify EPay's
locally signed checkout persistence, partial-write rollback, success after retry,
merchant activation, actual payment or positive funding. The earlier inactive
EPay observations retain their narrower scope. Original runtime configuration,
database and encryption identity were untouched.


### Retry after actual Zhifux recording timeout — 2026-10-12

A subsequent isolated run repeated the company-lock refusal with the saved real
Zhifux configuration on `cefd284`, then released the lock and retried the same
intent. Local recording committed exactly one CNY intent for 1.00 CNY and one
durable remote-creation claim. The actual merchant creation operation returned a
sanitized HTTP 502; no successful merchant identity or checkout was asserted.
Customer detail retained `reconciliation_required` with no checkout URL.

The same-key replay returned that retained state rather than automatically
repeating remote creation. Changing the amount returned 409. Restart preserved
the detail and one creation claim, and another same-key replay stayed identical.
Independent reopening checked the exact amount, currency, payment method and
scope, absence of provider binding, checkout link and settlement, unchanged
funding/ledger counts, saved HTTP bodies and clean binary hash. No merchant
payment was requested or funding manufactured. Logs/response checks found no
merchant credentials. The upstream failure's underlying cause was not retained
as acceptance evidence and remains undiagnosed; this verifies durable uncertain
creation and replay, not positive checkout or funding.


### Safe merchant-creation failure diagnostics — 2026-10-12

Zhifux checkout creation now records a fixed failure category, the internal
saved-order correlation reference and an optional numeric provider application
code in platform logs. Categories are configuration, transport, invalid response,
provider rejection, not paid and protocol. It never logs the error body, signed
request, merchant identity or secret. Customer responses retain the existing
sanitized uncertain-creation error; saved intent and replay semantics are unchanged.

Clean committed `d4718ed` repeated the actual configured lock/refusal/retry path.
The merchant returned a rejection with application code `5008`; its business
meaning has not been independently confirmed. Exactly one creation-failure event
was retained across replay and restart. The saved intent stayed reconciliation
required without a provider binding, checkout or settlement. Independent database
reopening matched the exact intent/creation claim and unchanged funding/ledger;
response and log checks found no merchant credential. Clean build and formatting
checks completed separately. This diagnoses the observed class/code, not the
underlying merchant condition, successful checkout, funding, or every category.
The original native runtime remains on `cefd284` pending a separate deployment.


### Bounded remote-creation claim — 2026-10-12

Remote checkout creation now uses the shared bounded recording transaction when
claiming an already saved intent. The transaction still commits before contacting
the merchant. A database refusal returns a sanitized 503; callers should retry
the same intent and idempotency key rather than create another order.

An actual configured Zhifux run held an exclusive lock on the creation-claim
table. The previous executable remained pending at the 1.6-second observation.
Clean committed `d20d0cf` returned 503 in 259.31 ms while the lock remained held.
The intent was retained, with no creation claim or remote checkout. After release,
a same-key retry made the actual merchant request and returned a sanitized 502,
retaining exactly one claim and a reconciliation-required intent. Identical replay
and restart preserved that state; a changed amount returned 409.

Independent reopening of the stopped native PostgreSQL database checked the
exact scope, 1.00 CNY amount and payment method, retained HTTP artifacts and
executable digest, lock-timeout diagnostic, one safe creation-failure event,
and absence of credentials in responses and logs. There was no provider binding,
checkout, settlement or funding, and no financial entry was added. This verifies
bounded claim refusal and safe recovery from the observed merchant rejection;
it does not qualify successful checkout or payment. The existing native runtime
was updated to this executable with configuration, encrypted credential identities
and durable business record counts unchanged.


### Bounded shared merchant-query admission — 2026-10-12

The cross-process merchant query slot now uses the same bounded recording
transaction as remote creation claims. Only a committed slot permits a provider
query. A lock refusal does not advance the shared query deadline; existing
three-second spacing, process-local admission and reconciliation semantics remain.

An isolated stopped-database copy retained the actual unresolved Zhifux intent
from the preceding creation run, rather than creating another checkout. After
initial recovery acquired a query slot and its spacing elapsed, an exclusive
lock on `payment_query_limits` blocked explicit reconciliation. The previous
`d20d0cf` executable remained pending at the 1.6-second observation and continued
only after release. Clean committed `3a3f02c` returned sanitized 503 in 257.91 ms
while the lock remained held. Its saved query deadline was unchanged.

Independent reopening checked the exact retained scope, amount and method,
unchanged saved intent across restart, raw error response and executable digest,
and PostgreSQL's timeout at the admission write. No merchant credential appeared
in the response or Gateway log. One creation claim remained, without provider
binding, checkout, settlement, funding or new financial entries. This verifies
Zhifux's shared query-admission refusal, not positive paid-order verification or
Stripe query behavior. The original native runtime was updated with configuration,
encrypted identities and durable business counts unchanged; a fresh backup restored
with matching full-row business fingerprints before replacement.


## Saved customer top-up reads under contention — 2026-10-12

Clean `7d7df96` uses the shared bounded read-only transaction initializer for
customer top-up history and detail. A history cursor lookup and its page share
one repeatable-read snapshot. Transaction-local lock/statement limits are
250 ms/2 s; they do not replace pool admission or a complete HTTP deadline.
Timeout returns sanitized 503 without partial or empty-success data. Detail
preserves its existing shape; history additionally includes `created_at`.
Handler annotations and generated OpenAPI record these boundaries.

An isolated stopped copy retained one actual uncertain merchant-creation intent
from the earlier creation-claim workflow. The read deployment had no enabled
checkout integration: the platform inventory still listed EPay, Stripe and
Zhifux with checkout disabled and empty enabled-method lists. An ordinary company
owner could recover the existing history and detail without merchant activation
or an upstream query. The saved state remained `reconciliation_required`, with
no checkout URL, rather than paid or empty history.

A separate native PostgreSQL session held an exclusive order-table lock for each
HTTP read. Clean `73d0c46` was observed waiting on the history, detail and cursor
queries; each remained pending through approximately 1.6 seconds and returned
only after release. Clean `7d7df96` returned 503 while each lock remained held:
266.60 ms for history, 258.83 ms for detail and 254.97 ms for cursor continuation.
PostgreSQL independently recorded the three lock-timeout cancellations.

After each lock release and Gateway restart, original history/detail returned
unchanged. Continuing after the sole saved order returned the legitimate empty
older page; a missing cursor returned 409. Foreign-company owners and ordinary
company viewers could not read the target history/detail. Revoked-owner detail
returned 401. Those refusals did not disclose the saved order reference.

Independent reopening matched customer currency, exact amount and method to the
saved order, checked complete order/creation-claim row fingerprints, and verified
that the original single intent and claim remained. No Provider binding,
checkout, settlement, closure, customer balance entry or funding receipt was
created. Customer projections excluded merchant/aggregator identity, internal
account/idempotency fields and procurement information. Temporary actors were
revoked. An initial verifier assumed list/detail equality without accounting for
the documented creation timestamp; it was corrected before qualification and
supplies no product-defect evidence.

This qualifies the exercised saved-intent lock refusal, recovery and access
boundary. It does not qualify large-history performance, concurrent paid/closed
transitions, every callback/write deadline or positive funding. External merchant
activation is deployment qualification, not a prerequisite for the support
inventory or recovery-read capability. No paid receipt was fabricated. Static
clippy and annotation checks completed separately; fixture outcomes are not
evidence. The native upgrade followed a fresh isolated backup restore/comparison,
preserving original configuration, encrypted identity and business record counts.

## Automatic payment recovery

`NIU_PAYMENT_POLLING` controls the Gateway's automatic native Zhifux query
worker. The default is `true`, preserving automatic recovery for configured
merchants. Set it to the exact value `false` to prevent background merchant
queries. Signed callbacks and authorized manual reconciliation remain available;
this setting does not disable checkout or make uncertain orders terminal.
Values other than `true` or `false` refuse normal Gateway startup with a sanitized
configuration error before payment runtime initialization. Offline encryption
commands do not start payment workers.
