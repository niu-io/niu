---
title: "PlatformPricingHealthPendingSource"
description: "Generated TypeScript declaration for PlatformPricingHealthPendingSource"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type PlatformPricingHealthPendingSource = {
    route?: string | null;
    vendor_id?: string | null;
    provider?: string | null;
    provider_id?: string | null;
    key_short_label?: string | null;
    key_last4?: string | null;
    same_last4_disambiguator?: number | null;
    account_scope_key?: string | null;
    pricing_wait_status: 'awaiting_official_reference' | 'missing_agreement';
    pricing_observed_at?: string | null;
    next_check_at?: string | null;
};
```
