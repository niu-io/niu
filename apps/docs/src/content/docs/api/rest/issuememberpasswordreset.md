---
title: "Issue a one-time password reset link for a member"
description: "POST /api/v1/members/{operator}/password/reset"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/members/{operator}/password/reset`

Requires installation administration or an owner permitted to manage the target member's scope. The member must already have password sign-in; otherwise set an initial password instead. Returns a single-use secret that expires in one hour and replaces any earlier unredeemed link for the member. The secret is shown only in this response and only its digest is stored; give it to the member through a trusted channel as the `token` of the sign-in page's reset form. Redeeming it signs the member out everywhere. Issuance is recorded as password_reset_issued in the member's access activity. Responses are not cached.

Operation: `issueMemberPasswordReset`.

## Authentication

Use the credential and permission scope described above. Each object below is an alternative; schemes within one object are required together.

```json
[
  {
    "bearerAuth": []
  }
]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/members/{operator}/password/reset" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### operator

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 201

Reset secret issued.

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
    "token",
    "expires_at_unix"
  ],
  "properties": {
    "token": {
      "type": "string",
      "writeOnly": true
    },
    "expires_at_unix": {
      "type": "integer",
      "format": "int64"
    }
  }
}
```

### HTTP 401

Missing, expired or revoked administrative session.

### HTTP 403

Role or supplied Origin is not permitted.

### HTTP 404

Member is outside the caller's scope.

### HTTP 409

The member has no password sign-in, was revoked, or shares an account identity across organizations.

### HTTP 501

Password sign-in has not been configured.

### HTTP 503

Durable storage is unavailable.

## Behavior and supported scope

Requires installation administration or an owner permitted to manage the target member's scope. The member must already have password sign-in; otherwise set an initial password instead. Returns a single-use secret that expires in one hour and replaces any earlier unredeemed link for the member. The secret is shown only in this response and only its digest is stored; give it to the member through a trusted channel as the `token` of the sign-in page's reset form. Redeeming it signs the member out everywhere. Issuance is recorded as password_reset_issued in the member's access activity. Responses are not cached.

**Supported scope:** implemented
