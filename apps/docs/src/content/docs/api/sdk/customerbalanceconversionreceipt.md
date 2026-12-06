---
title: "CustomerBalanceConversionReceipt"
description: "Generated TypeScript declaration for CustomerBalanceConversionReceipt"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
/** Immutable audited receipt returned by convertCustomerBalance and listCustomerBalanceConversions. */
export type CustomerBalanceConversionReceipt = {
    id: string;
    organization_id: string;
    source_currency: string;
    target_currency: string;
    source_amount_nanos: string;
    target_amount_nanos: string;
    exchange_rate: string;
    reason: string;
    idempotency_key: string;
    debit_entry_id: string;
    credit_entry_id: string;
    source_balance_after_nanos?: string;
    target_balance_after_nanos?: string;
    created_at: string;
};
```
