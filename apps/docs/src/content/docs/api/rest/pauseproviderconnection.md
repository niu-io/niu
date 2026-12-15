---
title: "Pause a Provider credential immediately while preserving in-flight settlement"
description: "POST /api/v1/admin/providers/connections/{id}/pause"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/pause`

Platform administration only. Revision-fenced pause that immediately stops new request dispatch on this credential while letting in-flight requests settle under their pinned agreement.

Operation: `pauseProviderConnection`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/pause" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### id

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
  "additionalProperties": false,
  "required": [
    "expected_revision"
  ],
  "properties": {
    "expected_revision": {
      "type": "integer",
      "minimum": 1
    }
  }
}
```

## Responses

### HTTP 200

Paused credential state

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "object",
      "required": [
        "id",
        "enabled",
        "revision"
      ],
      "properties": {
        "id": {
          "type": "string",
          "format": "uuid"
        },
        "enabled": {
          "type": "boolean"
        },
        "revision": {
          "type": "integer"
        }
      },
      "additionalProperties": true
    }
  }
}
```

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Credential not found

### HTTP 409

Stale expected_revision

## Behavior and supported scope

Platform administration only. Revision-fenced pause that immediately stops new request dispatch on this credential while letting in-flight requests settle under their pinned agreement.

**Supported scope:** implemented
