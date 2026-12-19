---
title: "ParsedProcurementExpression"
description: "Generated TypeScript declaration for ParsedProcurementExpression"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ParsedProcurementExpression = {
    raw_expression: string;
    intent: 'create_or_update' | 'cancel_target' | 'draft_only';
    parse_status: 'deterministic' | 'draft_ambiguous' | 'draft_unsupported';
    terms: StructuredProcurementTerm[];
    parse_gaps: string[];
    requires_verified_official_basis: boolean;
    computation_tree: Record<string, unknown>;
};
```
