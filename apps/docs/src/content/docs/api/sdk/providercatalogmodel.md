---
title: "ProviderCatalogModel"
description: "Generated TypeScript declaration for ProviderCatalogModel"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderCatalogModel = {
    /** Public text rates before agreements, in nanounits per million tokens. */
    openrouter_text_price?: ProviderCatalogModel['public_text_price'];
    public_text_price?: {
        source: string;
        currency: string;
        bands: ContextPriceTier[];
        effective_until_epoch?: number | null;
        write_ceiling: boolean;
    };
    id: string;
    name: string;
    context_length: number | null;
    catalog: ProviderCatalogMetadata;
};
```
