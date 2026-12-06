---
title: "MessagesContentBlockDelta"
description: "Generated TypeScript declaration for MessagesContentBlockDelta"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type MessagesContentBlockDelta = {
    type: 'text_delta';
    text: string;
} | {
    type: 'input_json_delta';
    partial_json: string;
} | {
    type: 'thinking_delta';
    thinking: string;
} | {
    type: 'signature_delta';
    signature: string;
} | {
    type: string & {};
    [key: string]: unknown;
};
```
