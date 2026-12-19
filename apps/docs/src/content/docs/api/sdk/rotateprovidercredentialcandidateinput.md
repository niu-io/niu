---
title: "RotateProviderCredentialCandidateInput"
description: "Generated TypeScript declaration for RotateProviderCredentialCandidateInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type RotateProviderCredentialCandidateInput = {
    api_key: string;
    expected_revision: number;
    candidate_account_scope_key?: string;
    probe_budget_authorized?: boolean;
    probe_budget_currency?: 'USD' | 'CNY';
    probe_budget_cap_nanos?: number;
    idempotency_key?: string;
};
```
