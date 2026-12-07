---
title: "ImageGenerationResponse"
description: "Generated TypeScript declaration for ImageGenerationResponse"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ImageGenerationResponse = {
    created: number;
    model?: string;
    data: Array<{
        b64_json?: string;
        url?: string;
        revised_prompt?: string;
        [key: string]: unknown;
    }>;
    usage?: {
        input_tokens?: number;
        output_tokens?: number;
        total_tokens?: number;
        cost?: number;
        cost_currency?: string;
        niu_cost?: NiuUsageCost;
        [key: string]: unknown;
    };
    [key: string]: unknown;
};
```
