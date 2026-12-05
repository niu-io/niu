---
title: "ImageGenerationRequest"
description: "Generated TypeScript declaration for ImageGenerationRequest"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ImageGenerationRequest = {
    model: string;
    prompt: string;
    n?: number;
    size?: string;
    aspect_ratio?: string;
    quality?: 'low' | 'medium' | 'high' | 'auto' | 'standard' | 'hd';
    style?: 'vivid' | 'natural';
    response_format?: 'b64_json' | 'url';
    output_format?: 'png' | 'jpeg' | 'webp';
    background?: 'transparent' | 'opaque' | 'auto';
    user?: string;
    store?: false;
};
```
