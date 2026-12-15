---
title: "SystemOneResponse"
description: "Generated TypeScript declaration for SystemOneResponse"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type SystemOneResponse = {
    id?: string;
    model?: string;
    answers?: Record<string, SystemOneAnswer>;
    usage?: {
        prompt_tokens?: number;
        completion_tokens?: number;
        total_tokens?: number;
        input_tokens?: number;
        output_tokens?: number;
        cost?: number;
        cost_currency?: string;
        niu_cost?: NiuUsageCost;
        [key: string]: unknown;
    };
    [key: string]: unknown;
};
```
