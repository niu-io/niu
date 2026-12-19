---
title: "NativeProtocolQualificationOutcome"
description: "Generated TypeScript declaration for NativeProtocolQualificationOutcome"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type NativeProtocolQualificationOutcome = {
    verified: boolean;
    streaming_verified?: boolean;
    http_status: number | null;
    has_native_structure: boolean;
    has_usage: boolean;
    settlement_status: 'settled' | 'reconciliation_required' | 'released_not_executed';
    reserved_bound_nanos: number;
    actual_cost_nanos: number | null;
    detail: string | null;
};
```
