---
title: "ProviderProbeExpense"
description: "Generated TypeScript declaration for ProviderProbeExpense"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderProbeExpense = {
    id: string;
    job_id: string;
    job_kind: string;
    job_status: string;
    vendor_revision: number;
    model_alias: string;
    upstream_model: string;
    currency: string;
    reserved_bound_nanos: string;
    actual_cost_nanos: string | null;
    settlement_status: 'reconciliation_required' | 'settled' | 'released_not_executed';
    client_request_id: string | null;
    receipt_sha256: string | null;
    created_at: string;
    settled_at: string | null;
};
```
