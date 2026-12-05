---
title: "Model"
description: "Generated TypeScript declaration for Model"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type Model = {
    id: string;
    object: 'model' | string;
    created?: number;
    owned_by?: string;
    callable?: boolean;
    capabilities?: Record<string, unknown>;
    context_length?: number | null;
    max_output_tokens?: number | null;
    customer_pricing?: ModelCustomerPricing | null;
    customer_unit_pricing?: Record<string, unknown> | null;
};
```
