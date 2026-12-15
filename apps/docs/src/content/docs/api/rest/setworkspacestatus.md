---
title: "Suspend or reactivate an individual workspace without affecting sibling workspaces"
description: "PUT /api/v1/workspaces/{workspace}/status"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/workspaces/{workspace}/status`

Platform administrators and organization owners/administrators (ManageOperators) may suspend or reactivate a single workspace. Suspension immediately blocks new inference dispatches and delegated agent usage for this workspace while allowing in-flight attempts to settle, keeping read-only history intact, and leaving sibling workspaces in the same organization completely unaffected. Responses carry Cache-Control: no-store.

Operation: `setWorkspaceStatus`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/workspaces/{workspace}/status" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### workspace

Location: **path**. **Required.**

```json
{
  "type": "string",
  "maxLength": 81
}
```

## Request body

### application/json

**Required.**



```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "active"
  ],
  "properties": {
    "active": {
      "type": "boolean"
    },
    "reason": {
      "type": [
        "string",
        "null"
      ],
      "maxLength": 500
    }
  }
}
```

## Responses

### HTTP 200

Updated workspace status and in-flight settlement counts.

### HTTP 400

Invalid reason.

### HTTP 401

Authentication required.

### HTTP 403

Insufficient permission to manage workspace lifecycle.

### HTTP 404

Workspace not found or outside authorized scope.

## Behavior and supported scope

Platform administrators and organization owners/administrators (ManageOperators) may suspend or reactivate a single workspace. Suspension immediately blocks new inference dispatches and delegated agent usage for this workspace while allowing in-flight attempts to settle, keeping read-only history intact, and leaving sibling workspaces in the same organization completely unaffected. Responses carry Cache-Control: no-store.

**Supported scope:** implemented
