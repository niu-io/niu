---
title: "Grant platform or root administrator authority"
description: "POST /api/v1/admin/administrators"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/administrators`

Root administrators and installation credentials only. Grants delegated platform administrator or root administrator access to an existing active user account identified by email or operator_id. Requires current_password confirmation when called by a password-authenticated root administrator. Enforces that at least one active root administrator always remains.

Operation: `grantPlatformAdministrator`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/administrators" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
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
  "properties": {
    "email": {
      "type": "string",
      "format": "email"
    },
    "operator_id": {
      "type": "string",
      "format": "uuid"
    },
    "level": {
      "type": "string",
      "enum": [
        "platform_admin",
        "root_admin"
      ],
      "default": "platform_admin"
    },
    "reason": {
      "type": "string",
      "maxLength": 240
    },
    "current_password": {
      "type": "string",
      "maxLength": 1024
    }
  }
}
```

## Responses

### HTTP 200

Administrator role granted or updated.

### HTTP 400

Invalid email, operator ID, or reason.

### HTTP 401

Missing or invalid bearer credential.

### HTTP 403

Caller is not a root administrator or current password confirmation failed.

### HTTP 404

No active user account matches the provided email or operator ID.

### HTTP 409

Operation would leave no active root administrators.

### HTTP 429

Too many password confirmation attempts.

## Behavior and supported scope

Root administrators and installation credentials only. Grants delegated platform administrator or root administrator access to an existing active user account identified by email or operator_id. Requires current_password confirmation when called by a password-authenticated root administrator. Enforces that at least one active root administrator always remains.

**Supported scope:** implemented
