---
title: "ProviderCredentialCreateInput"
description: "Generated TypeScript declaration for ProviderCredentialCreateInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
/** Write-only secret input; creation does not establish upstream or commercial qualification. */
export type ProviderCredentialCreateInput = {
    name: string;
    adapter: 'openrouter' | 'openai' | 'anthropic' | 'gemini' | 'ark';
    api_base: string;
    api_key: string;
    enabled?: boolean;
    create_supplier?: boolean;
    supplier_id?: string;
    /** @deprecated Omit this legacy field on shared Provider connections. */
    personal_organization_id?: string;
    /** @deprecated Omit this legacy field. New connections are shared. */
    access_scope?: 'personal' | 'internal';
};
```
