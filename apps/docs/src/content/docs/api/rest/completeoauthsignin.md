---
title: "Complete GitHub or Google OAuth2 callback"
description: "GET /api/v1/auth/oauth/{provider}/callback"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/auth/oauth/{provider}/callback`

Validates the OAuth2 state query parameter against the HttpOnly state cookie, atomically consumes the server-side PKCE verifier, exchanges the authorization code with the provider, requires a provider-verified email address, signs in an existing account or provisions a new self-serve account when registration policy is open, sets the HttpOnly browser session cookie, and redirects to the safe return path (or /login?oauth_error=... on denial or policy refusal).

Operation: `completeOAuthSignIn`.

## Authentication

No OpenAPI security scheme is required. Other request validation still applies.

```json
[]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/auth/oauth/{provider}/callback"
```

## Parameters

### provider

Location: **path**. **Required.**

```json
{
  "type": "string",
  "enum": [
    "github",
    "google"
  ]
}
```

### code

Location: **query**. Optional.

```json
{
  "type": "string"
}
```

### state

Location: **query**. Optional.

```json
{
  "type": "string"
}
```

### error

Location: **query**. Optional.

```json
{
  "type": "string"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 302

Redirects to the target workspace path on success or /login?oauth_error=... on denial, verification failure, or closed registration.

### HTTP 404

Unsupported OAuth provider.

### HTTP 501

Authentication origin or OAuth provider credentials are not configured.

## Behavior and supported scope

Validates the OAuth2 state query parameter against the HttpOnly state cookie, atomically consumes the server-side PKCE verifier, exchanges the authorization code with the provider, requires a provider-verified email address, signs in an existing account or provisions a new self-serve account when registration policy is open, sets the HttpOnly browser session cookie, and redirects to the safe return path (or /login?oauth_error=... on denial or policy refusal).

**Supported scope:** implemented
