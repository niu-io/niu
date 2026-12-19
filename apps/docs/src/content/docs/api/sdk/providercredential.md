---
title: "ProviderCredential"
description: "Generated TypeScript declaration for ProviderCredential"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderCredential = {
    id: string;
    name: string;
    adapter: string;
    api_base: string;
    enabled: boolean;
    revision: number;
    has_credential: boolean;
    cooling_down?: boolean;
    cooldown_until?: string | null;
    owner_funded: boolean;
    access_scope: 'commercial' | 'personal' | 'internal';
    supplier: {
        id: string;
        name: string;
    } | null;
    identity?: VendorCredentialIdentity | null;
};
```
