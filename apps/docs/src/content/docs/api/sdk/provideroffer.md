---
title: "ProviderOffer"
description: "Generated TypeScript declaration for ProviderOffer"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
/** `qualified` is a compatibility readiness field, not proof of evidence review or live access. */
export type ProviderOffer = {
    purchase_request_fee_nanos?: string;
    context_tiers?: ContextPriceTier[];
    id: string;
    model_alias: string;
    public_model_id?: string | null;
    revision: string;
    active: boolean;
    qualified: boolean;
    route_ready: boolean;
    route_configured_enabled?: boolean;
    upstream_isolated?: boolean;
    health_issue?: string | null;
    cached_prompt_rate?: string | null;
    reasoning_completion_rate?: string | null;
    cache_write_prompt_rate?: string | null;
} & ({
    rate_kind?: 'text';
    currency: string;
    prompt_rate: string;
    completion_rate: string;
} | {
    rate_kind: 'media';
    currency: null;
    prompt_rate: null;
    completion_rate: null;
});
```
