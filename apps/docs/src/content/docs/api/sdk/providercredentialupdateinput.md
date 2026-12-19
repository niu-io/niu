---
title: "ProviderCredentialUpdateInput"
description: "Generated TypeScript declaration for ProviderCredentialUpdateInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderCredentialUpdateInput = {
    name: string;
    api_base: string;
    enabled: boolean;
    expected_revision: number;
    /** Omit for metadata updates. Only allowed when attaching a key to a credential-less connection (`has_credential=false`); active connections MUST use `rotateProviderCredential` (`POST /rotate`). */
    api_key?: string;
};
```
