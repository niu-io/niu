---
title: "WorkspaceSpendingLimitRevision"
description: "Generated TypeScript declaration for WorkspaceSpendingLimitRevision"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type WorkspaceSpendingLimitRevision = {
    currency: string;
    limit_nanos: string | null;
    monthly_limit_nanos: string | null;
    monthly_timezone: string;
    revision: string;
    recorded_at: string | null;
    source: 'configuration' | 'migration_baseline';
    actor_kind: 'unknown' | 'installation' | 'member' | 'platform_admin';
    actor_name: string | null;
};
```
