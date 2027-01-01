---
title: "ProbeVendorModelHealthInput"
description: "Generated TypeScript declaration for ProbeVendorModelHealthInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProbeVendorModelHealthInput = {
    /** Revision of the one explicitly named model. expected_revision refers to the credential. */
    expected_model_revision?: number;
    aliases?: string[];
    limit?: number;
    expected_revision?: number;
    probe_budget_authorized: boolean;
    probe_budget_currency?: 'USD' | 'CNY';
    probe_budget_cap_nanos?: number;
    idempotency_key: string;
};
```
