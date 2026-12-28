---
title: "ServicePolicyConfiguration"
description: "Generated TypeScript declaration for ServicePolicyConfiguration"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/admin.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type ServicePolicyConfiguration = {
    data: {
        revision: string;
        published_revision: string | null;
        updated_at: string | null;
        edition: string;
        settings: ServicePolicySettings;
        payload_capture: 'default' | 'opt-in' | 'disabled';
    };
};
```
