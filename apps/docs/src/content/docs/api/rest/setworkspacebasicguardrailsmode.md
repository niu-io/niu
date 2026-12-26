---
title: "Override niu-guardrails-basic mode for a workspace"
description: "PUT /api/v1/workspaces/{workspace}/filters/basic"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/workspaces/{workspace}/filters/basic`

Requires workspace write access. Persists the workspace's niu-guardrails-basic mode override and updates the lock-free runtime coordinator immediately. Body limit is 4 KiB.

Operation: `setWorkspaceBasicGuardrailsMode`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/workspaces/{workspace}/filters/basic" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### workspace

Location: **path**. **Required.** Workspace UUID or readable slug.

```json
{
  "type": "string"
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
    "mode"
  ],
  "properties": {
    "mode": {
      "type": "string",
      "enum": [
        "observe",
        "redact_restore",
        "redact",
        "block"
      ]
    }
  }
}
```

## Responses

### HTTP 200

Workspace basic guardrails mode updated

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
        "basic_mode"
      ],
      "properties": {
        "basic_mode": {
          "type": "string",
          "enum": [
            "observe",
            "redact_restore",
            "redact",
            "block"
          ]
        }
      }
    }
  }
}
```

### HTTP 400

Invalid mode payload

### HTTP 401

Authentication required

### HTTP 403

Workspace write access required

### HTTP 404

Workspace not found

### HTTP 503

Storage temporarily unavailable

## Behavior and supported scope

Requires workspace write access. Persists the workspace's niu-guardrails-basic mode override and updates the lock-free runtime coordinator immediately. Body limit is 4 KiB.

**Supported scope:** implemented
