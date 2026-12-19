---
title: "Inspect OpenRouter per-endpoint pricing and conditional overrides"
description: "GET /api/v1/admin/providers/openrouter/endpoints"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/openrouter/endpoints`

Platform administration only. Read-only inspection of OpenRouter endpoint-level channel pricing, context tiers, and conditional overrides for a model.

Operation: `listOpenRouterModelEndpoints`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/openrouter/endpoints" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  --url-query 'model=<MODEL>'
```

## Parameters

### model

Location: **query**. **Required.**

```json
{
  "type": "string",
  "minLength": 1
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Per-endpoint OpenRouter pricing snapshot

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
      "properties": {
        "model": {
          "type": "string"
        },
        "endpoints": {
          "type": "array",
          "items": {
            "type": "object",
            "additionalProperties": true
          }
        }
      },
      "additionalProperties": true
    }
  }
}
```

### HTTP 400

Missing model query parameter

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 502

Upstream catalog endpoint unavailable

## Behavior and supported scope

Platform administration only. Read-only inspection of OpenRouter endpoint-level channel pricing, context tiers, and conditional overrides for a model.

**Supported scope:** implemented
