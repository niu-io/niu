---
title: "VendorModelReadinessRecord"
description: "Generated TypeScript declaration for VendorModelReadinessRecord"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type VendorModelReadinessRecord = {
    vendor_id: string;
    model_alias: string;
    upstream_model: string;
    vendor_revision: number;
    discovery_status: string;
    pricing_status: string;
    pricing_source_url: string | null;
    pricing_source_digest: string | null;
    pricing_observed_at: string | null;
    pricing_basis: string | null;
    pricing_details: Record<string, unknown>;
    probe_status: string;
    probe_response_model: string | null;
    probe_usage: Record<string, unknown> | null;
    probe_http_status: number | null;
    probe_verified_at: string | null;
    probe_cost_nanos: number;
    callable_ready: boolean;
    operator_disabled?: boolean;
    health_isolated?: boolean;
    health_issue?: string | null;
    route_served_by_sibling?: boolean;
    next_check_at: string | null;
    updated_at: string;
};
```
