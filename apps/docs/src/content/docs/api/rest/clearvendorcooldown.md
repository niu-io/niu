---
title: "Clear credential safe-failure cooldown"
description: "DELETE /api/v1/admin/providers/connections/{vendor}/cooldown"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /api/v1/admin/providers/connections/{vendor}/cooldown`

Platform administration only. Immediately clears any active passive circuit-breaker cooldown and rolling failure window for this credential so it becomes eligible for new routing selections right away. Performs no upstream request.

Operation: `clearVendorCooldown`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/api/v1/admin/providers/connections/{vendor}/cooldown" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### vendor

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

Updated cooldown state after clearing.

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
      "additionalProperties": false,
      "required": [
        "policy_revision",
        "failure_threshold",
        "window_seconds",
        "cooldown_seconds",
        "active",
        "cooldown_until",
        "qualifying_failures"
      ],
      "properties": {
        "policy_revision": {
          "type": "string",
          "enum": [
            "openrouter-auth-cooldown-v1",
            "gateway-safe-cooldown-v2"
          ]
        },
        "failure_threshold": {
          "type": "integer",
          "const": 3
        },
        "window_seconds": {
          "type": "integer",
          "const": 60
        },
        "cooldown_seconds": {
          "type": "integer",
          "const": 60
        },
        "active": {
          "type": "boolean"
        },
        "cooldown_until": {
          "type": [
            "string",
            "null"
          ],
          "format": "date-time"
        },
        "qualifying_failures": {
          "type": "integer",
          "minimum": 0
        }
      }
    }
  }
}
```

### HTTP 401

Invalid administrative credential.

### HTTP 403

Platform permission required.

### HTTP 404

Credential not found.

### HTTP 503

Storage unavailable.

## Behavior and supported scope

Platform administration only. Immediately clears any active passive circuit-breaker cooldown and rolling failure window for this credential so it becomes eligible for new routing selections right away. Performs no upstream request.

**Supported scope:** implemented
