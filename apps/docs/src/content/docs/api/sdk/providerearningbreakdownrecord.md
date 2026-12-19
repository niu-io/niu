---
title: "ProviderEarningBreakdownRecord"
description: "Generated TypeScript declaration for ProviderEarningBreakdownRecord"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderEarningBreakdownRecord = {
    attempt_id: string;
    provider_id: string;
    vendor_id: string | null;
    vendor_revision: number | null;
    account_scope_key: string | null;
    model_alias: string;
    offer_revision_id: string;
    agreement_id: string | null;
    agreement_revision: number | null;
    currency: string;
    timezone: string;
    applied_time_band: string;
    context_minimum_input_tokens: number | null;
    reserved_bound_nanos: number | null;
    base_unadjusted_nanos: number | null;
    settled_payable_nanos: number | null;
    settlement_certainty: 'verified' | 'pending_reconciliation' | 'uncertain';
    supported_dimensions: Array<Record<string, unknown>>;
    unsupported_dimensions: Array<Record<string, unknown>>;
    reconciliation_status: 'not_required' | 'pending_reconciliation' | 'reconciled' | 'disputed';
    reconciled_amount_nanos: number | null;
    variance_nanos: number | null;
    variance_reason: string | null;
    reconciled_by_kind: 'installation' | 'operator' | null;
    reconciled_by_id: string | null;
    reconciled_at: string | null;
    computation_tree: Record<string, unknown>;
    created_at: string;
};
```
