---
title: "ChatCompletionResponse"
description: "Generated TypeScript declaration for ChatCompletionResponse"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ChatCompletionResponse = {
    id: string;
    object: string;
    model: string;
    choices: Array<{
        index: number;
        message: ChatMessage & {
            tool_calls?: ChatToolCall[];
            refusal?: string | null;
            reasoning?: string | null;
            reasoning_content?: string | null;
            reasoning_details?: unknown[];
        };
        finish_reason: string | null;
    }>;
    usage?: ChatCompletionUsage;
};
```
