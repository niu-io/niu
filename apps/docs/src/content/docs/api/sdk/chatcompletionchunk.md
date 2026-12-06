---
title: "ChatCompletionChunk"
description: "Generated TypeScript declaration for ChatCompletionChunk"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ChatCompletionChunk = {
    id?: string;
    object?: 'chat.completion.chunk' | (string & {});
    created?: number;
    model?: string;
    system_fingerprint?: string | null;
    choices: Array<{
        index?: number;
        delta: ChatCompletionChunkDelta;
        finish_reason?: string | null;
        logprobs?: unknown;
        [key: string]: unknown;
    }>;
    usage?: ChatCompletionUsage | null;
    [key: string]: unknown;
};
```
