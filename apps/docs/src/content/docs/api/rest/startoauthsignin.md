---
title: "Start GitHub or Google OAuth2 sign-in with PKCE"
description: "GET /api/v1/auth/oauth/{provider}/start"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/auth/oauth/{provider}/start`

Public browser redirect entrypoint for GitHub or Google OAuth2 sign-in. Requires NIU_AUTH_PUBLIC_ORIGIN and the provider's client credentials to be configured. Persists a short-lived SHA-256 hashed PKCE state record, sets an HttpOnly SameSite=Lax state-binding cookie, and redirects to the external provider authorization screen. Responses carry Cache-Control: no-store.

Operation: `startOAuthSignIn`.

## Authentication

No OpenAPI security scheme is required. Other request validation still applies.

```json
[]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/auth/oauth/{provider}/start"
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

### return_to

Location: **query**. Optional. Optional relative path to redirect to after successful sign-in.

```json
{
  "type": "string",
  "maxLength": 512
}
```

## Request body

No request body is declared.

## Responses

### HTTP 302

Redirect to the configured OAuth provider authorization endpoint.

### HTTP 404

Unsupported OAuth provider.

### HTTP 501

Authentication origin or OAuth provider credentials are not configured.

## Behavior and supported scope

Public browser redirect entrypoint for GitHub or Google OAuth2 sign-in. Requires NIU_AUTH_PUBLIC_ORIGIN and the provider's client credentials to be configured. Persists a short-lived SHA-256 hashed PKCE state record, sets an HttpOnly SameSite=Lax state-binding cookie, and redirects to the external provider authorization screen. Responses carry Cache-Control: no-store.

**Supported scope:** implemented
