---
title: "CustomerUnitPurchaseRefundReceiptInput"
description: "Generated TypeScript declaration for CustomerUnitPurchaseRefundReceiptInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type CustomerUnitPurchaseRefundReceiptInput = {
    external_channel?: string | null;
    external_reference: string;
    note?: string | null;
    expected_revision: string;
    idempotency_key: string;
};
```
