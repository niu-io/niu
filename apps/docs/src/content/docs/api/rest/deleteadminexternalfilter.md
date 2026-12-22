---
title: "Delete an external guardrail sidecar"
description: "DELETE /api/v1/admin/filters/{filter}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /api/v1/admin/filters/{filter}`

Requires installation-level administrator authority. Removes the sidecar definition from storage and reloads the runtime coordinator. Returns 404 when the sidecar does not exist.

Operation: `deleteAdminExternalFilter`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/api/v1/admin/filters/{filter}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### filter

Location: **path**. **Required.**

```json
{
  "type": "string",
  "pattern": "^[a-z0-9][a-z0-9_-]{0,63}$"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

External sidecar deleted

Content type: `application/json`.

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "deleted",
        "id"
      ],
      "properties": {
        "deleted": {
          "type": "boolean",
          "const": true
        },
        "id": {
          "type": "string"
        }
      }
    }
  }
}
```

### HTTP 401

Authentication required

### HTTP 403

Installation administrator authority required

### HTTP 404

External sidecar not found

### HTTP 503

Storage temporarily unavailable

## Behavior and supported scope

Requires installation-level administrator authority. Removes the sidecar definition from storage and reloads the runtime coordinator. Returns 404 when the sidecar does not exist.

**Supported scope:** implemented
