---
title: "ProviderProbeReceipt"
description: "Generated TypeScript declaration for ProviderProbeReceipt"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProviderProbeReceipt = Pick<ProviderProbeExpense, 'job_id' | 'vendor_revision' | 'model_alias' | 'upstream_model' | 'currency'> & {
    client_request_id: string;
    provider_request_id_sha256: string;
    receipt_sha256: string;
    provider_confirmed: true;
} & ({
    outcome: 'executed';
    actual_cost_nanos: string;
    usage: {
        prompt_tokens: number;
        cached_input_tokens: number;
        cache_write_tokens: number;
        completion_tokens: number;
        reasoning_tokens: number;
    };
} | {
    outcome: 'not_executed';
    actual_cost_nanos: '0';
    usage: null;
});
```
