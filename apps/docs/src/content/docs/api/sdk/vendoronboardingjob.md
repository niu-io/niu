---
title: "VendorOnboardingJob"
description: "Generated TypeScript declaration for VendorOnboardingJob"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type VendorOnboardingJob = {
    id: string;
    vendor_id: string;
    provider_id: string | null;
    job_kind: 'connect' | 'rotate_candidate' | 'reverify' | 'refresh_pricing';
    expected_vendor_revision: number;
    candidate_revision: number | null;
    candidate_last4: string | null;
    candidate_account_scope_key: string | null;
    status: 'queued' | 'running' | 'waiting_pricing' | 'waiting_verification' | 'waiting_confirmation' | 'succeeded' | 'failed' | 'cancelled';
    phase: 'auth_check' | 'catalog_discovery' | 'pricing_evidence' | 'bounded_probe' | 'coverage_diff' | 'atomic_swap' | 'done';
    claim_generation: number;
    probe_budget_authorized: boolean;
    probe_budget_currency?: string;
    probe_budget_cap_nanos: number;
    probe_spent_nanos: number;
    probe_payer: 'platform' | 'owner_account';
    auto_publish_standard_price: boolean;
    retail_publication_consent: boolean;
    auto_publish_retail_margin_bps: number;
    retail_publication_policy: Record<string, unknown>;
    discovered_count: number;
    priced_count: number;
    verified_count: number;
    ready_count: number;
    missing_pricing_count: number;
    error_code: string | null;
    error_category: string | null;
    error_message: string | null;
    coverage_diff: Record<string, unknown>;
    attempt_count: number;
    next_retry_at: string | null;
    created_at: string;
    updated_at: string;
    completed_at: string | null;
};
```
