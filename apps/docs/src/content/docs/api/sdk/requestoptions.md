---
title: "RequestOptions"
description: "Generated TypeScript declaration for RequestOptions"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/index.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type RequestOptions = {
    /** Opt-in binding: evaluation-slug@revision/sample. Requires evaluations:read. */
    evaluation?: string;
    /**
     * Optional bounded task context for an explicitly selected semantic Auto
     * policy on a `pool/<slug>` request. Values are lowercase tokens up to 64
     * characters. Sent as `x-niu-routing-context`; not forwarded upstream.
     */
    routingContext?: WorkspaceRoutingContext;
    signal?: AbortSignal;
    /** Optional request timeout in milliseconds; combined with signal when both are provided. */
    timeoutMs?: number;
    /** Called once when response headers arrive, including streams and HTTP errors. Does not consume the body. */
    onResponse?: (metadata: ResponseMetadata) => void;
    /** Override payload retention for this request. Metadata collection is unaffected. */
    logPayloads?: boolean;
    /** Dated anthropic-version header for native Messages requests. Defaults to 2023-06-01 when omitted. */
    anthropicVersion?: string;
    /** Optional safe capability beta flag(s) forwarded via anthropic-beta on /v1/messages. */
    anthropicBeta?: string | string[];
    /** Optional native TypeSafe opt-in forwarded via TypeSafe-Danger-Zone-Images on /v1/systemone. */
    dangerZoneImages?: boolean | string;
    /** Optional native TypeSafe opt-in forwarded via TypeSafe-Danger-Zone-Long-Context on /v1/systemone. */
    dangerZoneLongContext?: boolean | string;
};
```
