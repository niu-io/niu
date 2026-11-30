---
title: "NiuAuthClient"
description: "Generated TypeScript declaration for NiuAuthClient"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

[SDK source](https://github.com/niu-io/niu/blob/release/0.4/sdks/javascript/src/auth.ts). [All SDK types](/docs/api/sdk/).

## Constructor and members

### constructor

```typescript
constructor(options?: NiuAuthOptions);
```

### #private

```typescript
#private;
```

### getMemberAuthenticationConfiguration

```typescript
/** Public capability discovery, independent of sign-in success. */
getMemberAuthenticationConfiguration(options?: RequestOptions): Promise<AuthConfiguration>;
```

### submitRegistration

```typescript
/** Submit a Limited Preview account registration pending administrator approval. */
submitRegistration(input: RegistrationSubmissionInput, options?: RequestOptions): Promise<RegistrationSubmissionResult>;
```

### signIn

```typescript
signIn(input: {
    email: string;
    password: string;
}, options?: RequestOptions): Promise<MemberSignIn>;
```

### requestPasswordReset

```typescript
/**
 * Request a one-time password reset email when transactional email delivery is configured.
 * Returns `{ status: 'accepted' }` without revealing whether the address exists.
 */
requestPasswordReset(input: {
    email: string;
}, options?: RequestOptions): Promise<{
    status: 'accepted';
}>;
```

### resetPassword

```typescript
/**
 * Redeem a one-time reset secret issued by an administrator or owner. Revokes every session of
 * the member; sign in again afterwards. Invalid, expired and spent secrets return the same 400.
 */
resetPassword(input: {
    token: string;
    password: string;
}, options?: RequestOptions): Promise<{
    sign_in_required: true;
}>;
```

### signOut

```typescript
signOut(token: string, options?: RequestOptions): Promise<void>;
```

### changePassword

```typescript
/** Prove the current password and revoke every own session on success. */
changePassword(token: string, input: {
    current_password: string;
    password: string;
}, options?: RequestOptions): Promise<{
    revision: number;
    sign_in_required: true;
}>;
```
