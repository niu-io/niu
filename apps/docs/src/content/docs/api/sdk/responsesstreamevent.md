---
title: "ResponsesStreamEvent"
description: "Generated TypeScript declaration for ResponsesStreamEvent"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ResponsesStreamEvent = {
    type: 'response.created';
    response: ResponsesResponse;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.in_progress';
    response: ResponsesResponse;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.completed';
    response: ResponsesResponse;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.incomplete';
    response: ResponsesResponse;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.output_item.added';
    output_index: number;
    item: ResponsesMessage | ResponsesReasoning | ResponsesFunctionCall | Record<string, unknown>;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.output_item.done';
    output_index: number;
    item: ResponsesMessage | ResponsesReasoning | ResponsesFunctionCall | Record<string, unknown>;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.content_part.added';
    item_id?: string;
    output_index: number;
    content_index: number;
    part: ResponsesOutputText | Record<string, unknown>;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.content_part.done';
    item_id?: string;
    output_index: number;
    content_index: number;
    part: ResponsesOutputText | Record<string, unknown>;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.output_text.delta';
    item_id?: string;
    output_index: number;
    content_index: number;
    delta: string;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.output_text.done';
    item_id?: string;
    output_index: number;
    content_index: number;
    text: string;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.refusal.delta';
    item_id?: string;
    output_index: number;
    content_index: number;
    delta: string;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.refusal.done';
    item_id?: string;
    output_index: number;
    content_index: number;
    refusal: string;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.function_call_arguments.delta';
    item_id?: string;
    output_index: number;
    delta: string;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.function_call_arguments.done';
    item_id?: string;
    output_index: number;
    arguments: string;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.reasoning_summary_text.delta';
    item_id?: string;
    output_index: number;
    summary_index?: number;
    delta: string;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: 'response.reasoning_summary_text.done';
    item_id?: string;
    output_index: number;
    summary_index?: number;
    text: string;
    sequence_number?: number;
    [key: string]: unknown;
} | {
    type: string & {};
    [key: string]: unknown;
};
```
