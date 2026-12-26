---
title: "Set installation default mode for niu-guardrails-basic"
description: "PUT /api/v1/admin/filters/basic"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/admin/filters/basic`

Requires installation-level administrator authority. Updates the installation default mode used by the built-in niu-guardrails-basic plugin when a workspace has not configured an explicit override. Body limit is 4 KiB.

Operation: `setAdminBasicGuardrailsMode`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/admin/filters/basic" \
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

Installation default basic guardrails mode updated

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
  }
}
```

### HTTP 400

Invalid mode payload

### HTTP 401

Authentication required

### HTTP 403

Installation administrator authority required

## Behavior and supported scope

Requires installation-level administrator authority. Updates the installation default mode used by the built-in niu-guardrails-basic plugin when a workspace has not configured an explicit override. Body limit is 4 KiB.

**Supported scope:** implemented
