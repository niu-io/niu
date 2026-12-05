---
title: "ChatCompletionRequest"
description: "Generated TypeScript declaration for ChatCompletionRequest"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ChatCompletionRequest = {
    model: string;
    messages: ChatMessage[];
    tools?: ChatFunctionTool[];
    tool_choice?: ChatToolChoice;
    parallel_tool_calls?: boolean;
    response_format?: ChatResponseFormat;
    /** OpenRouter/OpenAI-compatible reasoning configuration. */
    reasoning?: {
        enabled?: boolean;
        effort?: 'none' | 'minimal' | 'low' | 'medium' | 'high' | 'xhigh';
        max_tokens?: number;
        exclude?: boolean;
    };
    reasoning_effort?: 'none' | 'minimal' | 'low' | 'medium' | 'high' | 'xhigh';
    include_reasoning?: boolean;
    /** Requested output modalities (include 'image' on image-capable routes). */
    modalities?: Array<'text' | 'image'>;
    /** Optional OpenRouter-compatible image output sizing configuration. */
    image_config?: {
        aspect_ratio?: string;
        image_size?: string;
    };
    stream?: false;
    [key: string]: unknown;
};
```
