---
title: "ProviderSettlementInput"
description: "Generated TypeScript declaration for ProviderSettlementInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderSettlementInput = {
    idempotency_key: string;
    payment_reference: string;
    attempt_ids?: string[];
    currency?: string;
    from_ms?: number;
    cutoff_ms?: number;
    amount_nanos?: string;
};
```
