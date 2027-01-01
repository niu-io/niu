---
title: "OnboardProviderCredentialInput"
description: "Generated TypeScript declaration for OnboardProviderCredentialInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type OnboardProviderCredentialInput = {
    preset_id?: string;
    provider_id?: string;
    name?: string;
    key_alias?: string;
    adapter?: 'openrouter' | 'openai' | 'anthropic' | 'gemini' | 'ark';
    api_base?: string;
    api_key: string;
    account_scope_key?: string;
    probe_budget_authorized?: boolean;
    probe_budget_currency?: 'USD' | 'CNY';
    probe_budget_cap_nanos?: number;
    auto_publish_standard_price?: boolean;
    retail_publication_consent?: boolean;
    auto_publish_retail_margin_bps?: number;
    idempotency_key?: string;
    /** @deprecated Omit this legacy field. A direct owner is rejected before saving the key. */
    personal_organization_id?: string;
    /** Omit or specify commercial. Shared Provider onboarding rejects legacy direct account scopes. */
    access_scope?: 'commercial' | 'personal' | 'internal';
};
```
