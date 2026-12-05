---
title: "NiuClientOptions"
description: "Generated TypeScript declaration for NiuClientOptions"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type NiuClientOptions = {
    /** Workspace API key. Falls back to process.env.NIU_API_KEY in Node when omitted. */
    apiKey?: string;
    /** Optional workspace API key ID when apiKey is a console session token. Sends X-Niu-Key-Id. */
    keyId?: string;
    /** Defaults to Authorization: Bearer. Use x-niu-api-key to preserve a separate provider Authorization header. */
    credentialHeader?: NiuCredentialHeader;
    /** Gateway base URL. Defaults to process.env.NIU_BASE_URL (in Node) or 'https://niu.io/v1'. */
    baseURL?: string;
    /** Optional default per-request timeout in milliseconds. */
    timeoutMs?: number;
    fetch?: typeof globalThis.fetch;
    defaultHeaders?: HeadersInit;
};
```
