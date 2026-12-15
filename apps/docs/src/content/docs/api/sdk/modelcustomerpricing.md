---
title: "ModelCustomerPricing"
description: "Generated TypeScript declaration for ModelCustomerPricing"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ModelCustomerPricing = {
    pricing_source?: 'workspace' | 'platform';
    promotion_scope?: 'global' | 'customer' | null;
    selected_at?: string;
    price_version?: string;
    currency?: string;
    unit?: 'nanounits_per_million_tokens' | (string & {});
    context_tiers?: ContextPriceTier[];
    prompt_rate?: string;
    completion_rate?: string;
    prompt_per_million?: string;
    completion_per_million?: string;
    cached_prompt_rate?: string | null;
    cached_prompt_per_million?: string;
    cached_prompt_rate_source?: 'explicit' | 'inherits_prompt';
    reasoning_completion_rate?: string | null;
    reasoning_completion_per_million?: string;
    reasoning_completion_rate_source?: 'explicit' | 'inherits_completion';
    cache_write_prompt_rate?: string | null;
    cache_write_prompt_per_million?: string;
    cache_write_prompt_rate_source?: 'explicit' | 'inherits_prompt';
    minimum_charge_nanos?: string;
    minimum_charge?: string;
    request_fee_nanos?: string;
    request_fee?: string;
    [key: string]: unknown;
};
```
