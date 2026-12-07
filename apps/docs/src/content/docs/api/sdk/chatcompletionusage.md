---
title: "ChatCompletionUsage"
description: "Generated TypeScript declaration for ChatCompletionUsage"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ChatCompletionUsage = {
    prompt_tokens: number;
    completion_tokens: number;
    total_tokens?: number;
    /** Present on USD deployments for OpenRouter ecosystem compatibility; omitted on non-USD deployments. */
    cost?: number;
    /** Explicit ISO currency code for the customer charge (always present when billed). */
    cost_currency?: string;
    /** Explicit currency-tagged customer charge breakdown ({ amount, amount_nanos, currency }). */
    niu_cost?: NiuUsageCost;
    prompt_tokens_details?: Record<string, unknown>;
    completion_tokens_details?: Record<string, unknown>;
    [key: string]: unknown;
};
```
