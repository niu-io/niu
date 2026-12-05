---
title: "MessagesStreamEvent"
description: "Generated TypeScript declaration for MessagesStreamEvent"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type MessagesStreamEvent = {
    type: 'message_start';
    message: MessagesResponse;
    [key: string]: unknown;
} | {
    type: 'content_block_start';
    index: number;
    content_block: MessagesContentBlock | Record<string, unknown>;
    [key: string]: unknown;
} | {
    type: 'content_block_delta';
    index: number;
    delta: MessagesContentBlockDelta;
    [key: string]: unknown;
} | {
    type: 'content_block_stop';
    index: number;
    [key: string]: unknown;
} | {
    type: 'message_delta';
    delta: {
        stop_reason?: MessagesStopReason | null;
        stop_sequence?: string | null;
        [key: string]: unknown;
    };
    usage?: Partial<MessagesResponse['usage']> & {
        [key: string]: unknown;
    };
    [key: string]: unknown;
} | {
    type: 'message_stop';
    [key: string]: unknown;
} | {
    type: 'ping';
    [key: string]: unknown;
} | {
    type: string & {};
    [key: string]: unknown;
};
```
