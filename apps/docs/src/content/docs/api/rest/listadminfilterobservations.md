---
title: "Read recent content-free filter and shadow observation metadata"
description: "GET /api/v1/admin/filters/observations"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/filters/observations`

Requires installation-level administrator authority. Returns up to the 100 most recent content-free observation metadata records from the in-memory ring buffer. Never includes raw prompts, completions, secrets, or restore maps.

Operation: `listAdminFilterObservations`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/filters/observations" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

No path, query, or header parameters are declared.

## Request body

No request body is declared.

## Responses

### HTTP 200

Recent content-free observation metadata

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
      "type": "array",
      "items": {
        "type": "object",
        "required": [
          "timestamp_unix_ms",
          "workspace_id",
          "operation_id",
          "plugin_id",
          "stage",
          "decision",
          "reason_code",
          "dropped_prior_count"
        ],
        "properties": {
          "timestamp_unix_ms": {
            "type": "integer",
            "format": "int64"
          },
          "workspace_id": {
            "type": "string",
            "format": "uuid"
          },
          "operation_id": {
            "type": "string",
            "format": "uuid"
          },
          "plugin_id": {
            "type": "string"
          },
          "stage": {
            "type": "string"
          },
          "decision": {
            "type": "string"
          },
          "reason_code": {
            "type": "string"
          },
          "categories": {
            "type": "array",
            "items": {
              "type": "string"
            }
          },
          "dropped_prior_count": {
            "type": "integer",
            "format": "int64",
            "minimum": 0
          }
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

## Behavior and supported scope

Requires installation-level administrator authority. Returns up to the 100 most recent content-free observation metadata records from the in-memory ring buffer. Never includes raw prompts, completions, secrets, or restore maps.

**Supported scope:** implemented
