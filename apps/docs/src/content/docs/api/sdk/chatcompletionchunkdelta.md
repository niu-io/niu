---
title: "ChatCompletionChunkDelta"
description: "Generated TypeScript declaration for ChatCompletionChunkDelta"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ChatCompletionChunkDelta = {
    role?: ChatMessage['role'] | (string & {});
    content?: string | null;
    refusal?: string | null;
    reasoning?: string | null;
    reasoning_content?: string | null;
    reasoning_details?: unknown[];
    tool_calls?: Array<{
        index: number;
        id?: string;
        type?: 'function';
        function?: {
            name?: string;
            arguments?: string;
        };
    }>;
    images?: Array<Record<string, unknown>>;
    [key: string]: unknown;
};
```
