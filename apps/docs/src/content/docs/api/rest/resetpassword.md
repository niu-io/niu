---
title: "Set a new password with a one-time reset link"
description: "POST /api/v1/auth/password/reset"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/auth/password/reset`

Public. Redeems the single-use secret issued by an administrator or owner, saves the new password and signs the member out of every session; no session is created, so sign in again afterwards. Unknown, malformed, expired and already used secrets return the same 400. Attempts share the sign-in admission limits. Passwords must contain at least 8 characters and at most 1024 bytes. Responses are not cached.

Operation: `resetPassword`.

## Authentication

No OpenAPI security scheme is required. Other request validation still applies.

```json
[]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/auth/password/reset" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

No path, query, or header parameters are declared.

## Request body

### application/json

**Required.**



```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "token",
    "password"
  ],
  "properties": {
    "token": {
      "type": "string",
      "maxLength": 128,
      "writeOnly": true
    },
    "password": {
      "type": "string",
      "minLength": 8,
      "maxLength": 1024,
      "writeOnly": true
    }
  }
}
```

## Responses

### HTTP 200

Password saved; every session of the member was revoked.

Response headers:

```json
{
  "Cache-Control": {
    "schema": {
      "type": "string",
      "const": "no-store"
    }
  }
}
```

Content type: `application/json`.

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "sign_in_required"
  ],
  "properties": {
    "sign_in_required": {
      "type": "boolean",
      "const": true
    }
  }
}
```

### HTTP 400

Invalid request, password policy failure, or the reset link is invalid or expired.

### HTTP 403

Browser Origin is not permitted.

### HTTP 429

Sign-in admission limit or bounded password-worker capacity reached.

Response headers:

```json
{
  "Retry-After": {
    "schema": {
      "type": "string",
      "const": "60"
    }
  }
}
```

### HTTP 501

Password sign-in has not been configured.

### HTTP 503

Durable storage or credential processing is unavailable.

## Behavior and supported scope

Public. Redeems the single-use secret issued by an administrator or owner, saves the new password and signs the member out of every session; no session is created, so sign in again afterwards. Unknown, malformed, expired and already used secrets return the same 400. Attempts share the sign-in admission limits. Passwords must contain at least 8 characters and at most 1024 bytes. Responses are not cached.

**Supported scope:** implemented
