---
title: "Probe enabled models on a Provider connection for live upstream access"
description: "POST /api/v1/admin/providers/connections/{id}/health"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/health`

Platform administration required. Sends a bounded minimal inference probe (max 50 models, 4 concurrent, 12s timeout each) to enabled non-video, non-embedding models on this connection. Models returning 2xx are marked healthy; models returning 403 (refused / region_unavailable) or 404 (not_found) are recorded in per-model health so customer discovery and routing pools exclude broken models without affecting healthy sibling models on the same API key.

Operation: `probeVendorModelHealth`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/health" \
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

Optional.



```json
{
  "type": "object",
  "additionalProperties": false,
  "properties": {
    "aliases": {
      "type": "array",
      "maxItems": 50,
      "items": {
        "type": "string",
        "minLength": 1,
        "maxLength": 200
      }
    },
    "limit": {
      "type": "integer",
      "minimum": 1,
      "maximum": 50
    }
  }
}
```

## Responses

### HTTP 200

Bounded per-model probe summary wrapped in data.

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
        "probed",
        "healthy",
        "unhealthy",
        "results"
      ],
      "properties": {
        "probed": {
          "type": "integer",
          "minimum": 0
        },
        "healthy": {
          "type": "integer",
          "minimum": 0
        },
        "unhealthy": {
          "type": "integer",
          "minimum": 0
        },
        "results": {
          "type": "array",
          "items": {
            "type": "object",
            "required": [
              "alias",
              "upstream_model",
              "status",
              "http_status",
              "duration_ms"
            ],
            "properties": {
              "alias": {
                "type": "string"
              },
              "upstream_model": {
                "type": "string"
              },
              "status": {
                "type": "string",
                "enum": [
                  "healthy",
                  "refused",
                  "region_unavailable",
                  "not_found",
                  "credentials_rejected",
                  "rate_limited",
                  "error"
                ]
              },
              "http_status": {
                "type": [
                  "integer",
                  "null"
                ]
              },
              "duration_ms": {
                "type": "integer",
                "minimum": 0
              }
            }
          }
        }
      }
    }
  }
}
```

### HTTP 400

Invalid probe request or connection has no stored API key.

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

Provider connection does not exist.

### HTTP 503

Credential decryption or storage unavailable.

## Behavior and supported scope

Platform administration required. Sends a bounded minimal inference probe (max 50 models, 4 concurrent, 12s timeout each) to enabled non-video, non-embedding models on this connection. Models returning 2xx are marked healthy; models returning 403 (refused / region_unavailable) or 404 (not_found) are recorded in per-model health so customer discovery and routing pools exclude broken models without affecting healthy sibling models on the same API key.

**Supported scope:** implemented
