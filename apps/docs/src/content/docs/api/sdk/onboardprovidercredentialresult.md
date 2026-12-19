---
title: "OnboardProviderCredentialResult"
description: "Generated TypeScript declaration for OnboardProviderCredentialResult"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type OnboardProviderCredentialResult = {
    deduplicated: boolean;
    vendor: Omit<ProviderCredential, 'supplier'>;
    identity: VendorCredentialIdentity;
    provider_id: string | null;
    provider_slug: string | null;
    provider_name: string | null;
    job: VendorOnboardingJob | null;
};
```
