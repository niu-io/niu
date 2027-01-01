---
title: "NiuAdminClient"
description: "Generated TypeScript declaration for NiuAdminClient"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

## Constructor and members

### constructor

```typescript
constructor(options: NiuAdminOptions);
```

### listWorkspaceReviewPools

```typescript
/** Read-only member review; no workspace API key or agent delegation required. */
listWorkspaceReviewPools(workspace: string, after?: string, options?: RequestOptions): Promise<import('./index.js').EvaluationPage<import('./index.js').WorkspaceModelPool>>;
```

### previewWorkspaceReviewPool

```typescript
/** Read-only member preview of a workspace routing policy without saving or dispatching inference. */
previewWorkspaceReviewPool(workspace: string, configuration: import('./index.js').WorkspaceModelPool, context?: import('./index.js').WorkspacePoolPreviewContext, options?: RequestOptions): Promise<{
    data: import('./index.js').WorkspacePoolPreview;
}>;
```

### getWorkspaceReviewPool

```typescript
getWorkspaceReviewPool(workspace: string, slug: string, options?: RequestOptions): Promise<{
    data: import('./index.js').WorkspaceModelPool;
}>;
```

### setWorkspaceReviewPool

```typescript
setWorkspaceReviewPool(workspace: string, slug: string, configuration: import('./index.js').WorkspaceModelPool, options?: RequestOptions): Promise<{
    data: import('./index.js').WorkspaceModelPool;
}>;
```

### deleteWorkspaceReviewPool

```typescript
deleteWorkspaceReviewPool(workspace: string, slug: string, revision: number, options?: RequestOptions): Promise<void>;
```

### getWorkspaceReviewPoolHistory

```typescript
getWorkspaceReviewPoolHistory(workspace: string, slug: string, before?: number, options?: RequestOptions): Promise<{
    data: import('./index.js').WorkspaceModelPool[];
    next_before: number | null;
}>;
```

### getWorkspaceReviewPoolSelections

```typescript
getWorkspaceReviewPoolSelections(workspace: string, slug: string, options?: RequestOptions): Promise<{
    data: import('./index.js').WorkspacePoolSelection[];
}>;
```

### listWorkspaceReviewSubscriptions

```typescript
listWorkspaceReviewSubscriptions(workspace: string, options?: RequestOptions): Promise<{
    data: import('./index.js').EventSubscription[];
    limit: 32;
}>;
```

### getWorkspaceReviewSubscription

```typescript
getWorkspaceReviewSubscription(workspace: string, slug: string, options?: RequestOptions): Promise<{
    data: import('./index.js').EventSubscription;
    processed_cursor: string;
    authorization_active: boolean;
}>;
```

### getWorkspaceReviewDeliveries

```typescript
getWorkspaceReviewDeliveries(workspace: string, slug: string, options?: RequestOptions): Promise<{
    data: import('./index.js').EventDelivery[];
    limit: 100;
}>;
```

### listWorkspaceReviewEvaluations

```typescript
listWorkspaceReviewEvaluations(workspace: string, after?: string, options?: RequestOptions): Promise<import('./index.js').EvaluationPage<import('./index.js').EvaluationDefinition>>;
```

### getWorkspaceReviewEvaluation

```typescript
getWorkspaceReviewEvaluation(workspace: string, slug: string, revision?: number, options?: RequestOptions): Promise<import('./index.js').EvaluationDefinition>;
```

### setWorkspaceReviewEvaluation

```typescript
setWorkspaceReviewEvaluation(workspace: string, slug: string, definition: import('./index.js').EvaluationDefinition, options?: RequestOptions): Promise<import('./index.js').EvaluationDefinition>;
```

### listWorkspaceReviewEvaluationRuns

```typescript
listWorkspaceReviewEvaluationRuns(workspace: string, slug: string, after?: string, options?: RequestOptions): Promise<import('./index.js').EvaluationPage<import('./index.js').EvaluationRunBrief>>;
```

### getWorkspaceReviewEvaluationRun

```typescript
getWorkspaceReviewEvaluationRun(workspace: string, slug: string, run: string, options?: RequestOptions): Promise<import('./index.js').EvaluationReceipt>;
```

### compareWorkspaceReviewEvaluationRuns

```typescript
compareWorkspaceReviewEvaluationRuns(workspace: string, slug: string, left: string, right: string, options?: RequestOptions): Promise<import('./index.js').EvaluationComparison>;
```

### createOperatorIdentity

```typescript
/** Owner-only scoped role change. Preserves sessions/scope; reload after a stale-role409.
 * Rejects self changes and protected actors. Never issues a replacement token.
 */
/** Durable identity-only creation (with optional atomic sign-in email/password). Replay returns the same user, never a new session or token. */
createOperatorIdentity(input: {
    organization_id: string;
    project_id?: string | null;
    name: string;
    role: OperatorAccessRole;
    email?: string;
    password?: string;
}, options: RequestOptions & {
    idempotencyKey: string;
}): Promise<{
    operator: OperatorAccessView;
    session: null;
    token: null;
}>;
```

### createMemberInvitation

```typescript
/** Create a one-time invitation and return its link secret exactly once. */
createMemberInvitation(organizationId: string, input: MemberInvitationInput, options?: RequestOptions): Promise<CreatedMemberInvitation>;
```

### listMemberInvitations

```typescript
/** Owner-only invitation directory; never returns redemption secrets. */
listMemberInvitations(organizationId: string, options?: RequestOptions): Promise<{
    data: MemberInvitation[];
}>;
```

### cancelMemberInvitation

```typescript
/** Cancel a pending invitation. Repeated cancellation is idempotent. */
cancelMemberInvitation(invitationId: string, options?: RequestOptions): Promise<void>;
```

### previewMemberInvitation

```typescript
/** Inspect a signed-in recipient's invitation before acceptance. */
previewMemberInvitation(token: string, options?: RequestOptions): Promise<{
    data: MemberInvitationPreview;
}>;
```

### acceptMemberInvitation

```typescript
/** Accept an invitation for the signed-in account and switch to its exact role/scope. */
acceptMemberInvitation(token: string, options?: RequestOptions): Promise<AcceptedMemberInvitation>;
```

### listOperatorsPage

```typescript
/** Scope is enforced before pagination; follow next_cursor to avoid incomplete user recovery. */
listOperatorsPage(query?: {
    organizationId?: string;
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: OperatorAccessView[];
    next_cursor: string | null;
}>;
```

### getMemberPasswordConfiguration

```typescript
/** Read saved sign-in metadata; this does not establish browser sign-in availability. */
getMemberPasswordConfiguration(operatorId: string, options?: RequestOptions): Promise<MemberPasswordConfiguration>;
```

### setMemberPassword

```typescript
/** Provision or explicitly reset a member password. Refresh the revision after an uncertain outcome; never blindly retry. */
setMemberPassword(operatorId: string, input: MemberPasswordInput, options?: RequestOptions): Promise<{
    revision: number;
}>;
```

### issueMemberPasswordReset

```typescript
/** Issue a single-use, one-hour password reset secret. Set `sendEmail: true` to email the link directly when email delivery is configured. */
issueMemberPasswordReset(operatorId: string, options?: RequestOptions & {
    sendEmail?: boolean;
}): Promise<{
    token: string;
    expires_at_unix: number;
    emailed: boolean;
}>;
```

### updateOperatorRole

```typescript
updateOperatorRole(operatorId: string, input: OperatorRoleUpdate, options?: RequestOptions): Promise<{
    data: OperatorAccessView;
}>;
```

### getMemberProfile

```typescript
/** Read the current member; this never selects a caller-supplied operator ID. */
getMemberProfile(options?: RequestOptions): Promise<{
    data: MemberProfile;
}>;
```

### updateMemberProfile

```typescript
/** Omitted/null avatar clears it. Stale revision returns 409; reload before retry. */
updateMemberProfile(input: MemberProfileUpdate, options?: RequestOptions): Promise<{
    data: MemberProfile;
}>;
```

### getMemberPreferences

```typescript
/** A missing saved preference resolves to the deployment default appearance. */
getMemberPreferences(options?: RequestOptions): Promise<{
    data: MemberPreferences;
}>;
```

### updateMemberPreferences

```typescript
/** Saves the current member's preference in backend storage. */
updateMemberPreferences(input: MemberPreferences, options?: RequestOptions): Promise<{
    data: MemberPreferences;
}>;
```

### listProviderMembers

```typescript
/** Platform-only membership history, including inactive and revoked members. */
listProviderMembers(providerId: string, options?: RequestOptions): Promise<{
    data: ProviderMember[];
}>;
```

### listSupplierMembers

```typescript
listSupplierMembers(supplierId: string, options?: RequestOptions): Promise<{
    data: SupplierMember[];
}>;
```

### setProviderMember

```typescript
/** Grant/change/revoke a membership; Provider roles do not grant platform configuration authority. */
setProviderMember(providerId: string, operatorId: string, input: ProviderMemberUpdate, options?: RequestOptions): Promise<{
    data: {
        active: boolean;
    };
}>;
```

### setSupplierMember

```typescript
setSupplierMember(supplierId: string, operatorId: string, input: SupplierMemberUpdate, options?: RequestOptions): Promise<{
    data: {
        active: boolean;
    };
}>;
```

### listProviderBusinesses

```typescript
/** Platform directory; configuration counts include retained disabled configurations. */
listProviderBusinesses(options?: RequestOptions): Promise<{
    data: ProviderBusiness[];
}>;
```

### listSupplierBusinesses

```typescript
listSupplierBusinesses(options?: RequestOptions): Promise<{
    data: SupplierBusiness[];
}>;
```

### createProviderBusiness

```typescript
/** Create a business identity; this does not qualify supply or publish an offer. */
createProviderBusiness(input: string | ProviderBusinessCreate, options?: RequestOptions): Promise<{
    data: {
        id: string;
        slug: string;
    };
}>;
```

### createSupplierBusiness

```typescript
createSupplierBusiness(input: string | ProviderBusinessCreate, options?: RequestOptions): Promise<{
    data: {
        id: string;
        slug: string;
    };
}>;
```

### deleteProviderBusiness

```typescript
/** Only an unconfigured Provider can be removed; dependent configurations/offers/memberships return 409. */
deleteProviderBusiness(providerId: string, options?: RequestOptions): Promise<{
    data: {
        deleted: true;
    };
}>;
```

### deleteSupplierBusiness

```typescript
deleteSupplierBusiness(supplierId: string, options?: RequestOptions): Promise<{
    data: {
        deleted: true;
    };
}>;
```

### getProviderProfile

```typescript
/** Platform administration only; metadata contains no credentials or procurement prices. */
getProviderProfile(providerId: string, options?: RequestOptions): Promise<{
    data: ProviderProfile;
}>;
```

### listProviderPresets

```typescript
/** Platform-only Provider integration default, independent of inference formats. */
/** Supported service implementations, separate from wire formats and saved connections. */
listProviderPresets(options?: RequestOptions): Promise<{
    data: ProviderServiceDescriptor[];
}>;
```

### getProviderPriceSource

```typescript
getProviderPriceSource(providerId: string, options?: RequestOptions): Promise<ProviderPriceSource>;
```

### updateProviderPriceSource

```typescript
updateProviderPriceSource(providerId: string, change: ProviderPriceChange, options?: RequestOptions): Promise<ProviderPriceSource>;
```

### discoverProviderPricing

```typescript
/** Advertised evidence only. Partial ratios are not a monetary quote or customer tariff. */
discoverProviderPricing(providerId: string, options?: RequestOptions): Promise<{
    data: ProviderPriceEvidence;
    integration: ProviderIntegration;
}>;
```

### discoverProviderMetadata

```typescript
discoverProviderMetadata(providerId: string, credentialId: string, options?: RequestOptions): Promise<{
    data: ProviderCatalogModel[];
    discovery: ProviderDiscovery;
    pricing?: ProviderPriceEvidence | null;
}>;
```

### captureProviderPriceEvidence

```typescript
/** Explicit source refresh; persist the returned revision. No automatic write retry. */
captureProviderPriceEvidence(providerId: string, options?: RequestOptions): Promise<{
    data: ProviderPriceVersion;
}>;
```

### listProviderPriceHistory

```typescript
listProviderPriceHistory(providerId: string, query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: Array<{
        revision: string;
        adapter: string;
        status: string;
        source: string;
        captured_at_ms: number;
    }>;
    next_after: string | null;
}>;
```

### getProviderPriceEvidence

```typescript
getProviderPriceEvidence(providerId: string, revision: string, options?: RequestOptions): Promise<{
    data: ProviderPriceVersion;
}>;
```

### estimateProviderQuoteCost

```typescript
estimateProviderQuoteCost(providerId: string, input: {
    revision: string;
    model: string;
    quantities: Array<{
        meter: string;
        units: string;
        condition?: string;
    }>;
}, options?: RequestOptions): Promise<{
    data: ProviderCostEstimate;
    quote_revision: string;
    adapter: string;
}>;
```

### getProviderIntegration

```typescript
getProviderIntegration(providerId: string, options?: RequestOptions): Promise<{
    data: ProviderIntegration;
}>;
```

### getCustomerUnitConfiguration

```typescript
/** Platform-only configuration. Does not enable Credits or change existing balances. */
getCustomerUnitConfiguration(options?: RequestOptions): Promise<{
    data: CustomerUnitConfiguration;
}>;
```

### getCustomerUnitModePreview

```typescript
getCustomerUnitModePreview(target: 'currency' | 'credits', options?: RequestOptions): Promise<{
    data: CustomerUnitModePreview;
}>;
```

### prepareCustomerUnitMode

```typescript
prepareCustomerUnitMode(input: CustomerUnitModePreviewInput, options?: RequestOptions): Promise<{
    data: CustomerUnitSavedModePreview;
}>;
```

### getSavedCustomerUnitModePreview

```typescript
getSavedCustomerUnitModePreview(previewId: string, options?: RequestOptions): Promise<{
    data: CustomerUnitSavedModePreview;
}>;
```

### publishCustomerUnitMode

```typescript
publishCustomerUnitMode(input: {
    preview_id: string;
    expected_revision: string;
    idempotency_key: string;
}, options?: RequestOptions): Promise<{
    data: CustomerUnitModePublication;
}>;
```

### getCustomerUnitBalance

```typescript
getCustomerUnitBalance(organizationId: string, options?: RequestOptions): Promise<{
    data: CustomerUnitBalance;
}>;
```

### refundCustomerUnitCharge

```typescript
refundCustomerUnitCharge(organizationId: string, attemptId: string, input: CustomerUnitRefundInput, options?: RequestOptions): Promise<{
    data: CustomerUnitRefund;
}>;
```

### previewCustomerUnitPurchaseReversal

```typescript
previewCustomerUnitPurchaseReversal(organizationId: string, orderId: string, query?: {
    creditAtoms?: string;
}, options?: RequestOptions): Promise<{
    data: CustomerUnitPurchaseReversalPreview;
}>;
```

### reverseCustomerUnitPurchase

```typescript
reverseCustomerUnitPurchase(organizationId: string, orderId: string, input: CustomerUnitRefundInput, options?: RequestOptions): Promise<{
    data: CustomerUnitPurchaseReversal;
}>;
```

### recordCustomerUnitPurchaseRefundReceipt

```typescript
recordCustomerUnitPurchaseRefundReceipt(organizationId: string, orderId: string, reversalId: string, input: CustomerUnitPurchaseRefundReceiptInput, options?: RequestOptions): Promise<{
    data: CustomerUnitPurchaseReversal;
}>;
```

### unfreezeFailedCustomerUnitPurchaseRefund

```typescript
unfreezeFailedCustomerUnitPurchaseRefund(organizationId: string, orderId: string, reversalId: string, input: UnfreezeFailedPurchaseRefundInput, options?: RequestOptions): Promise<{
    data: CustomerUnitPurchaseReversal;
}>;
```

### getCustomerUnitTextTariff

```typescript
getCustomerUnitTextTariff(model: string, options?: RequestOptions): Promise<{
    data: CustomerUnitTextTariff;
}>;
```

### publishCustomerUnitTextTariff

```typescript
publishCustomerUnitTextTariff(input: CustomerUnitTextTariffInput, options?: RequestOptions): Promise<{
    data: CustomerUnitTextTariff;
}>;
```

### listCustomerUnitMediaTariffs

```typescript
listCustomerUnitMediaTariffs(model?: string, options?: RequestOptions): Promise<{
    data: CustomerUnitMediaTariff[];
}>;
```

### publishCustomerUnitMediaTariff

```typescript
publishCustomerUnitMediaTariff(input: CustomerUnitMediaTariffInput, options?: RequestOptions): Promise<{
    data: CustomerUnitMediaTariff;
}>;
```

### issueCustomerUnitGrant

```typescript
issueCustomerUnitGrant(organizationId: string, input: CustomerUnitGrantInput, options?: RequestOptions): Promise<{
    data: CustomerUnitGrant;
}>;
```

### prepareCustomerUnitQuote

```typescript
/** Platform-only exact purchase preview. Retried intent retains its original expiry. */
prepareCustomerUnitQuote(organizationId: string, input: CustomerUnitQuoteInput, options?: RequestOptions): Promise<{
    data: CustomerUnitQuote;
}>;
```

### getCustomerUnitQuote

```typescript
getCustomerUnitQuote(organizationId: string, quoteId: string, options?: RequestOptions): Promise<{
    data: CustomerUnitQuote;
}>;
```

### publishCustomerUnitDefinition

```typescript
publishCustomerUnitDefinition(input: CustomerUnitDefinitionInput, options?: RequestOptions): Promise<{
    data: CustomerUnitDefinition;
}>;
```

### publishCustomerUnitPurchaseRule

```typescript
publishCustomerUnitPurchaseRule(input: CustomerUnitPurchaseRuleInput, options?: RequestOptions): Promise<{
    data: CustomerUnitPurchaseRule;
}>;
```

### setProviderIntegration

```typescript
setProviderIntegration(providerId: string, input: {
    integration_type: ProviderIntegrationType;
    expected_revision: number;
}, options?: RequestOptions): Promise<{
    data: ProviderIntegration;
}>;
```

### getConnectionIntegration

```typescript
/** Null selection inherits the owning Provider default; no default means unspecified Custom. */
getConnectionIntegration(connectionId: string, options?: RequestOptions): Promise<{
    data: ProviderIntegration;
}>;
```

### setConnectionIntegration

```typescript
setConnectionIntegration(connectionId: string, input: {
    integration_type: ProviderIntegrationType | null;
    expected_revision: number;
}, options?: RequestOptions): Promise<{
    data: ProviderIntegration;
}>;
```

### getSupplierProfile

```typescript
getSupplierProfile(supplierId: string, options?: RequestOptions): Promise<{
    data: SupplierProfile;
}>;
```

### updateProviderProfile

```typescript
/** Empty strings clear optional metadata; omission/null preserves it. Retain the last read revision. */
updateProviderProfile(providerId: string, input: ProviderProfileUpdate, options?: RequestOptions): Promise<{
    data: ProviderProfile;
}>;
```

### updateSupplierProfile

```typescript
updateSupplierProfile(supplierId: string, input: SupplierProfileUpdate, options?: RequestOptions): Promise<{
    data: SupplierProfile;
}>;
```

### getRoutingRegistryStatus

```typescript
/** Read the current publication for diagnostics or an explicit static replacement. */
getRoutingRegistryStatus(options?: RequestOptions): Promise<{
    data: RoutingRegistryStatus;
}>;
```

### listWorkspacesPage

```typescript
/** A bounded directory page. Keep credentials fixed while following next_cursor. */
listWorkspacesPage(page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: Workspace[];
    next_cursor: string | null;
}>;
```

### listWorkspaces

```typescript
/** Traverse the complete authorized directory; errors never return a partial result. */
listWorkspaces(options?: RequestOptions): Promise<{
    data: Workspace[];
}>;
```

### iterateWorkspaces

```typescript
/** Iterate the live directory. Errors propagate; stale cursors are never silently restarted. */
iterateWorkspaces(query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): AsyncGenerator<Workspace>;
```

### listCompaniesPage

```typescript
/** Read a scoped page; a missing or foreign cursor returns 409. */
listCompaniesPage(page?: CompanyPageOptions, options?: RequestOptions): Promise<CompanyPage>;
```

### listCompanies

```typescript
/** Traverse every authorized page; never return partial results after an error. */
listCompanies(options?: RequestOptions): Promise<{
    data: CompanyMetadata[];
}>;
```

### createCompany

```typescript
/** Atomic company/account creation; retain idempotencyKey on uncertain responses. */
createCompany(input: CompanyCreationInput, options?: CompanyCreateOptions): Promise<CreatedCompany>;
```

### onboardPlatformCustomer

```typescript
/** Atomically onboard a customer account, Default workspace, optional owner sign-in or one-time self-set-password setup link, and optional trial credit in one transaction. */
onboardPlatformCustomer(input: PlatformCustomerOnboardingInput, options?: CompanyCreateOptions): Promise<{
    data: OnboardedPlatformCustomer;
}>;
```

### checkCustomerEmailAvailability

```typescript
/** Pre-check whether an owner email is available before submitting customer onboarding. */
checkCustomerEmailAvailability(email: string, options?: RequestOptions): Promise<{
    data: {
        email: string;
        available: boolean;
    };
}>;
```

### setPlatformCustomerStatus

```typescript
/** Suspend or reactivate a customer organization while preserving financial history and in-flight settlements. */
setPlatformCustomerStatus(customer: string, input: {
    active: boolean;
    reason?: string | null;
}, options?: RequestOptions): Promise<{
    data: PlatformCustomerStatusResult;
}>;
```

### getPlatformOverview

```typescript
/** Read Platform Admin overview snapshot (deduplicated today's requests, recent evidence, pending decisions). */
getPlatformOverview(query?: {
    timezone?: string;
}, options?: RequestOptions): Promise<{
    data: Record<string, unknown>;
}>;
```

### listAdminRequests

```typescript
/** List deduplicated customer requests across all workspaces as Platform Administrator (no message content or raw UUIDs). */
listAdminRequests(query?: {
    workspace?: string;
    customer?: string;
    outcome?: string;
    model?: string;
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    summary: Record<string, unknown>;
    workspaces: Array<Record<string, unknown>>;
    data: Array<Record<string, unknown>>;
    next_before: string | null;
}>;
```

### getAdminRequestEvidence

```typescript
/** Read routing, token, customer billing, and provider payable evidence by public run reference (e.g. run-1). */
getAdminRequestEvidence(reference: string, options?: RequestOptions): Promise<{
    data: Record<string, unknown>;
}>;
```

### adminListWorkspaceSpendingLimits

```typescript
/** Read a customer workspace's spending limits as Platform Administrator without workspace membership impersonation. */
adminListWorkspaceSpendingLimits(workspaceId: string, options?: RequestOptions & {
    timezone?: string;
}): Promise<{
    data: WorkspaceSpendingAccount[];
}>;
```

### adminSetWorkspaceSpendingLimit

```typescript
/** Set a customer workspace's cumulative and/or monthly spending limit as Platform Administrator guarded by expected_revision. */
adminSetWorkspaceSpendingLimit(workspaceId: string, currency: string, input: {
    limit_nanos?: string;
    monthly_limit_nanos?: string;
    monthly_timezone?: string;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### setWorkspaceStatus

```typescript
/** Suspend or reactivate an individual workspace independently without affecting sibling workspaces. */
setWorkspaceStatus(workspace: string, input: {
    active: boolean;
    reason?: string | null;
}, options?: RequestOptions): Promise<{
    data: WorkspaceStatusResult;
}>;
```

### renameCompany

```typescript
/** Rename an organization while preserving its immutable slug and UUID. */
renameCompany(organizationId: string, name: string, options?: RequestOptions): Promise<CompanyMetadata>;
```

### switchSessionOrganization

```typescript
/** Switch the active organization for the current authenticated member session by UUID or slug. */
switchSessionOrganization(organization: string, options?: RequestOptions): Promise<{
    data: unknown;
}>;
```

### claimSessionMembership

```typescript
/** Link an issued member access token to the signed-in account and switch to that organization. */
claimSessionMembership(token: string, options?: RequestOptions): Promise<{
    data: unknown;
}>;
```

### getPlatformCurrency

```typescript
/** Read the installation-wide currency; null means setup is incomplete. */
getPlatformCurrency(options?: RequestOptions): Promise<{
    data: {
        currency: string | null;
    };
}>;
```

### configurePlatformCurrency

```typescript
configurePlatformCurrency(currency: string, options?: RequestOptions): Promise<{
    data: {
        currency: string;
    };
}>;
```

### createWorkspace

```typescript
/** Use options.idempotencyKey for safe replay and pass organizationId for an existing company. */
createWorkspace(input: WorkspaceInput, options?: WorkspaceCreateOptions): Promise<Workspace>;
```

### renameWorkspaceById

```typescript
/** Renaming preserves the backend-assigned routing reference. */
/** Workspace-id alias; the legacy company/workspace method remains available. */
renameWorkspaceById(workspaceId: string, name: string, options?: RequestOptions): Promise<{
    id: string;
    name: string;
}>;
```

### deleteWorkspaceById

```typescript
/** Deletes only an empty workspace under the existing company-owner restrictions. */
deleteWorkspaceById(workspaceId: string, options?: RequestOptions): Promise<void>;
```

### renameWorkspace

```typescript
/** Accept workspace IDs for current callers and scoped legacy references for compatibility. */
renameWorkspace(scope: TenantScope | string, name: string, options?: RequestOptions): Promise<{
    id: string;
    name: string;
}>;
```

### deleteWorkspace

```typescript
/** Only eligible empty workspaces may be deleted; existing business data is protected. */
deleteWorkspace(scope: TenantScope | string, options?: RequestOptions): Promise<void>;
```

### resolveWorkspaceRoute

```typescript
/** Exact persisted workspace UUID or slug lookup; missing and out-of-scope workspaces both return 404. */
resolveWorkspaceRoute(routeSlug: string, options?: RequestOptions): Promise<WorkspaceRoute>;
```

### getCredits

```typescript
/** Read customer-facing balance summary for the active or selected organization. */
getCredits(organizationId?: string, options?: RequestOptions): Promise<{
    data: CustomerBalance[];
}>;
```

### listProviderMemberships

```typescript
/** Complete active Provider grants for the signed-in operator; installation sessions return an empty list. */
listProviderMemberships(options?: RequestOptions): Promise<{
    data: ProviderMembership[];
}>;
```

### listSupplierMemberships

```typescript
listSupplierMemberships(options?: RequestOptions): Promise<{
    data: SupplierMembership[];
}>;
```

### getFinancialRecoveryDiagnostics

```typescript
/** Platform-only committed recovery progress; null fields mean no recorded worker step. */
getFinancialRecoveryDiagnostics(options?: RequestOptions): Promise<FinancialRecoveryDiagnostics>;
```

### listPaymentIntegrations

```typescript
/** Platform administrator inventory; does not imply merchant activation or enabled checkout. */
listPaymentIntegrations(options?: RequestOptions): Promise<{
    data: PaymentIntegration[];
}>;
```

### getPlatformEPayConfiguration

```typescript
/** Platform administrator read. Public display settings also exist at GET /api/v1/public/branding. */
getPlatformEPayConfiguration(options?: RequestOptions): Promise<{
    data: EPayConfiguration;
}>;
```

### savePlatformEPayConfiguration

```typescript
/** Revision checked; no implicit retry or merchant activation claim. */
savePlatformEPayConfiguration(input: EPayConfigurationInput, options?: RequestOptions): Promise<{
    data: EPayConfiguration;
}>;
```

### getBankPaymentDetails

```typescript
/** Platform administrator read of offline bank transfer details. */
getBankPaymentDetails(options?: RequestOptions): Promise<{
    data: PlatformBankPaymentDetailsState;
}>;
```

### saveBankPaymentDetails

```typescript
/** Revision-checked update or clearing (details: null) of offline bank transfer details. */
saveBankPaymentDetails(input: PlatformBankPaymentDetailsInput, options?: RequestOptions): Promise<{
    data: PlatformBankPaymentDetailsState;
}>;
```

### getCustomerBankPaymentDetails

```typescript
/** Read customer-facing bank transfer instructions and per-organization payment memo. */
getCustomerBankPaymentDetails(organizationId: string, options?: RequestOptions): Promise<{
    data: CustomerBankPaymentDetails | null;
}>;
```

### listPlatformAuditEvents

```typescript
/** Platform-only durable operation metadata. Reads never modify configuration. */
listPlatformAuditEvents(query?: PlatformAuditQuery, options?: RequestOptions): Promise<PlatformAuditPage>;
```

### sessions

```typescript
/** Saved Chat/Video timelines. Category is always explicit on the wire; never dispatches inference. */
sessions(workspace: string): {
    list(query?: import("./generations-sessions.js").GenerationsSessionPageOptions, options?: RequestOptions): Promise<import("./generations-sessions.js").VideoGenerationsSessionPage>;
    listChat(query?: import("./generations-sessions.js").GenerationsSessionPageOptions, options?: RequestOptions): Promise<import("./generations-sessions.js").ChatGenerationsSessionPage>;
    iterate(query?: import("./generations-sessions.js").GenerationsSessionPageOptions, options?: RequestOptions): AsyncGenerator<import("./generations-sessions.js").VideoGenerationsSessionSummary>;
    iterateChat(query?: import("./generations-sessions.js").GenerationsSessionPageOptions, options?: RequestOptions): AsyncGenerator<import("./generations-sessions.js").ChatGenerationsSessionSummary>;
    retrieveChat(session: string, options?: RequestOptions): Promise<{
        data: import("./generations-sessions.js").ChatGenerationsSession;
    }>;
    retrieve(session: string, options?: RequestOptions): Promise<{
        data: import("./generations-sessions.js").VideoGenerationsSession;
    }>;
    create(session: string, input: {
        title: string;
    }, options?: RequestOptions): Promise<{
        data: import("./generations-sessions.js").VideoGenerationsSession;
    }>;
    update(session: string, input: {
        expected_revision: string;
        title: string;
        archived: boolean;
    }, options?: RequestOptions): Promise<{
        data: import("./generations-sessions.js").VideoGenerationsSession;
    }>;
    appendTurn(session: string, turn: string, input: {
        expected_revision: string;
        instruction: import("./generations-sessions.js").GenerationsInstruction;
    }, options?: RequestOptions): Promise<{
        data: import("./generations-sessions.js").VideoGenerationsSession;
    }>;
    attachTask(session: string, turn: string, input: {
        expected_revision: string;
        task_id: string;
    }, options?: RequestOptions): Promise<{
        data: import("./generations-sessions.js").VideoGenerationsSession;
    }>;
    bindIntent(session: string, turn: string, input: {
        expected_revision: string;
        intent_id: string;
    }, options?: RequestOptions): Promise<{
        data: import("./generations-sessions.js").VideoGenerationsSession;
    }>;
    deleteInstruction(session: string, turn: string, expectedRevision: string, options?: RequestOptions): Promise<{
        data: import("./generations-sessions.js").VideoGenerationsSession;
    }>;
};
```

### generations

```typescript
/** Compatibility facade for saved timelines, tasks and artifacts. Prefer sessions(workspace) for timelines. */
generations(scope: TenantScope | WorkspaceScope): {
    sessions: {
        list(query?: import("./generations-sessions.js").GenerationsSessionPageOptions, options?: RequestOptions): Promise<import("./generations-sessions.js").VideoGenerationsSessionPage>;
        listChat(query?: import("./generations-sessions.js").GenerationsSessionPageOptions, options?: RequestOptions): Promise<import("./generations-sessions.js").ChatGenerationsSessionPage>;
        iterate(query?: import("./generations-sessions.js").GenerationsSessionPageOptions, options?: RequestOptions): AsyncGenerator<import("./generations-sessions.js").VideoGenerationsSessionSummary>;
        iterateChat(query?: import("./generations-sessions.js").GenerationsSessionPageOptions, options?: RequestOptions): AsyncGenerator<import("./generations-sessions.js").ChatGenerationsSessionSummary>;
        retrieveChat(session: string, options?: RequestOptions): Promise<{
            data: import("./generations-sessions.js").ChatGenerationsSession;
        }>;
        retrieve(session: string, options?: RequestOptions): Promise<{
            data: import("./generations-sessions.js").VideoGenerationsSession;
        }>;
        create(session: string, input: {
            title: string;
        }, options?: RequestOptions): Promise<{
            data: import("./generations-sessions.js").VideoGenerationsSession;
        }>;
        update(session: string, input: {
            expected_revision: string;
            title: string;
            archived: boolean;
        }, options?: RequestOptions): Promise<{
            data: import("./generations-sessions.js").VideoGenerationsSession;
        }>;
        appendTurn(session: string, turn: string, input: {
            expected_revision: string;
            instruction: import("./generations-sessions.js").GenerationsInstruction;
        }, options?: RequestOptions): Promise<{
            data: import("./generations-sessions.js").VideoGenerationsSession;
        }>;
        attachTask(session: string, turn: string, input: {
            expected_revision: string;
            task_id: string;
        }, options?: RequestOptions): Promise<{
            data: import("./generations-sessions.js").VideoGenerationsSession;
        }>;
        bindIntent(session: string, turn: string, input: {
            expected_revision: string;
            intent_id: string;
        }, options?: RequestOptions): Promise<{
            data: import("./generations-sessions.js").VideoGenerationsSession;
        }>;
        deleteInstruction(session: string, turn: string, expectedRevision: string, options?: RequestOptions): Promise<{
            data: import("./generations-sessions.js").VideoGenerationsSession;
        }>;
    };
    tasks: {
        list: (query?: GenerationInventoryQuery, options?: RequestOptions) => Promise<import("./generations-inventory.js").GenerationInventoryPage<import("./generations-inventory.js").GenerationTask>>;
        retrieve: (task: string, options?: RequestOptions) => Promise<{
            data: import("./generations-inventory.js").GenerationTask;
        }>;
        refresh: (task: string, options?: RequestOptions) => Promise<VideoJobState>;
        refreshResult(task: string, kind: GenerationArtifactKind, options?: RequestOptions): Promise<Response>;
        diagnostics: (task: string, options?: RequestOptions) => Promise<import("./generation-task-diagnostics.js").GenerationTaskDiagnostics>;
    };
    artifacts: {
        list: (query?: GenerationInventoryQuery, options?: RequestOptions) => Promise<import("./generations-inventory.js").GenerationInventoryPage<import("./generations-inventory.js").GenerationArtifact>>;
        retrieve: (task: string, kind: GenerationArtifactKind, options?: RequestOptions) => Promise<{
            data: import("./generations-inventory.js").GenerationArtifact;
        }>;
        content: (task: string, kind: GenerationArtifactKind, options?: RequestOptions) => Promise<Response>;
        captureStatus(task: string, kind: GenerationArtifactKind, options?: RequestOptions): Promise<{
            data: import("./generation-artifact-capture.js").GenerationArtifactCapture;
        }>;
        capture(task: string, kind: GenerationArtifactKind, input: GenerationArtifactCaptureInput, options?: RequestOptions): Promise<{
            data: import("./generation-artifact-capture.js").GenerationArtifactCapture;
        }>;
    };
};
```

### getServicePolicies

```typescript
/** Platform only. A private draft may be newer than the published revision. */
getServicePolicies(options?: RequestOptions): Promise<ServicePolicyConfiguration>;
```

### saveServicePolicies

```typescript
/** Publishing confirms this edition and the operator details for public display. */
saveServicePolicies(current: Pick<ServicePolicyConfiguration['data'], 'revision' | 'edition'>, settings: ServicePolicySettings, action: ServicePolicyAction, options?: RequestOptions): Promise<ServicePolicyConfiguration>;
```

### getBranding

```typescript
getBranding(options?: RequestOptions): Promise<BrandingConfiguration>;
```

### getRegistrationPolicy

```typescript
/** Read Limited Preview registration policy (platform administration). */
getRegistrationPolicy(options?: RequestOptions): Promise<{
    data: PlatformRegistrationPolicy;
}>;
```

### saveRegistrationPolicy

```typescript
/** Switch registration policy between disabled, Limited Preview approval, and open self-serve (platform administration). */
saveRegistrationPolicy(input: {
    mode: import('./auth.js').RegistrationMode;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: PlatformRegistrationPolicy;
}>;
```

### listRegistrations

```typescript
/** List Limited Preview registration requests (platform administration). */
listRegistrations(query?: PlatformRegistrationQuery, options?: RequestOptions): Promise<PlatformRegistrationQueuePage>;
```

### approveRegistration

```typescript
/** Atomically approve a pending Limited Preview registration and provision workspace owner access. */
approveRegistration(registrationId: string, input: {
    expected_revision: string;
    organization_name?: string;
    workspace_name?: string;
    note?: string;
}, options?: RequestOptions): Promise<{
    data: RegistrationRequestRecord;
    notification_sent?: boolean;
}>;
```

### rejectRegistration

```typescript
/** Reject a pending Limited Preview registration without provisioning an account. A non-empty note explaining the rejection reason is required. */
rejectRegistration(registrationId: string, input: {
    expected_revision: string;
    note: string;
}, options?: RequestOptions): Promise<{
    data: RegistrationRequestRecord;
    notification_sent?: boolean;
}>;
```

### saveBranding

```typescript
/** Revision-checked save. Empty palettes inherit Niu theme defaults. */
saveBranding(expectedRevision: string, settings: BrandingSettings, options?: RequestOptions): Promise<BrandingConfiguration>;
```

### listVideoIntents

```typescript
/** Actor-owned metadata only; retained request content requires retrieve permission. */
listVideoIntents(scope: TenantScope | WorkspaceScope, query?: VideoJobHistoryQuery, options?: RequestOptions): Promise<VideoIntentIndex>;
```

### saveVideoIntent

```typescript
/** Persist an immutable request under a fresh client UUID. Does not generate or reserve funds. */
saveVideoIntent(scope: TenantScope | WorkspaceScope, intentId: string, keyId: string, request: VideoIntentRequest, options?: RequestOptions): Promise<{
    data: VideoSubmissionIntent;
}>;
```

### getVideoIntent

```typescript
/** Actor-owned historical read independent of inference key expiry/revocation.
 * Returned key IDs are context only; submission still checks current authority. */
getVideoIntent(scope: TenantScope | WorkspaceScope, intentId: string, options?: RequestOptions): Promise<{
    data: VideoSubmissionIntent;
}>;
```

### submitVideoIntent

```typescript
/** Explicit submission or replay. Never replace an uncertain submission with a fresh intent. */
submitVideoIntent(scope: TenantScope | WorkspaceScope, intentId: string, expectedRevision: number, options?: RequestOptions): Promise<VideoJobState>;
```

### deleteVideoIntent

```typescript
/** Erase retained input; does not cancel generation, delete the job, or refund charges. */
deleteVideoIntent(scope: TenantScope | WorkspaceScope, intentId: string, expectedRevision: number, options?: RequestOptions): Promise<VideoIntentDeletion>;
```

### cancelPreparedMediaOperation

```typescript
/** Cancel a prepared native-material operation with current workspace Write access.
 * Independent of inference-key expiry or revocation; never dispatches or cancels
 * an operation whose upstream outcome is unknown.
 */
cancelPreparedMediaOperation(scope: TenantScope, operationId: string, model: string, options?: RequestOptions): Promise<{
    data: {
        status: 'not_sent';
    };
}>;
```

### mediaOperationModels

```typescript
/** Read saved native operations with current workspace Read access.
 * The original key may be expired or revoked. An optional saved group pins
 * its account binding; omitting it reads all saved accounts for this key/model.
 * This helper never dispatches, refreshes upstream state or restores key grants.
 */
mediaOperationModels(scope: TenantScope, keyId: string, query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: string[];
    next_cursor: string | null;
}>;
```

### mediaOperationHistory

```typescript
/** Read exact saved key/model history without restoring inference authority. */
mediaOperationHistory(scope: TenantScope, context: MediaOperationHistoryContext): {
    list: (query?: MediaOperationHistoryQuery, options?: RequestOptions) => Promise<MediaAssetPage<MediaAssetOperation>>;
    retrieve: (operationId: string, options?: RequestOptions) => Promise<{
        data: MediaAssetOperation;
    }>;
    retrieveByIdempotency: (idempotencyKey: string, options?: RequestOptions) => Promise<{
        data: MediaAssetOperation;
    }>;
};
```

### dashboardMedia

```typescript
/** Session-authenticated media with an explicit current key/account context. */
dashboardMedia(scope: TenantScope, keyId: string): {
    capabilities: (model?: string, options?: RequestOptions) => Promise<import("./provider-capabilities.js").NativeProviderCapabilities>;
    verification: {
        create: (input: import("./media-verification.js").MediaVerificationInput, options?: import("./media-assets.js").MediaAssetMutationOptions) => Promise<{
            data: import("./media-verification.js").MediaVerificationSession;
        }>;
        list: (input: {
            model: string;
            after?: string;
            limit?: number;
        }, options?: RequestOptions) => Promise<{
            data: import("./media-verification.js").MediaVerificationSession[];
            next_cursor: string | null;
        }>;
        retrieve: (id: string, model: string, options?: RequestOptions) => Promise<{
            data: import("./media-verification.js").MediaVerificationSession;
        }>;
        link: (id: string, model: string, options?: RequestOptions) => Promise<import("./media-verification.js").MediaVerificationLink>;
        refresh: (id: string, model: string, options?: RequestOptions) => Promise<{
            data: import("./media-verification.js").MediaVerificationSession;
        }>;
    };
    groups: {
        list: (input: {
            model: string;
            after?: string;
            limit?: number;
        }, options?: RequestOptions) => Promise<MediaAssetPage<import("./media-assets.js").MediaAssetGroup>>;
        create: (input: {
            model: string;
            name: string;
            description?: string;
        }, options?: import("./media-assets.js").MediaAssetMutationOptions) => Promise<import("./media-assets.js").MediaAssetMutation>;
        retrieve: (id: string, model: string, options?: RequestOptions) => Promise<{
            data: import("./media-assets.js").MediaAssetGroup;
        }>;
        update: (id: string, input: {
            model: string;
            name?: string;
            description?: string;
            expected_revision?: string;
        }, options?: import("./media-assets.js").MediaAssetMutationOptions) => Promise<import("./media-assets.js").MediaAssetMutation>;
        delete: (id: string, input: {
            model: string;
            expected_revision?: string;
        }, options?: import("./media-assets.js").MediaAssetMutationOptions) => Promise<import("./media-assets.js").MediaAssetMutation>;
        refresh: (id: string, model: string, options?: RequestOptions) => Promise<{
            data: import("./media-assets.js").MediaAssetGroup;
        }>;
    };
    assets: {
        list: (input: {
            model: string;
            after?: string;
            limit?: number;
        } & {
            group_id?: string;
        }, options?: RequestOptions) => Promise<MediaAssetPage<import("./media-assets.js").MediaAsset>>;
        create: (input: import("./media-assets.js").MediaAssetCreateInput, options?: import("./media-assets.js").MediaAssetMutationOptions) => Promise<import("./media-assets.js").MediaAssetMutation>;
        retrieve: (id: string, model: string, options?: RequestOptions) => Promise<{
            data: import("./media-assets.js").MediaAsset;
        }>;
        update: (id: string, input: {
            model: string;
            name: string;
            expected_revision?: string;
        }, options?: import("./media-assets.js").MediaAssetMutationOptions) => Promise<import("./media-assets.js").MediaAssetMutation>;
        delete: (id: string, input: {
            model: string;
            expected_revision?: string;
        }, options?: import("./media-assets.js").MediaAssetMutationOptions) => Promise<import("./media-assets.js").MediaAssetMutation>;
        refresh: (id: string, model: string, options?: RequestOptions) => Promise<{
            data: import("./media-assets.js").MediaAsset;
        }>;
    };
    operations: {
        prepare: (input: import("./media-assets.js").MediaAssetOperationInput, options: import("./media-assets.js").MediaAssetPreparationOptions) => Promise<import("./media-assets.js").MediaAssetMutation>;
        dispatch: (id: string, input: import("./media-assets.js").MediaAssetOperationInput, options: import("./media-assets.js").MediaAssetPreparationOptions) => Promise<import("./media-assets.js").MediaAssetMutation>;
        cancel: (id: string, model: string, options?: RequestOptions) => Promise<{
            data: MediaAssetOperation;
        }>;
        list: (input: {
            model: string;
            after?: string;
            limit?: number;
        }, options?: RequestOptions) => Promise<MediaAssetPage<MediaAssetOperation>>;
        retrieveByIdempotency: (idempotencyKey: string, model: string, options?: RequestOptions) => Promise<{
            data: MediaAssetOperation;
        }>;
        retrieve: (id: string, model: string, options?: RequestOptions) => Promise<{
            data: MediaAssetOperation;
        }>;
    };
};
```

### listDashboardVideoJobs

```typescript
/** Uses the member session and current key grants via X-Niu-Key-Id; never requires the key secret. */
listDashboardVideoJobs(scope: TenantScope, keyId: string, query?: VideoJobHistoryQuery, options?: RequestOptions): Promise<VideoJobHistory>;
```

### listDashboardVideoModels

```typescript
listDashboardVideoModels(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<VideoModelList>;
```

### estimateDashboardVideo

```typescript
estimateDashboardVideo(scope: TenantScope, keyId: string, input: VideoCreateRequest, options?: RequestOptions): Promise<VideoEstimate>;
```

### createDashboardVideoJob

```typescript
createDashboardVideoJob(scope: TenantScope, keyId: string, input: VideoCreateRequest, options?: VideoCreateOptions): Promise<VideoJobState>;
```

### getDashboardVideoJob

```typescript
getDashboardVideoJob(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<VideoJobState>;
```

### getDashboardVideoBilling

```typescript
getDashboardVideoBilling(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<VideoJobBilling>;
```

### getDashboardVideoObservations

```typescript
/** Saved safe query receipts; no polling or financial mutation. */
getDashboardVideoObservations(scope: TenantScope, keyId: string, jobId: string, query?: VideoQueryObservationQuery, options?: RequestOptions): Promise<VideoQueryObservationPage>;
```

### getDashboardVideoTimings

```typescript
getDashboardVideoTimings(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<VideoTransportTimings>;
```

### refreshDashboardVideoJob

```typescript
/** May query the original Provider job; never resubmits generation. */
refreshDashboardVideoJob(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<VideoJobState>;
```

### getDashboardVideoResultsStatus

```typescript
getDashboardVideoResultsStatus(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<VideoResultAvailability>;
```

### getDashboardVideoResult

```typescript
getDashboardVideoResult(scope: TenantScope, keyId: string, jobId: string, kind: 'video' | 'last_frame', options?: RequestOptions): Promise<Response>;
```

### refreshDashboardVideoResult

```typescript
/** Query the original task and deliver its current output once; never generates. */
refreshDashboardVideoResult(scope: TenantScope, keyId: string, jobId: string, kind: 'video' | 'last_frame', options?: RequestOptions): Promise<Response>;
```

### deleteDashboardVideoResults

```typescript
deleteDashboardVideoResults(scope: TenantScope, keyId: string, jobId: string, options?: RequestOptions): Promise<{
    deleted: true;
}>;
```

### getProviderConfigurationUsage

```typescript
/** Platform-only current-configuration traffic, independent of offers and earnings.
 * Range totals are independent of model pagination; pages are live snapshots.
 */
getProviderConfigurationUsage(providerId: string, range: ProviderConfigurationUsageQuery, options?: RequestOptions): Promise<{
    data: ProviderConfigurationUsage;
}>;
```

### getSupplierConfigurationUsage

```typescript
getSupplierConfigurationUsage(supplierId: string, range: SupplierConfigurationUsageQuery, options?: RequestOptions): Promise<{
    data: SupplierConfigurationUsage;
}>;
```

### listProviderOffersPage

```typescript
/** Current own-Provider rates, with explicit alias continuation; no customer identities. */
listProviderOffersPage(providerId: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: ProviderOffer[];
    next_after: string | null;
}>;
```

### listSupplierOffersPage

```typescript
listSupplierOffersPage(supplierId: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: SupplierOffer[];
    next_after: string | null;
}>;
```

### listProviderOffers

```typescript
/** Traverse current offers; pages are not a frozen multi-request snapshot. */
listProviderOffers(providerId: string, options?: RequestOptions): Promise<ProviderOffer[]>;
```

### listSupplierOffers

```typescript
listSupplierOffers(supplierId: string, options?: RequestOptions): Promise<SupplierOffer[]>;
```

### publishProviderRates

```typescript
/** Platform-administrator publication of a new immutable rate revision and clears prior qualification. */
publishProviderRates(providerId: string, rates: ProviderRateInput, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### publishSupplierRates

```typescript
publishSupplierRates(supplierId: string, rates: SupplierRateInput, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### getProviderOfferRevision

```typescript
/** Platform administration or active membership in this Provider is required. */
getProviderOfferRevision(providerId: string, offerId: string, revisionId: string, options?: RequestOptions): Promise<{
    data: ProviderOfferRevision;
}>;
```

### getSupplierOfferRevision

```typescript
getSupplierOfferRevision(supplierId: string, offerId: string, revisionId: string, options?: RequestOptions): Promise<{
    data: SupplierOfferRevision;
}>;
```

### listProviderOfferHistory

```typescript
/** Scoped procurement history; follow next_before until has_more is false. */
listProviderOfferHistory(providerId: string, offerId: string, page?: {
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<ProviderOfferHistory>;
```

### listSupplierOfferHistory

```typescript
listSupplierOfferHistory(supplierId: string, offerId: string, page?: {
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<SupplierOfferHistory>;
```

### getProviderUsageSummary

```typescript
/** Platform-only usage and settlement summary without route qualification or request identities. */
getProviderUsageSummary(providerId: string, days?: 7 | 30 | 90, options?: RequestOptions): Promise<{
    data: {
        id: string;
        name: string;
        days: number;
        balances: Array<{
            currency: string;
            earned_nanos: string;
            unpaid_nanos: string;
            paid_nanos: string;
        }>;
        consumption: Array<{
            model_alias: string;
            currency: string;
            requests: string;
            prompt_tokens: string;
            completion_tokens: string;
            amount_nanos: string;
            unpaid_nanos: string;
        }>;
        media_consumption: Array<Record<string, unknown>>;
        settlements: Array<{
            id: string;
            currency: string;
            amount_nanos: string;
            payment_reference: string;
            created_at: string;
        }>;
    };
}>;
```

### listProviderEarnings

```typescript
/** Platform-only full earning history for settlement selection. IDs are never display labels. */
listProviderEarnings(providerId: string, page?: LedgerHistoryQuery, options?: RequestOptions): Promise<ProviderEarningPage>;
```

### listSupplierEarnings

```typescript
listSupplierEarnings(supplierId: string, page?: LedgerHistoryQuery, options?: RequestOptions): Promise<SupplierEarningPage>;
```

### previewProviderSettlement

```typescript
/** Read-only aggregate preview of the unpaid earnings a period settlement would include. */
previewProviderSettlement(providerId: string, page: {
    currency: string;
    cutoff_ms: number;
    from_ms?: number;
}, options?: RequestOptions): Promise<{
    data: ProviderSettlementPreview;
}>;
```

### previewSupplierSettlement

```typescript
previewSupplierSettlement(supplierId: string, page: {
    currency: string;
    cutoff_ms: number;
    from_ms?: number;
}, options?: RequestOptions): Promise<{
    data: ProviderSettlementPreview;
}>;
```

### recordProviderSettlement

```typescript
/** Record confirmed external payment only; preserve the supplied key/reference/selection on retry. */
recordProviderSettlement(providerId: string, input: ProviderSettlementInput, options?: RequestOptions): Promise<{
    data: {
        id: string;
    };
}>;
```

### recordSupplierSettlement

```typescript
recordSupplierSettlement(supplierId: string, input: SupplierSettlementInput, options?: RequestOptions): Promise<{
    data: {
        id: string;
    };
}>;
```

### listProviderSettlements

```typescript
/** All-time Provider payment history; keep filters fixed while following next_cursor. */
listProviderSettlements(providerId: string, page?: ProviderSettlementQuery, options?: RequestOptions): Promise<ProviderSettlementPage>;
```

### listSupplierSettlements

```typescript
listSupplierSettlements(supplierId: string, page?: SupplierSettlementQuery, options?: RequestOptions): Promise<SupplierSettlementPage>;
```

### setProviderOfferActive

```typescript
/** Requires Provider owner/admin or installation access; resuming still requires a current authorization. */
setProviderOfferActive(providerId: string, offerId: string, active: boolean, options?: RequestOptions): Promise<{
    data: {
        active: boolean;
    };
}>;
```

### authorizeProviderOffer

```typescript
/** Atomically authorize and enable the exact current offer revision. */
authorizeProviderOffer(providerId: string, offerId: string, rateRevision: string, options?: RequestOptions): Promise<{
    data: {
        active: boolean;
        authorization_id: string;
    };
}>;
```

### revokeProviderOfferAuthorization

```typescript
/** Revoke one exact authorization; a different current authorization is unaffected. */
revokeProviderOfferAuthorization(providerId: string, offerId: string, authorizationId: string, options?: RequestOptions): Promise<{
    data: {
        revoked: boolean;
    };
}>;
```

### setSupplierOfferActive

```typescript
setSupplierOfferActive(supplierId: string, offerId: string, active: boolean, options?: RequestOptions): Promise<{
    data: {
        active: boolean;
    };
}>;
```

### lookupWorkspaceKey

```typescript
/** Resolve a readable key link in one workspace. The response never contains a secret. */
lookupWorkspaceKey(scope: TenantScope | string, reference: string, options?: RequestOptions): Promise<{
    data: WorkspaceKeyDetail | null;
}>;
```

### getWorkspaceKey

```typescript
/** Retrieve one workspace API key with its unified limits and 60s usage window. */
getWorkspaceKey(scope: TenantScope | string, keyId: string, options?: RequestOptions): Promise<WorkspaceKeyDetail>;
```

### createWorkspaceKey

```typescript
/** Workspace owner/admin write access. Requires an explicit finite or null lifetime. */
createWorkspaceKey(scope: TenantScope | string, input: WorkspaceKeyCreateInput, options?: RequestOptions): Promise<IssuedWorkspaceKey & {
    key: WorkspaceKeyDetail | null;
}>;
```

### createWorkspaceKeyRequest

```typescript
/** Durable creation. Reuse requestId and identical input after an uncertain result; a replay never repeats the secret. */
createWorkspaceKeyRequest(scope: TenantScope | string, requestId: string, input: WorkspaceKeyCreateInput, options?: RequestOptions): Promise<WorkspaceKeyMutationResult>;
```

### rotateWorkspaceKeyRequest

```typescript
/** Durable rotation. A recovered result identifies the replacement but cannot recover its secret. */
rotateWorkspaceKeyRequest(scope: TenantScope | string, requestId: string, keyId: string, options?: RequestOptions): Promise<WorkspaceKeyMutationResult>;
```

### getWorkspaceKeyRequest

```typescript
/** A null observation is not proof of rollback; an in-flight request may still commit. */
getWorkspaceKeyRequest(scope: TenantScope | string, requestId: string, options?: RequestOptions): Promise<WorkspaceKeyRequestStatus>;
```

### updateWorkspaceKey

```typescript
/** Changes metadata or policy limits; preserves expiration and secret. */
updateWorkspaceKey(scope: TenantScope | string, keyId: string, input: WorkspaceKeyUpdateInput, options?: RequestOptions): Promise<WorkspaceKeyDetail>;
```

### rotateWorkspaceKey

```typescript
/** Returns the replacement secret once; preserves expiry and shared lineage limits. */
rotateWorkspaceKey(scope: TenantScope | string, keyId: string, options?: RequestOptions): Promise<IssuedWorkspaceKey & {
    key: WorkspaceKeyDetail | null;
}>;
```

### revokeWorkspaceKey

```typescript
/** Blocks new access while retaining saved metadata and request history. */
revokeWorkspaceKey(scope: TenantScope | string, keyId: string, options?: RequestOptions): Promise<void>;
```

### listWorkspaceKeys

```typescript
/** Scoped key metadata without secrets; uncertain dispatches still count as last use. */
listWorkspaceKeys(scope: TenantScope | string, options?: RequestOptions): Promise<{
    data: WorkspaceKeyDetail[];
}>;
```

### iterateWorkspaceKeys

```typescript
/** Iterate authorized key details without materializing the complete directory. */
iterateWorkspaceKeys(scope: TenantScope | string, query?: {
    after?: string;
    limit?: number;
    status?: 'active' | 'inactive';
}, options?: RequestOptions): AsyncGenerator<WorkspaceKeyDetail>;
```

### listWorkspaceKeyPage

```typescript
/** Explicit bounded page; the complete-directory method remains compatible. */
listWorkspaceKeyPage(scope: TenantScope | string, query?: {
    after?: string;
    limit?: number;
    status?: 'active' | 'inactive';
}, options?: RequestOptions): Promise<WorkspaceKeyDetailPage>;
```

### listPlatformCustomerAccounts

```typescript
/** Shared company funds require organization-wide owner/admin authorization. */
/** Platform-only named company accounts. Does not grant ordinary tenant access or create funds. */
listPlatformCustomerAccounts(page?: {
    after?: string;
    limit?: number;
    q?: string;
    kind?: 'personal' | 'organization';
    readiness?: 'ready' | 'blocked';
}, options?: RequestOptions): Promise<{
    data: PlatformCustomerAccount[];
    next_after: string | null;
    readiness_summary?: PlatformCustomerReadinessSummary;
}>;
```

### getCustomerBalance

```typescript
getCustomerBalance(organizationId: string, options?: RequestOptions): Promise<{
    data: CustomerBalance[];
}>;
```

### getRequestUsageReconciliation

```typescript
/** Workspace read access. Missing receipt returns 404; never queries upstream or changes billing. */
getRequestUsageReconciliation(scope: TenantScope, attemptId: string, options?: RequestOptions): Promise<RequestUsageReconciliation>;
```

### reconcileRequestUsage

```typescript
/** Installation write only. Records supplemental usage; financial recovery settles separately. */
reconcileRequestUsage(scope: TenantScope, attemptId: string, options?: RequestOptions): Promise<RequestUsageReconciliation>;
```

### listCustomerBalanceReservations

```typescript
/** Company-wide balance permission required. Keep currency fixed while following next_before. */
listCustomerBalanceReservations(organizationId: string, page?: CustomerBalanceReservationQuery, options?: RequestOptions): Promise<{
    data: CustomerBalanceReservation[];
    next_before: string | null;
}>;
```

### getCustomerChargeReconciliation

```typescript
/** Read-only customer charge-to-ledger comparison; does not certify payment settlement. */
getCustomerChargeReconciliation(organizationId: string, options?: RequestOptions): Promise<{
    data: CustomerChargeReconciliation[];
}>;
```

### createCustomerTopup

```typescript
/** Create/replay a supported-currency top-up; preserve the idempotency key after uncertainty. No automatic retry. */
createCustomerTopup(organizationId: string, input: CustomerTopupInput, options?: RequestOptions): Promise<{
    data: CustomerTopup;
}>;
```

### getCustomerTopup

```typescript
/** Read saved status without an upstream query or payment mutation. */
getCustomerTopup(organizationId: string, orderId: string, options?: RequestOptions): Promise<{
    data: CustomerTopup;
}>;
```

### reconcileCustomerTopup

```typescript
/** Installation-only original-merchant query recovery. May perform an upstream query;
 * never creates a checkout or automatically retries. Pending EPay query recovery is unsupported.
 * Paid/closed status replays use durable local state without an upstream call. */
reconcileCustomerTopup(organizationId: string, orderId: string, options?: RequestOptions): Promise<{
    data: CustomerTopup;
}>;
```

### getCustomerPaymentMethods

```typescript
getCustomerPaymentMethods(organizationId: string, options?: RequestOptions & {
    currency?: string;
    payment_gateway?: CustomerTopupInput['payment_gateway'];
}): Promise<{
    data: CustomerPaymentMethods;
}>;
```

### listCustomerTopups

```typescript
listCustomerTopups(organizationId: string, options?: RequestOptions & {
    before?: string;
}): Promise<{
    data: (CustomerTopup & {
        created_at: string;
    })[];
    next_cursor: string | null;
}>;
```

### recordSettledFunding

```typescript
/** Platform administration settled top-up; idempotent on (channel, payment_reference). */
recordSettledFunding(organizationId: string, input: SettledCustomerFundingInput, options?: RequestOptions): Promise<{
    data: {
        recorded: true;
    };
}>;
```

### reverseCustomerBalanceEntry

```typescript
/** Installation-only ledger refund/reversal. Never initiates an external payment or automatically retries. */
reverseCustomerBalanceEntry(organizationId: string, entryId: string, input: CustomerBalanceReversalInput, options?: RequestOptions): Promise<{
    data: {
        recorded: true;
    };
}>;
```

### getCustomerBalanceTransactions

```typescript
/** Company ledger pages of up to 100 entries. Pass next_cursor as before. */
getCustomerBalanceTransactions(organizationId: string, options?: RequestOptions & {
    before?: string;
    currency?: string;
    kind?: CustomerBalanceTransaction['kind'];
}): Promise<{
    data: CustomerBalanceTransaction[];
    next_cursor: string | null;
}>;
```

### getCustomerBalancePolicyHistory

```typescript
/** Company-scoped immutable credit/warning revisions. Pass next_before for older pages. */
getCustomerBalancePolicyHistory(organizationId: string, currency: string, page?: {
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<CustomerBalancePolicyHistory>;
```

### setCustomerBalancePolicy

```typescript
/** Platform-only approved credit policy. Changes borrowing capacity, never posts received funds. No automatic retry. */
setCustomerBalancePolicy(organizationId: string, currency: string, input: CustomerBalancePolicyInput, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### prepareCustomerBalanceGrant

```typescript
/** Durable intent only; never posts funds. Publish the exact returned input with its original key. */
prepareCustomerBalanceGrant(organizationId: string, currency: string, input: CustomerBalanceGrantInput, options?: RequestOptions): Promise<{
    data: PreparedCustomerBalanceGrant;
}>;
```

### getPreparedCustomerBalanceGrant

```typescript
/** Read original intent; prepared never proves that an in-flight publication failed. */
getPreparedCustomerBalanceGrant(organizationId: string, currency: string, key: string, options?: RequestOptions): Promise<{
    data: PreparedCustomerBalanceGrant;
}>;
```

### listPreparedCustomerBalanceGrants

```typescript
/** Durable grant intent history, currency-scoped, newest first; no automatic issuance. */
listPreparedCustomerBalanceGrants(organizationId: string, currency: string, page?: {
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: PreparedCustomerBalanceGrant[];
    next_before: string | null;
}>;
```

### grantCustomerBalance

```typescript
/** Platform-only noncash gift. Reuse the same idempotency key for an exact retry; never creates a payment receipt. */
grantCustomerBalance(organizationId: string, currency: string, input: CustomerBalanceGrantInput, options?: RequestOptions): Promise<{
    data: {
        id: string;
        application_policy: 'future_only' | 'unpaid_credit_first';
        applied_to_credit_nanos: string;
        retained_for_future_consumption_nanos: string;
    };
}>;
```

### correctUnusedCustomerBalanceGrant

```typescript
/** Platform-only full unused-gift correction. Retain the original key on an uncertain response; no automatic retry. */
correctUnusedCustomerBalanceGrant(organizationId: string, currency: string, grantId: string, input: CustomerBalanceGiftCorrectionInput, options?: RequestOptions): Promise<{
    data: {
        id: string;
    };
}>;
```

### getIssuedCustomerBalanceGrant

```typescript
/** Read one original gift and its correction to recover an uncertain response. */
getIssuedCustomerBalanceGrant(organizationId: string, currency: string, grantId: string, options?: RequestOptions): Promise<{
    data: IssuedCustomerBalanceGrant;
}>;
```

### convertCustomerBalance

```typescript
/** Platform-only cross-currency balance conversion. Debits genuinely spendable posted funds and credits target currency atomically. */
convertCustomerBalance(organizationId: string, input: CustomerBalanceConversionInput, options?: RequestOptions): Promise<{
    data: CustomerBalanceConversionReceipt;
}>;
```

### listCustomerBalanceConversions

```typescript
/** List audited cross-currency balance conversions for an organization, newest first. */
listCustomerBalanceConversions(organizationId: string, page?: {
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: CustomerBalanceConversionReceipt[];
}>;
```

### listIssuedCustomerBalanceGrants

```typescript
/** Platform-only original gifts with separate correction history; internal references are not display labels. */
listIssuedCustomerBalanceGrants(organizationId: string, currency: string, page?: {
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: IssuedCustomerBalanceGrant[];
    next_before: string | null;
}>;
```

### setCustomerBalanceWarning

```typescript
/** Company warning preference only; cannot alter funds or approved credit. */
setCustomerBalanceWarning(organizationId: string, currency: string, input: {
    warning_threshold_nanos: string | null;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### getCustomerBilling

```typescript
/** Customer-safe billing read; server workspace authorization is authoritative. */
getCustomerBilling(scope: TenantScope, options?: RequestOptions): Promise<{
    data: CustomerBilling;
}>;
```

### getCustomerTariffHistory

```typescript
/** Scoped immutable selling history; amount strings are never coerced to numbers. */
getCustomerTariffHistory(scope: TenantScope, model: string, page?: {
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<CustomerTariffHistory>;
```

### listPlatformPricingModels

```typescript
/** Current shared tariff-eligible aliases; publication rechecks availability. */
listPlatformPricingModels(page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: {
        model_alias: string;
        media: {
            channel: string;
            resolutions: string[];
            reference_video: boolean;
            meter: string;
        } | null;
    }[];
    next_after: string | null;
}>;
```

### listRetailCustomerTargets

```typescript
/** Platform-only named companies, including companies without workspaces or accounts. */
listRetailCustomerTargets(page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: {
        organization_id: string;
        organization_name: string;
        created_at: string;
    }[];
    next_after: string | null;
}>;
```

### listRegisteredRetailModels

```typescript
/** Registered shared aliases, including disabled configuration; not supply readiness. */
listRegisteredRetailModels(page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: {
        model_alias: string;
        text: boolean;
        media: {
            channel: string;
            resolutions: string[];
            reference_video: boolean;
            meter: string;
        } | null;
    }[];
    next_after: string | null;
}>;
```

### getCommercialPosition

```typescript
/** Platform-only read; never changes routes or initiates payment. Unknown amounts remain null. */
getCommercialPosition(query: {
    currency: string;
    days?: 7 | 30 | 90;
    from?: string;
    until?: string;
}, options?: RequestOptions): Promise<CommercialPosition>;
```

### getCustomerFinancialSummary

```typescript
/** Platform-only posting summary. Cash receipts, gift issuance and net consumption revenue are distinct. */
getCustomerFinancialSummary(query: {
    currency: string;
    days?: 7 | 30 | 90;
    from?: string;
    until?: string;
}, options?: RequestOptions): Promise<CustomerFinancialSummary>;
```

### publishMediaLiabilityQualification

```typescript
/** Platform-only explicit liability evidence; publication does not authorize dispatch. */
publishMediaLiabilityQualification(supplier: string, offer: string, input: MediaLiabilityPublication, options?: RequestOptions): Promise<{
    data: MediaLiabilityPublicationResult;
}>;
```

### listMediaLiabilityQualifications

```typescript
/** Platform-only immutable qualification history. Quantities do not imply an available route. */
listMediaLiabilityQualifications(supplier: string, offer: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<MediaLiabilityQualificationPage>;
```

### retireMediaLiabilityQualification

```typescript
/** Future admission only; already pinned jobs retain their bound. */
retireMediaLiabilityQualification(supplier: string, offer: string, revision: string, input: MediaLiabilityRevocation, options?: RequestOptions): Promise<{
    data: MediaLiabilityPublicationResult;
}>;
```

### setRetailMediaEnrollment

```typescript
/** Platform configuration only; does not create funding or qualify a video route. */
setRetailMediaEnrollment(scope: TenantScope, input: RetailMediaEnrollmentPublication, options?: RequestOptions): Promise<{
    data: RetailMediaEnrollmentResult;
}>;
```

### getRetailMediaEnrollment

```typescript
/** Own customer selection is advisory; immutable task binding happens during admission. */
getRetailMediaEnrollment(scope: TenantScope, dimensions: MediaBillingDimensions, meter: string, options?: RequestOptions): Promise<{
    data: RetailMediaEnrollment;
}>;
```

### publishRetailStandard

```typescript
/** Platform selling publication; preserves exact prior outcome for the same canonical intent/key. */
publishRetailStandard(input: RetailStandardPublication, options?: RequestOptions): Promise<{
    data: RetailPublicationResult;
}>;
```

### listRetailStandards

```typescript
listRetailStandards(page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: RetailPriceRecord[];
    next_after: string | null;
}>;
```

### publishRetailPromotion

```typescript
/** Finite explicit result; customer-specific rules override global rules without stacking. */
publishRetailPromotion(priceId: string, input: RetailPromotionPublication, options?: RequestOptions): Promise<{
    data: RetailPublicationResult;
}>;
```

### listRetailPromotions

```typescript
/** Complete cutoff coverage per page; temporal state is not customer selection or admission. */
listRetailPromotions(priceId: string, page?: {
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<RetailPromotionPage>;
```

### retireRetailPromotion

```typescript
retireRetailPromotion(priceId: string, promotionId: string, input: RetailPromotionRetirement, options?: RequestOptions): Promise<{
    data: RetailPublicationResult;
}>;
```

### getRetailPriceHistory

```typescript
getRetailPriceHistory(priceId: string, page?: {
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<RetailPriceHistory>;
```

### previewRetailPrice

```typescript
/** Platform preview, not enrollment, spending permission or a request price snapshot. */
previewRetailPrice(priceId: string, customerOrganizationId: string, options?: RequestOptions): Promise<RetailSelection>;
```

### setRetailTextEnrollment

```typescript
setRetailTextEnrollment(scope: TenantScope, input: RetailTextEnrollmentPublication, options?: RequestOptions): Promise<{
    data: Omit<RetailTextEnrollment, 'pricing_source' | 'effective_price'> & {
        revision: string;
    };
}>;
```

### getRetailTextEnrollment

```typescript
getRetailTextEnrollment(scope: TenantScope, modelAlias: string, options?: RequestOptions): Promise<{
    data: RetailTextEnrollment;
}>;
```

### listPlatformPricingTargets

```typescript
/** Named pricing targets; platform permission does not grant customer data access. */
listPlatformPricingTargets(page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: {
        organization_id: string;
        organization_name: string;
        workspace_id: string;
        workspace_name: string;
    }[];
    next_after: string | null;
}>;
```

### listPlatformCustomerTariffs

```typescript
/** Current selling prices only; pass next_after unchanged to continue. */
listPlatformCustomerTariffs(scope: TenantScope, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: (CustomerTariff & {
        created_at: string;
        pricing_health?: PlatformPricingHealth;
    })[];
    next_after: string | null;
}>;
```

### getPlatformCustomerTariffHistory

```typescript
/** Platform-only selling history, independent of customer content permissions. */
getPlatformCustomerTariffHistory(scope: TenantScope, model: string, page?: {
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<CustomerTariffHistory>;
```

### publishCustomerTariff

```typescript
/** Explicit platform-administrator retail publication. No retry or Provider-price fallback. */
publishCustomerTariff(scope: TenantScope, rates: CustomerTariffInput, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### publishCustomerMediaRate

```typescript
/** Platform-administrator video selling configuration; publication does not qualify dispatch. */
publishCustomerMediaRate(organizationId: string, input: CustomerMediaRateCard, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### listCustomerMediaRateModels

```typescript
/** Named qualified commercial video choices without procurement or credentials. */
listCustomerMediaRateModels(organizationId: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: CustomerMediaRateModel[];
    has_more: boolean;
    next_after: string | null;
}>;
```

### listCustomerMediaRates

```typescript
/** Platform-administrator customer price history; never includes purchase prices. */
listCustomerMediaRates(organizationId: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: CustomerMediaRateRecord[];
    has_more: boolean;
    next_after: string | null;
}>;
```

### replaceCustomerMediaRate

```typescript
/** Atomically replace a dimensional selling schedule; no automatic mutation retries. */
replaceCustomerMediaRate(organizationId: string, previousRevision: string, input: CustomerMediaRateCard, options?: RequestOptions): Promise<{
    data: {
        revision: string;
        effective_from: string;
    };
}>;
```

### publishProviderMediaRate

```typescript
/** Platform-administrator agreed Provider media purchase terms; independent from retail pricing. */
publishProviderMediaRate(providerId: string, input: ProviderMediaRateCard, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### publishSupplierMediaRate

```typescript
publishSupplierMediaRate(supplierId: string, input: SupplierMediaRateCard, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### replaceProviderMediaRate

```typescript
/** Atomically publish new terms and end the previous schedule at their start. */
replaceProviderMediaRate(providerId: string, previousRevision: string, input: ProviderMediaRateCard, options?: RequestOptions): Promise<{
    data: {
        revision: string;
        effective_from: string;
    };
}>;
```

### replaceSupplierMediaRate

```typescript
replaceSupplierMediaRate(supplierId: string, previousRevision: string, input: SupplierMediaRateCard, options?: RequestOptions): Promise<{
    data: {
        revision: string;
        effective_from: string;
    };
}>;
```

### listProviderMediaRates

```typescript
/** Exact purchase history, authorized for installation or this Provider's active member. */
listProviderMediaRates(providerId: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: ProviderMediaRateRecord[];
    has_more: boolean;
    next_after: string | null;
}>;
```

### listSupplierMediaRates

```typescript
listSupplierMediaRates(supplierId: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: SupplierMediaRateRecord[];
    has_more: boolean;
    next_after: string | null;
}>;
```

### listProviderMediaRateModels

```typescript
/** Read named configuration choices without credentials or purchase/customer prices. */
listProviderMediaRateModels(providerId: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: ProviderMediaRateModel[];
    has_more: boolean;
    next_after: string | null;
}>;
```

### listSupplierMediaRateModels

```typescript
listSupplierMediaRateModels(supplierId: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: SupplierMediaRateModel[];
    has_more: boolean;
    next_after: string | null;
}>;
```

### listProviderMediaOfferModels

```typescript
/** Platform-administrator draft choices; no credentials, procurement or customer prices. Continue by next_after while has_more, even when data is empty. */
listProviderMediaOfferModels(providerId: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: ProviderMediaOfferModel[];
    has_more: boolean;
    next_after: string | null;
}>;
```

### listSupplierMediaOfferModels

```typescript
listSupplierMediaOfferModels(supplierId: string, page?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: SupplierMediaOfferModel[];
    has_more: boolean;
    next_after: string | null;
}>;
```

### publishProviderMediaOffer

```typescript
/** Publishes an inactive media offer without text prices. Never retries automatically. */
publishProviderMediaOffer(providerId: string, input: ProviderMediaOfferInput, options?: RequestOptions): Promise<{
    data: {
        revision: string;
        offer_id: string;
    };
}>;
```

### publishSupplierMediaOffer

```typescript
publishSupplierMediaOffer(supplierId: string, input: SupplierMediaOfferInput, options?: RequestOptions): Promise<{
    data: {
        revision: string;
        offer_id: string;
    };
}>;
```

### retireProviderMediaRate

```typescript
/** Platform-administrator cutoff; existing purchase snapshots and earnings stay immutable. */
retireProviderMediaRate(providerId: string, revision: string, effectiveUntil: number, options?: RequestOptions): Promise<{
    data: {
        revision: string;
        effective_until: string;
    };
}>;
```

### retireSupplierMediaRate

```typescript
retireSupplierMediaRate(supplierId: string, revision: string, effectiveUntil: number, options?: RequestOptions): Promise<{
    data: {
        revision: string;
        effective_until: string;
    };
}>;
```

### retireCustomerMediaRate

```typescript
/** End eligibility without changing published prices or historical job snapshots. */
retireCustomerMediaRate(organizationId: string, revision: string, effectiveUntil: number, options?: RequestOptions): Promise<{
    data: {
        revision: string;
        effective_until: string;
    };
}>;
```

### listCustomerInvoices

```typescript
/** Full customer-only invoice history; existing balance debits count as settlement. */
listCustomerInvoices(scope: TenantScope, page?: LedgerHistoryQuery, options?: RequestOptions): Promise<CustomerInvoicePage>;
```

### issueCustomerInvoice

```typescript
/** Installation-only invoice closure. Preserve the caller's idempotency key on manual replay. */
issueCustomerInvoice(scope: TenantScope, input: CustomerInvoiceInput, options?: RequestOptions): Promise<{
    data: {
        id: string;
    };
}>;
```

### getCustomerInvoiceLines

```typescript
/** Workspace-authorized customer line items. Unknown/out-of-scope invoices return 404; amounts and token counts remain exact decimal strings. */
getCustomerInvoiceLines(scope: TenantScope, invoiceId: string, options?: RequestOptions, mediaAfter?: string): Promise<{
    data: CustomerInvoiceLine[];
    media_lines?: CustomerInvoiceMediaLine[];
    media_next_cursor?: string | null;
}>;
```

### recordCustomerInvoicePayment

```typescript
/** Installation-only record of a confirmed external payment; does not collect or transfer money. */
recordCustomerInvoicePayment(scope: TenantScope, invoiceId: string, paymentReference: string, options?: RequestOptions): Promise<{
    data: {
        id: string;
    };
}>;
```

### getWorkspaceGuardrail

```typescript
getWorkspaceGuardrail(scope: TenantScope, options?: RequestOptions): Promise<{
    data: {
        revision: number;
        policy: GuardrailPolicy;
    } | null;
}>;
```

### getKeyIpPolicy

```typescript
getKeyIpPolicy(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{
    data: KeyIpPolicy;
}>;
```

### setKeyIpPolicy

```typescript
/** Null allows all sources; [] denies all. Secret rotation preserves the policy. */
setKeyIpPolicy(scope: TenantScope, keyId: string, input: {
    allowed_cidrs: string[] | null;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### listKeyIpPolicyHistory

```typescript
listKeyIpPolicyHistory(scope: TenantScope, keyId: string, query?: {
    beforeRevision?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: KeyIpPolicyRevision[];
}>;
```

### getKeyTokenUsageWindow

```typescript
/** Read known token subtotals; unknown requests are not zero usage. No TPM enforcement. */
getKeyTokenUsageWindow(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{
    data: KeyTokenUsageWindow;
}>;
```

### listProviderCredentials

```typescript
/** All matching configurations, including disabled entries. No silent row cap.
 * Platform administration required; supplying a Provider ID filters business ownership. */
listProviderCredentials(query?: {
    providerId?: string;
    supplierId?: string;
}, options?: RequestOptions): Promise<{
    data: ProviderCredential[];
}>;
```

### listSupplierCredentials

```typescript
listSupplierCredentials(query?: {
    supplierId?: string;
}, options?: RequestOptions): Promise<{
    data: SupplierCredential[];
}>;
```

### createProviderCredential

```typescript
/** Platform-only creation; preserve the returned configuration identity. No automatic retry. */
createProviderCredential(input: ProviderCredentialCreateInput, options?: RequestOptions): Promise<{
    data: Omit<ProviderCredential, 'supplier'>;
}>;
```

### onboardProviderCredential

```typescript
/** One-step durable Provider onboarding with server-keyed deduplication, live official pricing, and optional bounded verification. */
onboardProviderCredential(input: OnboardProviderCredentialInput, options?: RequestOptions): Promise<{
    data: OnboardProviderCredentialResult;
}>;
```

### getProviderCredentialOnboarding

```typescript
/** Durable read of onboarding / rotation progress, per-model readiness, and platform probe expenses. */
getProviderCredentialOnboarding(id: string, options?: RequestOptions): Promise<{
    data: ProviderCredentialOnboardingState;
}>;
```

### startProviderCredentialVerification

```typescript
/** Authorize and start durable live verification on an already-saved credential (e.g., continuing after free discovery). */
startProviderCredentialVerification(id: string, input: VerifyProviderCredentialInput, options?: RequestOptions): Promise<{
    data: VendorOnboardingJob;
}>;
```

### startProviderCredentialRotation

```typescript
/** Stage a replacement API key candidate for live verification and coverage diff BEFORE cutover. */
startProviderCredentialRotation(id: string, input: RotateProviderCredentialCandidateInput, options?: RequestOptions): Promise<{
    data: VendorOnboardingJob;
}>;
```

### confirmProviderCredentialRotation

```typescript
/** Explicitly confirm swapping a waiting_confirmation rotation candidate after reviewing lost models or procurement account scope. */
confirmProviderCredentialRotation(id: string, jobId: string, input?: ConfirmRotateProviderCredentialInput, options?: RequestOptions): Promise<{
    data: {
        vendor: Omit<ProviderCredential, 'supplier'>;
        job: VendorOnboardingJob;
        reauthorized_offers: number;
    };
}>;
```

### cancelProviderCredentialRotation

```typescript
/** Cancel an in-progress candidate rotation without interrupting the active key. */
cancelProviderCredentialRotation(id: string, jobId: string, options?: RequestOptions): Promise<{
    data: VendorOnboardingJob;
}>;
```

### getProviderCredentialPauseImpact

```typescript
/** Revision-pinned pause impact preview showing affected models and remaining healthy sibling sources. */
getProviderCredentialPauseImpact(id: string, options?: RequestOptions): Promise<{
    data: ProviderCredentialPauseImpact;
}>;
```

### pauseProviderCredential

```typescript
/** Pause an active credential with optimistic revision check; stamps paused_at and stops new dispatch. */
pauseProviderCredential(id: string, expectedRevision: number, options?: RequestOptions): Promise<{
    data: Omit<ProviderCredential, 'supplier'>;
}>;
```

### renameProviderCredentialAlias

```typescript
/** Update only the display alias of a Provider credential without incrementing vendors.revision or invalidating verified models/offers. */
renameProviderCredentialAlias(id: string, keyAlias: string, options?: RequestOptions): Promise<{
    data: Record<string, unknown>;
}>;
```

### qualifyProviderModelProtocols

```typescript
/** Live-verify native Messages and/or Responses support on a saved model under bounded platform probe authorization without invalidating existing procurement agreements or active offers. */
qualifyProviderModelProtocols(id: string, input: QualifyProviderModelProtocolsInput, options?: RequestOptions): Promise<{
    data: QualifyProviderModelProtocolsResult;
}>;
```

### resumeProviderCredential

```typescript
/** Persist a durable re-verification job to re-verify and atomically resume a paused credential (returns 202 while verifying). */
resumeProviderCredential(id: string, expectedRevision: number, options?: RequestOptions & {
    probeBudgetCurrency?: 'USD' | 'CNY';
    probeBudgetCapNanos?: number | null;
    autoPublishStandardPrice?: boolean;
    retailPublicationConsent?: boolean;
    autoPublishRetailMarginBps?: number | null;
    idempotencyKey?: string;
}): Promise<{
    data: {
        status: string;
        id: string;
        enabled: boolean;
        revision: number;
        vendor: Omit<ProviderCredential, 'supplier'>;
        job: VendorOnboardingJob;
    };
}>;
```

### parseProcurementAgreementExpression

```typescript
/** Deterministically parse a human procurement agreement expression into structured terms and explicit draft gaps. */
parseProcurementAgreementExpression(input: {
    expression: string;
    effective_from: string;
    effective_until?: string | null;
}, options?: RequestOptions): Promise<{
    data: ParsedProcurementExpression;
}>;
```

### listProcurementAgreements

```typescript
/** List full procurement agreement schedules (active, scheduled/future, caps, monthly minimums, rebates) for a Provider. */
listProcurementAgreements(providerId: string, query?: {
    vendor_id?: string;
    include_inactive?: boolean;
}, options?: RequestOptions): Promise<{
    data: ProcurementAgreementRecord[];
}>;
```

### upsertProcurementAgreement

```typescript
/** Create or supersede a scoped procurement agreement with optimistic concurrency check. */
upsertProcurementAgreement(providerId: string, input: UpsertProcurementAgreementInput, options?: RequestOptions): Promise<{
    data: ProcurementAgreementRecord;
}>;
```

### cancelProcurementAgreement

```typescript
/** Explicitly cancel a procurement agreement by revision without creating any replacement discount. */
cancelProcurementAgreement(providerId: string, agreementId: string, expectedRevision: number, options?: RequestOptions): Promise<{
    data: ProcurementAgreementRecord;
}>;
```

### getOpenRouterModelEndpoints

```typescript
/** Read-only inspection of OpenRouter per-endpoint pricing and conditional overrides for one model (`author/slug`). */
getOpenRouterModelEndpoints(model: string, options?: RequestOptions): Promise<{
    data: Record<string, unknown>;
}>;
```

### listProviderEarningBreakdowns

```typescript
/** Read itemized provider payable breakdowns (supported vs unsupported dimensions, pinned agreement, reconciliation status). */
listProviderEarningBreakdowns(providerId: string, query?: {
    only_pending?: boolean;
    limit?: number;
    after?: string;
}, options?: RequestOptions): Promise<{
    data: ProviderEarningBreakdownRecord[];
    next_after: string | null;
}>;
```

### reconcileProviderAttemptBreakdown

```typescript
/** Audited reconciliation of an uncertain or pending-reconciliation provider payable breakdown against supplier invoice evidence. Pass exact decimal integer strings for large nanounit values up to i64::MAX. */
reconcileProviderAttemptBreakdown(attemptId: string, input: {
    reconciled_amount_nanos: string | number;
    variance_reason: string;
}, options?: RequestOptions): Promise<{
    data: ProviderEarningBreakdownRecord;
}>;
```

### importPersonalProviderModels

```typescript
/** Explicit bounded discovery and idempotent private model import; no inference or billing setup. */
importPersonalProviderModels(id: string, options?: RequestOptions): Promise<{
    data: {
        imported: number;
        discovered: number;
    };
    discovery: Record<string, unknown>;
}>;
```

### createSupplierCredential

```typescript
createSupplierCredential(input: SupplierCredentialCreateInput, options?: RequestOptions): Promise<{
    data: Omit<SupplierCredential, 'supplier'>;
}>;
```

### updateProviderCredential

```typescript
/** Optimistic metadata update (or attaching a key to a credential-less connection). Never clears upstream health/Retry-After isolation; active key replacement requires `rotateProviderCredential` (`POST /rotate`), otherwise HTTP 409 `safe_key_rotation_required`. */
updateProviderCredential(id: string, input: ProviderCredentialUpdateInput, options?: RequestOptions): Promise<{
    data: Omit<ProviderCredential, 'supplier'>;
}>;
```

### updateSupplierCredential

```typescript
updateSupplierCredential(id: string, input: SupplierCredentialUpdateInput, options?: RequestOptions): Promise<{
    data: Omit<SupplierCredential, 'supplier'>;
}>;
```

### retireProviderCredential

```typescript
/** Retire a connection: disable new dispatch, erase the credential and disable models; history remains. */
retireProviderCredential(id: string, options?: RequestOptions): Promise<{
    data: Omit<ProviderCredential, 'supplier'>;
}>;
```

### retireSupplierCredential

```typescript
retireSupplierCredential(id: string, options?: RequestOptions): Promise<{
    data: Omit<SupplierCredential, 'supplier'>;
}>;
```

### listProviderModels

```typescript
/** Complete per-credential management inventory; availability is not commercial qualification. */
listProviderModels(credentialId: string, options?: RequestOptions): Promise<{
    data: ProviderModelAvailability[];
}>;
```

### listSupplierModels

```typescript
listSupplierModels(credentialId: string, options?: RequestOptions): Promise<{
    data: SupplierModelAvailability[];
}>;
```

### upsertProviderModel

```typescript
/** Create a new alias or update using its current revision. Alias ownership cannot move. */
upsertProviderModel(credentialId: string, input: ProviderModelInput, options?: RequestOptions): Promise<{
    data: ProviderModel;
}>;
```

### upsertSupplierModel

```typescript
upsertSupplierModel(credentialId: string, input: SupplierModelInput, options?: RequestOptions): Promise<{
    data: SupplierModel;
}>;
```

### checkProviderModel

```typescript
/** Bounded upstream catalog probe using the saved credential. Does not generate output. */
checkProviderModel(credentialId: string, alias: string, options?: RequestOptions): Promise<{
    data: ProviderModelCheck;
}>;
```

### checkSupplierModel

```typescript
checkSupplierModel(credentialId: string, alias: string, options?: RequestOptions): Promise<{
    data: SupplierModelCheck;
}>;
```

### discoverProviderModels

```typescript
/** Read the bounded upstream inventory; does not create aliases or configure billing. */
discoverProviderModels(credentialId: string, options?: RequestOptions): Promise<ProviderDiscovery>;
```

### discoverSupplierModels

```typescript
discoverSupplierModels(credentialId: string, options?: RequestOptions): Promise<ProviderDiscovery>;
```

### refreshProviderCatalog

```typescript
/** Refresh matching metadata only. Concurrent configuration changes return 409; no automatic retry. */
refreshProviderCatalog(credentialId: string, options?: RequestOptions): Promise<{
    updated: number;
}>;
```

### refreshSupplierCatalog

```typescript
refreshSupplierCatalog(credentialId: string, options?: RequestOptions): Promise<{
    updated: number;
}>;
```

### getProviderCooldown

```typescript
/** Platform-only safe-failure state; reading does not probe or reset the credential. */
getProviderCooldown(providerId: string, options?: RequestOptions): Promise<{
    data: ProviderCooldown;
}>;
```

### getVendorCooldown

```typescript
getVendorCooldown(vendorId: string, options?: RequestOptions): Promise<{
    data: VendorCooldown;
}>;
```

### clearProviderCooldown

```typescript
/**
 * Manual cooldown clearing without new valid execution evidence is rejected by the gateway
 * with HTTP 409 `verification_evidence_required`. Use `probeVendorModelHealth` with explicit
 * single-run budget authorization to verify recovery.
 */
clearProviderCooldown(providerId: string, options?: RequestOptions): Promise<{
    data: ProviderCooldown;
}>;
```

### clearVendorCooldown

```typescript
clearVendorCooldown(vendorId: string, options?: RequestOptions): Promise<{
    data: VendorCooldown;
}>;
```

### listVendorModelHealth

```typescript
/** Platform-only per-model upstream health observations for a Provider connection. */
listVendorModelHealth(vendorId: string, options?: RequestOptions): Promise<{
    data: VendorModelHealthEntry[];
    recovery?: ProviderRateRecovery | null;
}>;
```

### setProviderRateRecovery

```typescript
setProviderRateRecovery(vendorId: string, input: ProviderRateRecoveryInput, options?: RequestOptions): Promise<{
    data: ProviderRateRecovery;
}>;
```

### probeVendorModelHealth

```typescript
/** Platform-only single-run budgeted live health verification probe with explicit authorization and idempotency key. */
probeVendorModelHealth(vendorId: string, input: ProbeVendorModelHealthInput, options?: RequestOptions): Promise<{
    data: ProbeVendorModelHealthResult;
}>;
```

### listProviderProbeExpenses

```typescript
/** Private platform accounting. Follow next_before for older expenses. */
listProviderProbeExpenses(connectionId: string, query?: {
    status?: 'pending' | 'reconciled';
    before?: string;
}, options?: RequestOptions): Promise<{
    data: ProviderProbeExpense[];
    next_before: string | null;
}>;
```

### reconcileProviderProbeExpense

```typescript
/** Record a confirmed Provider receipt. Never resends a probe or changes route eligibility. */
reconcileProviderProbeExpense(connectionId: string, expenseId: string, receipt: ProviderProbeReceipt, options?: RequestOptions): Promise<{
    data: ProviderProbeReconciliation;
}>;
```

### listProviderConnectionIncidents

```typescript
/** Platform-only operational evidence. Follow next_before for older incidents. */
listProviderConnectionIncidents(connectionId: string, before?: string, options?: RequestOptions): Promise<{
    data: ProviderConnectionIncident[];
    next_before: string | null;
}>;
```

### resolveIncidentConnection

```typescript
/** Platform-only incident routing; the connection identifier is not a user-facing label. */
resolveIncidentConnection(reference: string, options?: RequestOptions): Promise<{
    data: {
        connection_id: string;
    };
}>;
```

### listWorkspaceIncidents

```typescript
/** Models with recorded active incidents in this authorized workspace only. */
listWorkspaceIncidents(workspaceId: string, options?: RequestOptions & {
    after?: {
        model: string;
        owner_funded: boolean;
    };
}): Promise<{
    data: {
        model: string;
        owner_funded: boolean;
    }[];
    more: boolean;
    notifications: WorkspaceIncidentNotifications;
}>;
```

### listConnectionIncidents

```typescript
listConnectionIncidents(page?: {
    status?: 'active' | 'resolved';
    before?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: PlatformConnectionIncident[];
    next_before: string | null;
    coverage: {
        request_observed: true;
        proactive_probe: 'not_configured';
    };
}>;
```

### getProviderRequestRateLimit

```typescript
getProviderRequestRateLimit(providerId: string, options?: RequestOptions): Promise<{
    data: ProviderRequestRateLimit;
}>;
```

### getVendorRequestRateLimit

```typescript
getVendorRequestRateLimit(vendorId: string, options?: RequestOptions): Promise<{
    data: VendorRequestRateLimit;
}>;
```

### setProviderRequestRateLimit

```typescript
/** Null removes the rate limit; zero denies dispatch. Credential edits preserve this independent policy. */
setProviderRequestRateLimit(providerId: string, input: {
    requests_per_minute: number | null;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: ProviderRequestRateLimit;
}>;
```

### setVendorRequestRateLimit

```typescript
setVendorRequestRateLimit(vendorId: string, input: {
    requests_per_minute: number | null;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: VendorRequestRateLimit;
}>;
```

### listProviderRequestRateLimitHistory

```typescript
listProviderRequestRateLimitHistory(providerId: string, query?: {
    beforeRevision?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: ProviderRequestRateLimitRevision[];
}>;
```

### listVendorRequestRateLimitHistory

```typescript
listVendorRequestRateLimitHistory(vendorId: string, query?: {
    beforeRevision?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: VendorRequestRateLimitRevision[];
}>;
```

### getKeyRequestRateLimit

```typescript
getKeyRequestRateLimit(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{
    data: KeyRequestRateLimit;
}>;
```

### setKeyRequestRateLimit

```typescript
/** Null removes the rate limit; zero denies dispatch. Secret rotation preserves the policy. */
setKeyRequestRateLimit(scope: TenantScope, keyId: string, input: {
    requests_per_minute: number | null;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### listKeyRequestRateLimitHistory

```typescript
listKeyRequestRateLimitHistory(scope: TenantScope, keyId: string, query?: {
    beforeRevision?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: KeyRequestRateLimitRevision[];
}>;
```

### getKeyTokenRateLimit

```typescript
getKeyTokenRateLimit(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{
    data: KeyTokenRateLimit;
}>;
```

### setKeyTokenRateLimit

```typescript
/** Null removes the rate limit; zero denies dispatch. Secret rotation preserves the policy. */
setKeyTokenRateLimit(scope: TenantScope, keyId: string, input: {
    tokens_per_minute: number | null;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### listKeyTokenRateLimitHistory

```typescript
listKeyTokenRateLimitHistory(scope: TenantScope, keyId: string, query?: {
    beforeRevision?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: KeyTokenRateLimitRevision[];
}>;
```

### listKeyCapacityRequests

```typescript
/** Read current unresolved capacity across a key's rotation lineage; never releases it. */
listKeyCapacityRequests(scope: TenantScope, keyId: string, query?: {
    kind?: 'concurrency' | 'tokens';
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<KeyCapacityPage>;
```

### getKeyConcurrencyLimit

```typescript
getKeyConcurrencyLimit(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{
    data: KeyConcurrencyLimit;
}>;
```

### setKeyConcurrencyLimit

```typescript
/** Null removes the concurrency limit; zero denies dispatch. Secret rotation preserves the policy. */
setKeyConcurrencyLimit(scope: TenantScope, keyId: string, input: {
    max_concurrent_requests: number | null;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### listKeyConcurrencyLimitHistory

```typescript
listKeyConcurrencyLimitHistory(scope: TenantScope, keyId: string, query?: {
    beforeRevision?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: KeyConcurrencyLimitRevision[];
}>;
```

### getModelRoutePool

```typescript
/** Platform-administrator candidate pool; customer permissions remain attached to its alias. */
getModelRoutePool(alias: string, options?: RequestOptions): Promise<{
    data: ModelRoutePool;
}>;
```

### listModelRoutePools

```typescript
/** Platform-only live keyset traversal; retain next_after as the next query's after. */
listModelRoutePools(query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: ModelRoutePool[];
    has_more: boolean;
    next_after: string | null;
}>;
```

### iterateModelRoutePools

```typescript
/** Iterate the live pool directory, preserving alias cursors and platform authority. */
iterateModelRoutePools(query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): AsyncGenerator<ModelRoutePool>;
```

### setModelRoutePool

```typescript
setModelRoutePool(input: ModelRoutePoolInput, options?: RequestOptions): Promise<{
    data: {
        revision: number;
    };
}>;
```

### listModelRoutePoolHistory

```typescript
listModelRoutePoolHistory(alias: string, beforeRevision?: number, options?: RequestOptions): Promise<{
    data: ModelRoutePoolRevision[];
}>;
```

### previewModelRoutePool

```typescript
/** Dry-run routing evaluation for a Model Pool without dispatching upstream inference. */
previewModelRoutePool(alias: string, input: ModelRoutePoolPreviewInput, options?: RequestOptions): Promise<{
    data: ModelRoutePoolPreviewResult;
}>;
```

### auditModelRoutePool

```typescript
/** Audit pool pricing readiness, candidate margin health, and observed routing traffic distribution. */
auditModelRoutePool(alias: string, query?: {
    days?: number;
}, options?: RequestOptions): Promise<{
    data: ModelRoutePoolAudit;
}>;
```

### listKeySpendingLimits

```typescript
listKeySpendingLimits(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{
    data: KeySpendingAccount[];
}>;
```

### setKeySpendingLimit

```typescript
/** Owner-only customer cap. Rotation shares this limit and its lifetime commitments. */
setKeySpendingLimit(scope: TenantScope, keyId: string, currency: string, input: {
    limit_nanos: string | null;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### listKeySpendingLimitHistory

```typescript
listKeySpendingLimitHistory(scope: TenantScope, keyId: string, currency: string, query?: {
    beforeRevision?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: KeySpendingLimitRevision[];
}>;
```

### listWorkspaceSpendingLimits

```typescript
/** Currency discovery exposes this workspace's commitments, never company funds. */
listWorkspaceSpendingLimits(scope: TenantScope, options?: RequestOptions & {
    timezone?: string;
}): Promise<{
    data: WorkspaceSpendingAccount[];
}>;
```

### getWorkspaceSpendingLimit

```typescript
getWorkspaceSpendingLimit(scope: TenantScope, currency: string, options?: RequestOptions): Promise<{
    data: WorkspaceSpendingLimit | null;
}>;
```

### setWorkspaceSpendingLimit

```typescript
/** Owner-only retail limit; never changes company funds or procurement budgets. */
setWorkspaceSpendingLimit(scope: TenantScope, currency: string, input: {
    limit_nanos?: string;
    monthly_limit_nanos?: string;
    monthly_timezone?: string;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: {
        revision: string;
    };
}>;
```

### listWorkspaceSpendingLimitHistory

```typescript
listWorkspaceSpendingLimitHistory(scope: TenantScope, currency: string, query?: {
    beforeRevision?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: WorkspaceSpendingLimitRevision[];
    next_before_revision: string | null;
}>;
```

### getWorkspaceCustomerUnitSpendingLimit

```typescript
/** Explicit Credits workspace cap and commitment; preserved monetary caps block Credits admission until configured. */
getWorkspaceCustomerUnitSpendingLimit(scope: TenantScope | string, options?: RequestOptions): Promise<{
    data: CustomerUnitSpendingLimit;
}>;
```

### setWorkspaceCustomerUnitSpendingLimit

```typescript
/** Owner-only Credits workspace cap or explicit null for unlimited. Preserves monetary limits for currency mode. */
setWorkspaceCustomerUnitSpendingLimit(scope: TenantScope | string, input: CustomerUnitSpendingLimitInput, options?: RequestOptions): Promise<{
    data: CustomerUnitSpendingLimitRevision;
}>;
```

### listWorkspaceCustomerUnitSpendingLimitHistory

```typescript
listWorkspaceCustomerUnitSpendingLimitHistory(scope: TenantScope | string, query?: {
    beforeRevision?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: CustomerUnitSpendingLimitRevision[];
    next_before_revision: string | null;
}>;
```

### getKeyCustomerUnitSpendingLimit

```typescript
/** Explicit Credits API-key cap and commitment across rotations; preserved monetary caps block Credits admission until configured. */
getKeyCustomerUnitSpendingLimit(scope: TenantScope | string, keyId: string, options?: RequestOptions): Promise<{
    data: CustomerUnitSpendingLimit;
}>;
```

### setKeyCustomerUnitSpendingLimit

```typescript
/** Owner-only Credits API-key cap or explicit null for unlimited across the key's rotation lineage. */
setKeyCustomerUnitSpendingLimit(scope: TenantScope | string, keyId: string, input: CustomerUnitSpendingLimitInput, options?: RequestOptions): Promise<{
    data: CustomerUnitSpendingLimitRevision;
}>;
```

### listKeyCustomerUnitSpendingLimitHistory

```typescript
listKeyCustomerUnitSpendingLimitHistory(scope: TenantScope | string, keyId: string, query?: {
    beforeRevision?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: CustomerUnitSpendingLimitRevision[];
    next_before_revision: string | null;
}>;
```

### listWorkspaceGuardrailHistory

```typescript
/** Immutable metadata only; excludes policy patterns and internal actor identifiers. */
listWorkspaceGuardrailHistory(scope: TenantScope, beforeRevision?: number, options?: RequestOptions): Promise<{
    data: Array<{
        revision: number;
        policy_name: string;
        active: boolean;
        actor_name: string;
        activated_at: string;
        restored_from_revision: number | null;
    }>;
    next_cursor: number | null;
}>;
```

### getWorkspaceGuardrailRevision

```typescript
getWorkspaceGuardrailRevision(scope: TenantScope, revision: number, options?: RequestOptions): Promise<{
    data: {
        revision: number;
        policy: GuardrailPolicy;
    };
}>;
```

### rollbackWorkspaceGuardrail

```typescript
/** Creates a new active revision from an existing one; stale heads conflict without retries. */
rollbackWorkspaceGuardrail(scope: TenantScope, expectedRevision: number, targetRevision: number, options?: RequestOptions): Promise<{
    revision: number;
    restored_from_revision: number;
}>;
```

### getKeyGuardrail

```typescript
getKeyGuardrail(scope: TenantScope, keyId: string, options?: RequestOptions): Promise<{
    data: {
        assignment_revision: number;
        policy_revision: number | null;
        mode: KeyGuardrailMode;
        policy: GuardrailPolicy | null;
    } | null;
}>;
```

### assignKeyGuardrail

```typescript
assignKeyGuardrail(scope: TenantScope, keyId: string, policyRevision: number, expectedAssignmentRevision: number, options?: RequestOptions): Promise<{
    assignment_revision: number;
}>;
```

### followActiveKeyGuardrail

```typescript
/** Follow the workspace's active policy; later activations apply without re-pinning this key. */
followActiveKeyGuardrail(scope: TenantScope, keyId: string, expectedAssignmentRevision: number, options?: RequestOptions): Promise<{
    assignment_revision: number;
}>;
```

### listKeyGuardrailHistory

```typescript
listKeyGuardrailHistory(scope: TenantScope, keyId: string, beforeAssignmentRevision?: number, options?: RequestOptions): Promise<{
    data: Array<{
        assignment_revision: number;
        policy_revision: number | null;
        mode: KeyGuardrailMode;
        policy_name: string | null;
        actor_name: string;
        created_at: string;
    }>;
    next_cursor: number | null;
}>;
```

### clearKeyGuardrail

```typescript
clearKeyGuardrail(scope: TenantScope, keyId: string, expectedAssignmentRevision: number, options?: RequestOptions): Promise<{
    assignment_revision: number;
}>;
```

### activateWorkspaceGuardrail

```typescript
activateWorkspaceGuardrail(scope: TenantScope, expectedRevision: number, policy: GuardrailPolicy, options?: RequestOptions): Promise<{
    revision: number;
}>;
```

### previewWorkspaceGuardrail

```typescript
previewWorkspaceGuardrail(scope: TenantScope, policy: GuardrailPolicy, model: string, provider: string, options?: RequestOptions): Promise<GuardrailPreview>;
```

### previewGuardrailInput

```typescript
/** Synthetic local test only: no policy activation or inference dispatch. */
previewGuardrailInput(scope: TenantScope, input: GuardrailInputTest, options?: RequestOptions): Promise<GuardrailInputTestResult>;
```

### previewGuardrailOutput

```typescript
/** Synthetic local test only: no policy activation or inference dispatch. */
previewGuardrailOutput(scope: TenantScope, input: GuardrailOutputTest, options?: RequestOptions): Promise<GuardrailOutputTestResult>;
```

### getVideoComposerDraft

```typescript
/** Read the actor's mutable Video composer; unavailable saved keys confer no action grant. */
getVideoComposerDraft(scope: TenantScope | WorkspaceScope, options?: RequestOptions): Promise<VideoComposerDraftState>;
```

### saveVideoComposerDraft

```typescript
/** Revision-checked partial save or null clear, with a 30-day inactivity TTL.
 * Never estimates, inspects, reserves funds or submits inference. */
saveVideoComposerDraft(scope: TenantScope | WorkspaceScope, payload: VideoComposerDraftPayload | null, expectedRevision: number, options?: RequestOptions): Promise<VideoComposerDraftState>;
```

### getChatDraft

```typescript
/** Load the saved workspace draft; browser storage is only a disposable cache. */
getChatDraft(scope: TenantScope | WorkspaceScope, options?: RequestOptions): Promise<ChatDraftState>;
```

### saveChatDraft

```typescript
/** Save or clear at the last read revision; conflicts require explicit reload and reconciliation. */
saveChatDraft(scope: TenantScope | WorkspaceScope, payload: ChatDraftPayload | null, expectedRevision: number, options?: RequestOptions): Promise<ChatDraftState>;
```

### listChatSessions

```typescript
/** Compatibility view of the latest 100 sessions. Use iterateChatSessions for full history. */
listChatSessions(scope: TenantScope | WorkspaceScope, options?: RequestOptions): Promise<{
    data: ChatSession[];
}>;
```

### listChatSessionPage

```typescript
/** Continuation over the owner's recent sessions; a moved cursor requires restarting. */
listChatSessionPage(scope: TenantScope | WorkspaceScope, query?: ChatSessionPageQuery, options?: RequestOptions): Promise<ChatSessionPage>;
```

### iterateChatSessions

```typescript
/** Live owner-scoped history. Short pages may continue; a stale cursor surfaces its 409. */
iterateChatSessions(scope: TenantScope | WorkspaceScope, query?: ChatSessionPageQuery, options?: RequestOptions): AsyncGenerator<ChatSession>;
```

### listArchivedChatSessions

```typescript
/** Compatibility view of the latest 100 archived sessions. */
listArchivedChatSessions(scope: TenantScope | WorkspaceScope, options?: RequestOptions): Promise<{
    data: ChatSession[];
}>;
```

### setChatSessionArchived

```typescript
setChatSessionArchived(scope: TenantScope | WorkspaceScope, sessionId: string, archived: boolean, options?: RequestOptions): Promise<void>;
```

### getChatSession

```typescript
/** Restore one complete owned conversation without walking recent history pages. */
getChatSession(scope: TenantScope | WorkspaceScope, sessionId: string, options?: RequestOptions): Promise<{
    data: ChatSession;
    archived: boolean;
    revision: string;
    guardedWrites: boolean;
}>;
```

### exportChatSession

```typescript
exportChatSession(scope: TenantScope | WorkspaceScope, sessionId: string, options?: RequestOptions): Promise<ChatExport>;
```

### saveChatSession

```typescript
saveChatSession(scope: TenantScope | WorkspaceScope, sessionId: string, session: ChatSession, options?: RequestOptions): Promise<{
    saved: boolean;
    reference?: string | null;
}>;
```

### saveChatSessionIfCurrent

```typescript
/** Null creates only; a read revision atomically protects an update from stale clients. */
saveChatSessionIfCurrent(scope: TenantScope | WorkspaceScope, sessionId: string, session: ChatSession, expectedRevision: string | null, options?: RequestOptions): Promise<{
    saved: boolean;
    revision: string;
    guardedWrites: true;
}>;
```

### deleteChatSession

```typescript
deleteChatSession(scope: TenantScope | WorkspaceScope, sessionId: string, options?: RequestOptions): Promise<void>;
```

### getProviderAssociation

```typescript
getProviderAssociation(configurationId: string, options?: RequestOptions): Promise<{
    data: {
        id: string;
        name: string;
    } | null;
}>;
```

### getSupplierAssociation

```typescript
getSupplierAssociation(configurationId: string, options?: RequestOptions): Promise<{
    data: {
        id: string;
        name: string;
    } | null;
}>;
```

### associateProvider

```typescript
associateProvider(configurationId: string, providerId: string, expectedRevision: number, options?: RequestOptions): Promise<void>;
```

### associateSupplier

```typescript
associateSupplier(configurationId: string, supplierId: string, expectedRevision: number, options?: RequestOptions): Promise<void>;
```

### createOrdinaryAssetGroup

```typescript
/** Platform-only fixed Ark operation; use getAssetGroupRequest for saved status.
 * Never automatically retry an uncertain upstream creation with a new key.
 */
createOrdinaryAssetGroup(configurationId: string, input: OrdinaryAssetGroupInput, options?: RequestOptions): Promise<{
    data: {
        id: string;
        status: 'dispatching' | 'uncertain' | 'succeeded';
    };
}>;
```

### prepareOrdinaryAssetGroupUpdate

```typescript
/** Encrypt a metadata patch for the saved original group. This never dispatches.
 * Reuse update_id only for the identical patch; omitted fields stay unchanged.
 */
prepareOrdinaryAssetGroupUpdate(configurationId: string, input: OrdinaryAssetGroupUpdateInput, options?: RequestOptions): Promise<{
    data: OrdinaryAssetGroupUpdatePreparation;
}>;
```

### dispatchOrdinaryAssetGroupUpdate

```typescript
/** Explicit one-shot dispatch. Uncertainty must never be retried automatically.
 * Caller cancellation does not cancel claimed work. Both outcomes need read-back.
 */
dispatchOrdinaryAssetGroupUpdate(configurationId: string, updateId: string, scope: TenantScope, options?: RequestOptions): Promise<{
    data: {
        update_id: string;
        status: 'acknowledged' | 'uncertain';
        reconciliation_required: true;
    };
}>;
```

### reconcileOrdinaryAssetGroupUpdate

```typescript
/** Fresh authorized read-back; mismatch and uncertainty preserve the hold. */
reconcileOrdinaryAssetGroupUpdate(configurationId: string, updateId: string, readId: string, scope: TenantScope, options?: RequestOptions): Promise<{
    data: {
        update_id: string;
        status: 'reconciled';
        reconciliation_required: false;
    };
}>;
```

### listOrdinaryAssetGroupUpdates

```typescript
/** Audit only: no retained patch, upstream identities or procurement data. */
listOrdinaryAssetGroupUpdates(configurationId: string, scope: TenantScope, query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: OrdinaryAssetGroupUpdateAudit[];
    next_cursor: string | null;
}>;
```

### deleteOrdinaryAssetGroupUpdatePatch

```typescript
/** Erasure preserves immutable audit, mutation holds and replay protection. */
deleteOrdinaryAssetGroupUpdatePatch(configurationId: string, updateId: string, scope: TenantScope, options?: RequestOptions): Promise<void>;
```

### readOrdinaryAssetGroup

```typescript
/** Platform-only targeted read. A read identity is one-shot; no automatic retry.
 * Caller cancellation does not cancel already claimed upstream work.
 */
readOrdinaryAssetGroup(configurationId: string, input: OrdinaryAssetGroupReadInput, options?: RequestOptions): Promise<{
    data: {
        read_id: string;
        name: string;
        description: string | null;
        created_at: string;
        updated_at: string;
    };
}>;
```

### listOrdinaryAssetGroupReads

```typescript
/** Audit metadata only. Unresolved does not mean an upstream read is running. */
listOrdinaryAssetGroupReads(configurationId: string, scope: TenantScope, query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: Array<{
        read_id: string;
        status: 'unresolved' | 'succeeded' | 'failed';
        started_at: string;
        completed_at: string | null;
        duration_ms: number | null;
        reason: string | null;
    }>;
    next_cursor: string | null;
}>;
```

### getOrdinaryAssetGroupRead

```typescript
/** Saved encrypted result only; never sends an upstream read. */
getOrdinaryAssetGroupRead(configurationId: string, readId: string, scope: TenantScope, options?: RequestOptions): Promise<{
    data: {
        read_id: string;
        name: string;
        description: string | null;
        created_at: string;
        updated_at: string;
    };
}>;
```

### deleteOrdinaryAssetGroupRead

```typescript
deleteOrdinaryAssetGroupRead(configurationId: string, readId: string, scope: TenantScope, options?: RequestOptions): Promise<void>;
```

### listOrdinaryAssets

```typescript
/** One-shot page; continuation uses a retained parent identity, never a raw cursor. */
listOrdinaryAssets(configurationId: string, input: OrdinaryAssetListingInput, options?: RequestOptions): Promise<{
    data: OrdinaryAssetListing;
}>;
```

### lookupOrdinaryAsset

```typescript
/** Audit only; unresolved does not imply running or permit an upstream replay. */
/** Platform-only one-shot lookup from a retained page. Never automatically retried. */
lookupOrdinaryAsset(configurationId: string, input: OrdinaryAssetLookupInput, options?: RequestOptions): Promise<{
    data: {
        lookup_id: string;
        status: 'succeeded';
        asset_status: 'Active' | 'Processing' | 'Failed';
    };
}>;
```

### getOrdinaryAssetLookupResult

```typescript
/** Durable operational audit only; missing completion remains unresolved. */
/** Saved content only; never sends another upstream lookup. */
getOrdinaryAssetLookupResult(configurationId: string, scope: TenantScope, lookupId: string, options?: RequestOptions): Promise<{
    data: OrdinaryAssetLookupResult;
}>;
```

### deleteOrdinaryAssetLookupResult

```typescript
/** Erases retained content; immutable operational history remains. */
deleteOrdinaryAssetLookupResult(configurationId: string, scope: TenantScope, lookupId: string, options?: RequestOptions): Promise<void>;
```

### listOrdinaryAssetLookups

```typescript
listOrdinaryAssetLookups(configurationId: string, scope: TenantScope, query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: OrdinaryAssetLookupAudit[];
    next_cursor: string | null;
}>;
```

### listOrdinaryAssetListings

```typescript
listOrdinaryAssetListings(configurationId: string, scope: TenantScope, query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: OrdinaryAssetListingAudit[];
    next_cursor: string | null;
}>;
```

### getOrdinaryAssetListing

```typescript
/** Recovers retained encrypted content without an upstream listing call. */
getOrdinaryAssetListing(configurationId: string, listingId: string, scope: TenantScope, options?: RequestOptions): Promise<{
    data: OrdinaryAssetListing;
}>;
```

### deleteOrdinaryAssetListing

```typescript
deleteOrdinaryAssetListing(configurationId: string, listingId: string, scope: TenantScope, options?: RequestOptions): Promise<void>;
```

### prepareOrdinaryAssetGroupDeletionConsent

```typescript
/** Records explicit cascading-deletion consent; never dispatches deletion. */
prepareOrdinaryAssetGroupDeletionConsent(configurationId: string, input: OrdinaryAssetGroupDeletionConsentInput, options?: RequestOptions): Promise<{
    data: {
        consent_id: string;
        prepared: true;
        dispatch_available: false;
    };
}>;
```

### dispatchOrdinaryAssetGroupDeletion

```typescript
/** Irreversible one-shot deletion; never automatically retries uncertain outcomes. */
dispatchOrdinaryAssetGroupDeletion(configurationId: string, scope: TenantScope, consentId: string, options?: RequestOptions): Promise<{
    data: {
        consent_id: string;
        status: 'acknowledged' | 'uncertain';
        reconciliation_required: true;
    };
}>;
```

### getOrdinaryAssetGroupDeletionConsent

```typescript
/** Consent status is descriptive; it never establishes current dispatch rights. */
getOrdinaryAssetGroupDeletionConsent(configurationId: string, scope: TenantScope, consentId: string, options?: RequestOptions): Promise<{
    data: OrdinaryAssetGroupDeletionConsentStatus;
}>;
```

### revokeOrdinaryAssetGroupDeletionConsent

```typescript
/** Idempotent local revocation; it does not erase claims or cancel dispatched work. */
revokeOrdinaryAssetGroupDeletionConsent(configurationId: string, scope: TenantScope, consentId: string, options?: RequestOptions): Promise<void>;
```

### createAssetOperationAuthorization

```typescript
createAssetOperationAuthorization(configurationId: string, input: AssetOperationAuthorizationInput, options?: RequestOptions): Promise<{
    data: {
        id: string;
        operation: 'CreateAssetGroup' | 'GetAssetGroup' | 'ListAssets' | 'GetAsset' | 'UpdateAssetGroup' | 'DeleteAssetGroup' | 'CreateAsset';
        dispatch_available: false;
    };
}>;
```

### listAssetOperationAuthorizations

```typescript
listAssetOperationAuthorizations(configurationId: string, query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: AssetOperationAuthorization[];
    next_cursor: string | null;
}>;
```

### revokeAssetOperationAuthorization

```typescript
revokeAssetOperationAuthorization(configurationId: string, authorizationId: string, options?: RequestOptions): Promise<void>;
```

### getAssetManagementConfiguration

```typescript
getAssetManagementConfiguration(configurationId: string, options?: RequestOptions): Promise<{
    data: AssetManagementConfiguration | null;
}>;
```

### revokeAssetManagement

```typescript
revokeAssetManagement(configurationId: string, input: {
    expected_revision: number;
    erase_history?: boolean;
    confirm_erase?: boolean;
}, options?: RequestOptions): Promise<{
    data: {
        revision: number;
        configured: false;
        dispatch_available: false;
        erased_revisions: number;
    };
}>;
```

### configureAssetManagement

```typescript
configureAssetManagement(configurationId: string, input: AssetManagementConfigurationInput, options?: RequestOptions): Promise<{
    data: AssetManagementConfiguration;
}>;
```

### assignPersonalCredentialOwner

```typescript
/** @deprecated Current installations reject assignment. Use account credit policies. */
assignPersonalCredentialOwner(configurationId: string, organizationId: string, expectedRevision: number, options?: RequestOptions): Promise<{
    assigned: boolean;
}>;
```

### listGatewayActivity

```typescript
listGatewayActivity(scope: TenantScope, query?: GatewayActivityQuery, options?: RequestOptions): Promise<GatewayActivityPage>;
```

### exportGatewayActivity

```typescript
/** Customer-safe CSV; HTTP 413 rejects oversized ranges without a partial file. */
exportGatewayActivity(scope: TenantScope, query?: GatewayActivityExportQuery, options?: RequestOptions): Promise<string>;
```

### getRequestGuardrailDecision

```typescript
/** Missing historical/denied attribution stays null; this does not claim content inspection. */
getRequestGuardrailDecision(scope: TenantScope, attemptId: string, options?: RequestOptions): Promise<{
    data: RequestGuardrailDecision | null;
}>;
```

### getGuardrailDetectorDescription

```typescript
/** Installation-only disclosure; declarations are not verified processing guarantees. */
getGuardrailDetectorDescription(detector: string, options?: RequestOptions): Promise<GuardrailDetectorDescription>;
```

### previewGuardrailDetector

```typescript
/** Explicit external processing consent; no policy activation or customer billing. */
previewGuardrailDetector(detector: string, input: GuardrailDetectorPreviewInput, options?: RequestOptions): Promise<GuardrailDetectorPreviewResult>;
```

### listWorkspaceDetectors

```typescript
/** Declared processing conditions for deployment-authorized workspace detectors. */
listWorkspaceDetectors(scope: TenantScope, options?: RequestOptions): Promise<{
    data: WorkspaceDetectorDescription[];
}>;
```

### listWorkspaceMediaDetectors

```typescript
/** Declared audio/video processing conditions only; performs no inspection or activation. */
listWorkspaceMediaDetectors(scope: TenantScope, options?: RequestOptions): Promise<{
    data: WorkspaceMediaDetectorDescription[];
}>;
```

### listWorkspaceImageDetectors

```typescript
/** Image disclosure is separate from text consent; policy activation remains unavailable. */
listWorkspaceImageDetectors(scope: TenantScope, options?: RequestOptions): Promise<{
    data: WorkspaceImageDetectorDescription[];
}>;
```

### previewWorkspaceImageDetector

```typescript
/** Explicit image consent for a synthetic test; does not save or activate a policy. */
previewWorkspaceImageDetector(scope: TenantScope, detector: string, input: ImageDetectorPreviewInput, options?: RequestOptions): Promise<ImageDetectorPreviewResult>;
```

### listInputDetectorDecisions

```typescript
/** Metadata-only required input decisions, including pre-admission denials. */
listInputDetectorDecisions(scope: TenantScope, options?: RequestOptions): Promise<{
    data: Array<{
        detector: string;
        configuration_fingerprint: string;
        stage: 'input';
        coverage: 'local_text';
        enforcer_version: 'external-input-v1';
        outcome: 'clear' | 'matched' | 'indeterminate';
        reason: string;
        elapsed_ms: number;
        key_name: string;
        workspace_revision: number | null;
        key_policy_revision: number | null;
        key_assignment_revision: number | null;
        recorded_at: string;
    }>;
    coverage: 'latest_100_input_detector_decisions';
}>;
```

### listGuardrailPreparationDenials

```typescript
/** Latest 100 pre-admission access denials; excludes content and dispatch-time race denials. */
listGuardrailPreparationDenials(scope: TenantScope, options?: RequestOptions): Promise<{
    data: GuardrailPreparationDenial[];
    coverage: 'latest_100_preparation_denials';
}>;
```

### listGuardrailDispatchDenials

```typescript
/** Recorded policy exceptions only; eligibility status denials remain outside coverage. */
listGuardrailDispatchDenials(scope: TenantScope, options?: RequestOptions): Promise<{
    data: Array<{
        stage: 'dispatch' | 'batch_admission';
        outcome: 'blocked';
        coverage: 'model_provider_access' | 'policy_binding';
        reason: 'access_denied' | 'input_binding_missing' | 'policy_changed';
        key_name: string;
        workspace_policy_name: string | null;
        key_policy_name: string | null;
        workspace_revision: number | null;
        key_policy_revision: number | null;
        key_assignment_revision: number | null;
        recorded_at: string;
    }>;
    coverage: 'latest_100_dispatch_policy_exceptions';
}>;
```

### getRequestPayload

```typescript
getRequestPayload(scope: TenantScope, attemptId: string, options?: RequestOptions): Promise<{
    data: RequestPayload | null;
}>;
```

### listAssetGroupRequests

```typescript
/** Local request discovery only; does not query upstream or establish asset readiness. */
listAssetGroupRequests(scope: TenantScope, query?: {
    after?: string;
    limit?: number;
}, options?: RequestOptions): Promise<{
    data: Array<{
        id: string;
        name: string | null;
        status: 'prepared' | 'dispatching' | 'uncertain' | 'succeeded';
        created_at: string;
        request_content_status: 'retained' | 'deleted' | 'expired';
    }>;
    next_cursor: string | null;
}>;
```

### getAssetGroupRequest

```typescript
getAssetGroupRequest(scope: TenantScope, intentId: string, options?: RequestOptions): Promise<{
    data: {
        status: 'prepared' | 'dispatching' | 'uncertain' | 'succeeded';
        created_at: string;
        request_content_status: 'retained' | 'deleted' | 'expired';
        request: {
            name: string;
            description: string | null;
        } | null;
        dispatch?: {
            outcome: 'succeeded' | 'uncertain';
            reason: 'invalid_configuration' | 'destination_rejected' | 'upstream_uncertain' | 'timeout' | null;
            duration_ms: number;
        } | null;
    } | null;
}>;
```

### deleteAssetGroupRequest

```typescript
deleteAssetGroupRequest(scope: TenantScope, intentId: string, options?: RequestOptions): Promise<void>;
```

### deleteRequestPayload

```typescript
deleteRequestPayload(scope: TenantScope, attemptId: string, options?: RequestOptions): Promise<void>;
```

### listWorkspaceAssets

```typescript
/** Lists durable local materials, not qualified Provider assets. */
listWorkspaceAssets(scope: TenantScope | WorkspaceScope, page?: WorkspaceAssetPageOptions, options?: RequestOptions): Promise<WorkspaceAssetPage>;
```

### getWorkspaceAsset

```typescript
getWorkspaceAsset(scope: TenantScope | WorkspaceScope, assetId: string, options?: RequestOptions): Promise<{
    data: WorkspaceAsset;
}>;
```

### uploadWorkspaceAsset

```typescript
/** Upload does not authorize inspection, Provider ingestion or generation. */
uploadWorkspaceAsset(scope: TenantScope | WorkspaceScope, input: {
    name: string;
    contentType: string;
    bytes: Uint8Array;
}, options?: RequestOptions): Promise<{
    data: WorkspaceAsset;
}>;
```

### renameWorkspaceAsset

```typescript
renameWorkspaceAsset(scope: TenantScope | WorkspaceScope, assetId: string, input: {
    name: string;
    expected_revision: string;
}, options?: RequestOptions): Promise<{
    data: WorkspaceAsset;
}>;
```

### deleteWorkspaceAsset

```typescript
deleteWorkspaceAsset(scope: TenantScope | WorkspaceScope, assetId: string, expectedRevision?: string, options?: RequestOptions): Promise<void>;
```

### downloadWorkspaceAsset

```typescript
downloadWorkspaceAsset(scope: TenantScope | WorkspaceScope, assetId: string, options?: RequestOptions): Promise<ArrayBuffer>;
```
