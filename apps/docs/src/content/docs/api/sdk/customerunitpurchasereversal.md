---
title: "CustomerUnitPurchaseReversal"
description: "Generated TypeScript declaration for CustomerUnitPurchaseReversal"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type CustomerUnitPurchaseReversal = {
    id: string;
    order_id: string;
    lot_id: string;
    definition_revision: string;
    name: string;
    display_precision: number;
    atoms_per_unit: '1000000000';
    provenance: 'purchased' | 'simulated';
    cash_backed?: boolean;
    payment_currency: string;
    processor_minor_unit_nanos: '10000000';
    credit_atoms: string;
    refund_payment_nanos: string;
    refund_backing_nanos: string;
    reason: string;
    created_at: string;
    external_refund_status?: ExternalRefundStatus;
    external_refund_executed?: boolean;
    external_refund_terminal?: boolean;
    external_refund_unfrozen?: boolean;
    external_refund_revision?: string;
    external_refund_channel?: string | null;
    external_refund_reference?: string | null;
    external_refund_note?: string | null;
    external_refund_failure_reason?: string | null;
    external_refund_proof_id?: string | null;
    external_refund_updated_at?: string;
    ranges: CustomerUnitPurchaseReversalRange[];
};
```
