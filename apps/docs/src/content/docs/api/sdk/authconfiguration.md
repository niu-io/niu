---
title: "AuthConfiguration"
description: "Generated TypeScript declaration for AuthConfiguration"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/auth.ts). [All SDK types](/docs/api/sdk/).

```typescript
export type AuthConfiguration = {
    password_login: boolean;
    browser_token_login?: boolean;
    demo_login?: boolean;
    password_reset_email?: boolean;
    setup_required?: boolean;
    registration_mode?: RegistrationMode;
    oauth_providers?: OAuthProvider[];
};
```
