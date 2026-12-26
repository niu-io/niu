---
title: "SystemOneRequest"
description: "Generated TypeScript declaration for SystemOneRequest"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type SystemOneRequest = {
    /** Public model name or authorized `pool/<alias>` enabled for the `decisions` protocol. */
    model: string;
    /** Shared state evaluated across all questions so input tokens are billed once. */
    state: string | Record<string, unknown> | unknown[];
    /** Non-empty map of named typed question objects (never bare strings). */
    questions: Record<string, SystemOneQuestion>;
    /** Optional named asset map referenced by placeholder in `state`. */
    assets?: Record<string, unknown>;
    [key: string]: unknown;
};
```
