---
title: "ProviderCredentialOnboardingState"
description: "Generated TypeScript declaration for ProviderCredentialOnboardingState"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderCredentialOnboardingState = {
    vendor: Omit<ProviderCredential, 'supplier'>;
    identity: VendorCredentialIdentity | null;
    latest_job: VendorOnboardingJob | null;
    active_rotation: VendorOnboardingJob | null;
    recent_jobs: VendorOnboardingJob[];
    models: VendorModelReadinessRecord[];
    probe_expenses: PlatformProbeExpenseRecord[];
    active_offers_count: number;
    configured_offers_count?: number;
    isolated_offers_count?: number;
};
```
