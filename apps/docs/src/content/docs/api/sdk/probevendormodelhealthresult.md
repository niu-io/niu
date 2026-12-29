---
title: "ProbeVendorModelHealthResult"
description: "Generated TypeScript declaration for ProbeVendorModelHealthResult"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProbeVendorModelHealthResult = {
    job_id: string;
    replayed: boolean;
    probed: number;
    healthy: number;
    unhealthy: number;
    skipped: number;
    probe_budget_cap_nanos: number;
    probe_spent_nanos: number;
    results: Array<{
        alias: string;
        upstream_model: string;
        /** skipped_changed means this target changed before dispatch and incurred no charge. */
        status: string;
        http_status: number | null;
        duration_ms: number;
        reserved_bound_nanos?: number | null;
        actual_cost_nanos?: number | null;
        retry_after_seconds?: number | null;
        retry_after_until?: string | null;
    }>;
};
```
