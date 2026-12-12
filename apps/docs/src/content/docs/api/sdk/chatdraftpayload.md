---
title: "ChatDraftPayload"
description: "Generated TypeScript declaration for ChatDraftPayload"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
/** Workspace draft persisted by the backend for the current authenticated owner. */
export type ChatDraftPayload = {
    /** Workspace key selection only; revoked selections require explicit recovery. */
    keyId?: string | null;
    sessionId: string | null;
    prompt: string;
    models: string[];
    attachments: Array<{
        name: string;
        type: 'image' | 'text';
        content: string;
    }>;
    settings: {
        systemPrompt: string;
        maxTokens: number | null;
        temperature: number;
        logPayloads: boolean;
    };
};
```
