---
title: "WorkspaceSpendingAccount"
description: "Generated TypeScript declaration for WorkspaceSpendingAccount"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type WorkspaceSpendingAccount = {
    currency: string;
    limit_nanos: string | null;
    monthly_limit_nanos: string | null;
    monthly_timezone: string;
    monthly_period_start: string;
    monthly_resets_at: string;
    committed_nanos: string;
    monthly_committed_nanos: string;
    revision: string | null;
};
```
