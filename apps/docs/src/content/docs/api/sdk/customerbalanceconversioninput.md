---
title: "CustomerBalanceConversionInput"
description: "Generated TypeScript declaration for CustomerBalanceConversionInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
/** Atomic cross-currency balance conversion request; retain idempotency_key on retries. */
export type CustomerBalanceConversionInput = {
    source_currency: string;
    target_currency: string;
    source_amount_nanos?: string | null;
    exchange_rate: string;
    reason: string;
    idempotency_key: string;
};
```
