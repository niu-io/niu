---
title: "NiuUsageCost"
description: "Generated TypeScript declaration for NiuUsageCost"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type NiuUsageCost = {
    /** Customer-billed amount in the stated currency as a JSON number. */
    amount: number;
    /** Exact integer customer-billed nanounits (1e-9 of currency unit) as a decimal string. */
    amount_nanos: string;
    /** ISO currency code of the customer charge (e.g. 'USD', 'CNY'). */
    currency: string;
};
```
