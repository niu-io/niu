---
title: "ProviderProbeReconciliation"
description: "Generated TypeScript declaration for ProviderProbeReconciliation"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderProbeReconciliation = {
    id: string;
    job_id: string;
    settlement_status: 'settled' | 'released_not_executed';
    currency: string;
    actual_cost_nanos: string;
    receipt_sha256: string;
    replayed: boolean;
};
```
