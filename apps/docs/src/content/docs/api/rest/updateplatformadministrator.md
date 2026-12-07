---
title: "Update or revoke a platform administrator's authority"
description: "PUT /api/v1/admin/administrators/{operator}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/admin/administrators/{operator}`

Root administrators and installation credentials only. Promotes a delegated platform administrator to root_admin, demotes a root_admin to platform_admin, or revokes platform access completely with level=none. Rejects any transition that would leave zero active root administrators.

Operation: `updatePlatformAdministrator`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/admin/administrators/{operator}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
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

### application/json

**Required.**



```json
{
  "type": "object",
  "required": [
    "level"
  ],
  "additionalProperties": false,
  "properties": {
    "level": {
      "type": "string",
      "enum": [
        "platform_admin",
        "root_admin",
        "none"
      ]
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

Administrator privilege level updated or revoked.

### HTTP 400

Invalid request body or reason.

### HTTP 401

Missing or invalid bearer credential.

### HTTP 403

Caller is not a root administrator or current password confirmation failed.

### HTTP 404

Administrator account not found.

### HTTP 409

Operation would leave no active root administrators or account is not currently an administrator.

### HTTP 429

Too many password confirmation attempts.

## Behavior and supported scope

Root administrators and installation credentials only. Promotes a delegated platform administrator to root_admin, demotes a root_admin to platform_admin, or revokes platform access completely with level=none. Rejects any transition that would leave zero active root administrators.

**Supported scope:** implemented
