---
title: "VendorCredentialIdentity"
description: "Generated TypeScript declaration for VendorCredentialIdentity"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type VendorCredentialIdentity = {
    vendor_id: string;
    provider_id: string | null;
    short_label: string;
    key_alias: string | null;
    key_last4: string | null;
    same_last4_disambiguator: number;
    account_scope_key: string | null;
    added_at: string;
    last_rotated_at: string | null;
    paused_at: string | null;
    retired_at: string | null;
    last_verified_at: string | null;
    last_verified_revision: number | null;
    last_verification_status: string | null;
    last_verification_summary: string | null;
    active_vendor_revision: number;
};
```
