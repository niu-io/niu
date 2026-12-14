---
title: "Inspect live model impact and automatic sibling takeover before pausing one API key"
description: "GET /api/v1/admin/providers/connections/{id}/impact"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/connections/{id}/impact`

Platform administration required. Computes real live coverage from remaining active sibling keys and route pools so operators see exact interrupted vs automatically taken-over models before authorizing a pause.

Operation: `getVendorPauseImpact`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/impact" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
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

No request body is declared.

## Responses

### HTTP 200

Live pause impact report wrapped in data.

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
        "connection_id",
        "enabled",
        "revision",
        "remaining_active_keys",
        "automatic_takeover",
        "taken_over_models",
        "interrupted_models",
        "total_impacted_models"
      ],
      "properties": {
        "connection_id": {
          "type": "string",
          "format": "uuid"
        },
        "name": {
          "type": "string"
        },
        "key_ordinal": {
          "type": [
            "integer",
            "null"
          ]
        },
        "credential_hint": {
          "type": [
            "string",
            "null"
          ]
        },
        "enabled": {
          "type": "boolean"
        },
        "revision": {
          "type": "integer",
          "minimum": 1
        },
        "remaining_active_keys": {
          "type": "integer",
          "minimum": 0
        },
        "automatic_takeover": {
          "type": "boolean"
        },
        "automatic_takeover_keys": {
          "type": "array",
          "items": {
            "type": "object"
          }
        },
        "taken_over_models": {
          "type": "array",
          "items": {
            "type": "object"
          }
        },
        "interrupted_models": {
          "type": "array",
          "items": {
            "type": "object"
          }
        },
        "total_impacted_models": {
          "type": "integer",
          "minimum": 0
        }
      }
    }
  }
}
```

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

Connection does not exist.

## Behavior and supported scope

Platform administration required. Computes real live coverage from remaining active sibling keys and route pools so operators see exact interrupted vs automatically taken-over models before authorizing a pause.

**Supported scope:** implemented
