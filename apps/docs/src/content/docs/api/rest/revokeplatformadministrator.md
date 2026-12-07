---
title: "Revoke platform administrator access"
description: "DELETE /api/v1/admin/administrators/{operator}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /api/v1/admin/administrators/{operator}`

Root administrators and installation credentials only. Immediately revokes platform and root administration from the specified account and terminates any active browser admin mode on its sessions. Rejects revoking the last remaining active root administrator.

Operation: `revokePlatformAdministrator`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/api/v1/admin/administrators/{operator}" \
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

### HTTP 200

Administrator access revoked.

### HTTP 401

Missing or invalid bearer credential.

### HTTP 403

Caller is not a root administrator or current password confirmation failed.

### HTTP 404

Administrator account not found.

### HTTP 409

Cannot revoke the last remaining active root administrator.

### HTTP 429

Too many password confirmation attempts.

## Behavior and supported scope

Root administrators and installation credentials only. Immediately revokes platform and root administration from the specified account and terminates any active browser admin mode on its sessions. Rejects revoking the last remaining active root administrator.

**Supported scope:** implemented
