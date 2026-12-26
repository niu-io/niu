---
title: "Remove a workspace's opt-in binding to an external sidecar"
description: "DELETE /api/v1/workspaces/{workspace}/filters/{filter}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /api/v1/workspaces/{workspace}/filters/{filter}`

Requires workspace write access. Deletes the workspace's opt-in binding for the given external sidecar (idempotent) and updates the lock-free runtime coordinator immediately.

Operation: `unbindWorkspaceExternalFilter`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/api/v1/workspaces/{workspace}/filters/{filter}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### workspace

Location: **path**. **Required.** Workspace UUID or readable slug.

```json
{
  "type": "string"
}
```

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

Workspace external sidecar binding removed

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

Workspace write access required

### HTTP 404

Workspace not found

### HTTP 503

Storage temporarily unavailable

## Behavior and supported scope

Requires workspace write access. Deletes the workspace's opt-in binding for the given external sidecar (idempotent) and updates the lock-free runtime coordinator immediately.

**Supported scope:** implemented
