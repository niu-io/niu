---
title: "ModelRoutePool"
description: "Generated TypeScript declaration for ModelRoutePool"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ModelRoutePool = {
    provider_managed?: boolean;
    alias: string;
    display_name?: string | null;
    description?: string | null;
    slug?: string;
    organization_id: string | null;
    project_id?: string | null;
    public_catalog?: boolean;
    billing_mode?: ModelRoutePoolBillingMode;
    enabled: boolean;
    revision: number;
    candidates: ModelRoutePoolCandidate[];
    rules?: ModelRoutePoolRule[];
    default_action?: ModelRoutePoolDefaultAction;
    selling_price_ready?: boolean;
    callable_status?: 'ready' | 'missing_selling_price' | 'no_active_candidates' | 'disabled';
};
```
