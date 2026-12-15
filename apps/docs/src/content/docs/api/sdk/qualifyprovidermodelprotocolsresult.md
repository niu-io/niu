---
title: "QualifyProviderModelProtocolsResult"
description: "Generated TypeScript declaration for QualifyProviderModelProtocolsResult"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type QualifyProviderModelProtocolsResult = {
    job_id: string;
    replayed: boolean;
    vendor_id: string;
    alias: string;
    upstream_model: string;
    currency: string;
    probe_payer: 'platform' | 'owner_account';
    probe_budget_cap_nanos: number;
    reserved_bound_nanos: number;
    actual_cost_nanos: number | null;
    has_uncertain_expense: boolean;
    applied: boolean;
    model_revision: number;
    results: {
        messages?: NativeProtocolQualificationOutcome;
        responses?: NativeProtocolQualificationOutcome;
    };
    capabilities: Record<string, unknown>;
};
```
