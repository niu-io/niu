---
title: "ProviderCredentialPauseImpact"
description: "Generated TypeScript declaration for ProviderCredentialPauseImpact"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderCredentialPauseImpact = {
    vendor_id: string;
    vendor_name: string;
    vendor_revision: number;
    enabled: boolean;
    identity: VendorCredentialIdentity | null;
    affected_models: Array<{
        alias: string;
        upstream_model: string;
        remaining_healthy_sources: number;
        active_offers: number;
        loses_all_coverage: boolean;
    }>;
    affected_model_count: number;
    models_losing_all_coverage: number;
};
```
