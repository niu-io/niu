---
title: "RegistrationSubmissionResult"
description: "Generated TypeScript declaration for RegistrationSubmissionResult"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/auth.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type RegistrationSubmissionResult = {
    status: 'pending_approval';
} | {
    status: 'active';
    data: {
        session: MemberSession;
    };
};
```
