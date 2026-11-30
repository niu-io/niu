---
title: "Request a one-time password reset email"
description: "POST /api/v1/auth/password/forgot"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/auth/password/forgot`

Public. Available when password authentication and transactional email delivery are configured. Accepts an email address and, if an active password-enabled member matches, emails a single-use reset link valid for one hour (replacing any earlier unredeemed link). Unknown and revoked addresses return the exact same 202 response so accounts cannot be enumerated. Attempts share the sign-in admission limits. Responses are not cached.

Operation: `requestPasswordReset`.

## Authentication

No OpenAPI security scheme is required. Other request validation still applies.

```json
[]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/auth/password/forgot" \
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
    "email"
  ],
  "properties": {
    "email": {
      "type": "string",
      "maxLength": 254
    }
  }
}
```

## Responses

### HTTP 202

Request accepted; an email is sent if an active matching account exists.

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
    "status"
  ],
  "properties": {
    "status": {
      "type": "string",
      "const": "accepted"
    }
  }
}
```

### HTTP 400

Invalid email address or malformed request body.

### HTTP 403

Browser Origin is not permitted.

### HTTP 429

Sign-in admission limit reached.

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

Password sign-in or outbound email delivery has not been configured.

### HTTP 503

Durable storage or outbound email delivery is unavailable.

## Behavior and supported scope

Public. Available when password authentication and transactional email delivery are configured. Accepts an email address and, if an active password-enabled member matches, emails a single-use reset link valid for one hour (replacing any earlier unredeemed link). Unknown and revoked addresses return the exact same 202 response so accounts cannot be enumerated. Attempts share the sign-in admission limits. Responses are not cached.

**Supported scope:** implemented
