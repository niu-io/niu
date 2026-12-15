---
title: "ProcurementAgreementRecord"
description: "Generated TypeScript declaration for ProcurementAgreementRecord"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ProcurementAgreementRecord = {
    id: string;
    provider_id: string;
    vendor_id: string | null;
    vendor_revision: number | null;
    account_scope_key: string | null;
    scope_kind: 'account' | 'credential' | 'model';
    model_aliases: string[];
    basis_kind: 'official_list' | 'channel_advertised' | 'custom_net';
    currency: string;
    timezone: string;
    effective_from: string;
    effective_until: string | null;
    status: 'draft' | 'active' | 'scheduled' | 'superseded' | 'cancelled';
    pricing_wait_status: 'resolved' | 'awaiting_official_reference' | 'missing_agreement';
    revision: number;
    raw_expression: string | null;
    parse_status: 'deterministic' | 'draft_ambiguous' | 'draft_unsupported';
    parse_gaps: string[];
    terms_json: StructuredProcurementTerm[];
    computation_tree: Record<string, unknown>;
    created_by_kind: 'installation' | 'operator';
    created_by_id: string | null;
    created_at: string;
    updated_at: string;
    cancelled_at: string | null;
};
```
