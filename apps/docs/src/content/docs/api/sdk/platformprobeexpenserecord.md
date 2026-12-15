---
title: "PlatformProbeExpenseRecord"
description: "Generated TypeScript declaration for PlatformProbeExpenseRecord"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type PlatformProbeExpenseRecord = {
    id: string;
    job_id: string;
    vendor_id: string;
    provider_id: string | null;
    vendor_revision: number;
    model_alias: string;
    upstream_model: string;
    payer: 'platform' | 'owner_account';
    currency: string;
    reserved_bound_nanos: number;
    actual_cost_nanos: number | null;
    prompt_tokens: number | null;
    cached_input_tokens: number | null;
    completion_tokens: number | null;
    reasoning_tokens: number | null;
    settlement_status: 'settled' | 'reconciliation_required' | 'released_not_executed';
    created_at: string;
    settled_at: string | null;
};
```
