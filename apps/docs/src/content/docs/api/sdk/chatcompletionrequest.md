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
    temperature?: number;
    top_p?: number;
    max_tokens?: number;
    max_completion_tokens?: number;
    stop?: string | string[];
    presence_penalty?: number;
    frequency_penalty?: number;
    seed?: number;
    user?: string;
    n?: number;
    logprobs?: boolean;
    top_logprobs?: number;
    tools?: ChatFunctionTool[];
    tool_choice?: ChatToolChoice;
    parallel_tool_calls?: boolean;
    response_format?: ChatResponseFormat;
    /** OpenRouter/OpenAI-compatible reasoning configuration. */
    reasoning?: {
        enabled?: boolean;
        effort?: ChatReasoningEffort;
        max_tokens?: number;
        exclude?: boolean;
    };
    reasoning_effort?: ChatReasoningEffort;
    include_reasoning?: boolean;
    /** Requested output modalities (include 'image' on image-capable routes). */
    modalities?: Array<'text' | 'image' | (string & {})>;
    /** Optional OpenRouter-compatible image output sizing configuration. */
    image_config?: {
        aspect_ratio?: string;
        image_size?: string;
    };
    provider?: Record<string, unknown>;
    transforms?: string[];
    metadata?: Record<string, unknown>;
    plugins?: Array<Record<string, unknown>>;
    /** Optional OpenAI/OpenRouter-style extra request body fields merged into the outgoing JSON payload. */
    extra_body?: Record<string, unknown>;
    stream_options?: {
        include_usage?: boolean;
        [key: string]: unknown;
    };
    stream?: false;
    [key: string]: unknown;
};
```
