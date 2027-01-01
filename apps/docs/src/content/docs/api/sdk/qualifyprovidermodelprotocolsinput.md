---
title: "QualifyProviderModelProtocolsInput"
description: "Generated TypeScript declaration for QualifyProviderModelProtocolsInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type QualifyProviderModelProtocolsInput = {
    /** Credential revision. expected_revision refers to the saved model. A protocol_apply_conflict means checks ran without applying the new capabilities. Review expenses before authorizing another job. */
    expected_vendor_revision?: number;
    probe_budget_currency?: 'USD' | 'CNY';
    alias: string;
    protocols?: NativeProtocolKind[];
    apply_verified?: boolean;
    expected_revision?: number;
    probe_budget_authorized: boolean;
    probe_budget_cap_nanos?: number;
    idempotency_key: string;
};
```
