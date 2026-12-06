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
    cost?: number;
    prompt_tokens_details?: Record<string, unknown>;
    completion_tokens_details?: Record<string, unknown>;
    [key: string]: unknown;
};
```
