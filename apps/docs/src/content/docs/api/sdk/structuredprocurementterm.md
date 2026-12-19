---
title: "StructuredProcurementTerm"
description: "Generated TypeScript declaration for StructuredProcurementTerm"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type StructuredProcurementTerm = {
    term_kind: 'multiplier' | 'dimension_override' | 'tiered_cap' | 'monthly_minimum' | 'quarterly_rebate' | 'free_allowance' | 'fixed_fee' | 'surcharge_threshold';
    applies_to_dimension?: string | null;
    multiplier_num?: number | null;
    multiplier_den?: number | null;
    threshold_nanos?: number | null;
    extra_amount_nanos?: number | null;
    cap_tokens?: number | null;
    cap_months?: number | null;
    minimum_spend_nanos?: number | null;
    account_shared?: boolean;
    effective_from: string;
    effective_until?: string | null;
    metadata?: Record<string, unknown>;
};
```
