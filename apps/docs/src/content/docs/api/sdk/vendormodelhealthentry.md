---
title: "VendorModelHealthEntry"
description: "Generated TypeScript declaration for VendorModelHealthEntry"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type VendorModelHealthEntry = {
    vendor_id: string;
    model_alias: string;
    status: 'healthy' | 'refused' | 'not_found' | 'region_unavailable' | 'rate_limited';
    http_status: number | null;
    consecutive_failures: number;
    last_checked_at: string;
    last_failure_at?: string | null;
    unhealthy_until: string | null;
    retry_after_seconds?: number | null;
    retry_after_until?: string | null;
    retry_after_remaining_seconds?: number | null;
    active_unhealthy: boolean;
    cooling_down?: boolean;
    awaiting_verification?: boolean;
    recovered_at?: string | null;
    recovery_evidence_source?: string | null;
    auto_recheck_state?: string;
    auto_recheck_blocked_reason?: string | null;
};
```
