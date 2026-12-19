---
title: "UpsertProcurementAgreementInput"
description: "Generated TypeScript declaration for UpsertProcurementAgreementInput"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type UpsertProcurementAgreementInput = {
    verify_model?: boolean;
    settlement_quote?: {
        purchase_request_fee_nanos?: string;
        currency: 'CNY' | 'USD';
        rate: string;
        confirmed: true;
        bands: ContextPriceTier[];
    };
    publish_at_cost_consent?: boolean;
    vendor_id?: string | null;
    vendor_revision?: number | null;
    account_scope_key?: string | null;
    scope_kind: 'account' | 'credential' | 'model';
    model_aliases?: string[];
    basis_kind: 'official_list' | 'channel_advertised' | 'custom_net';
    currency: string;
    timezone?: string;
    effective_from: string;
    effective_until?: string | null;
    status?: 'draft' | 'active' | 'scheduled';
    pricing_wait_status?: 'resolved' | 'awaiting_official_reference' | 'missing_agreement';
    expected_revision?: number | null;
    raw_expression?: string | null;
    terms?: StructuredProcurementTerm[];
    idempotency_key?: string;
};
```
