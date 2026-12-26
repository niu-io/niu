---
title: "VerifyProviderCredentialInput"
description: "Generated TypeScript declaration for VerifyProviderCredentialInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type VerifyProviderCredentialInput = {
    upstream_models?: string[];
    expected_revision: number;
    probe_budget_authorized?: boolean;
    probe_budget_currency?: 'USD' | 'CNY';
    probe_budget_cap_nanos?: number;
    auto_publish_standard_price?: boolean;
    retail_publication_consent?: boolean;
    auto_publish_retail_margin_bps?: number;
    idempotency_key?: string;
};
```
