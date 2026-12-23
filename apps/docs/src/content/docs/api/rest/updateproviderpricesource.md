---
title: "Configure public price sync or edit a model estimate"
description: "POST /api/v1/admin/providers/{provider}/prices"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/{provider}/prices`

Platform administrators only. API and document public prices and estimates are separate from active offers and selling prices. Revision zero creates a source. Set sync to queue extraction. Model overrides use the current snapshot digest and ordered amounts, with null entries inheriting the percentage. 10000 basis points represents the full price.

Operation: `updateProviderPriceSource`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/{provider}/prices" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### provider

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
  "oneOf": [
    {
      "type": "object",
      "properties": {
        "kind": {
          "type": "string",
          "enum": [
            "api",
            "doc"
          ],
          "default": "doc"
        },
        "url": {
          "type": "string",
          "format": "uri"
        },
        "daily": {
          "type": "boolean"
        },
        "sync": {
          "type": "boolean"
        },
        "bps": {
          "type": "integer",
          "minimum": 1,
          "maximum": 10000
        },
        "revision": {
          "type": "integer"
        }
      },
      "required": [
        "url",
        "daily",
        "sync",
        "bps",
        "revision"
      ],
      "additionalProperties": false
    },
    {
      "type": "object",
      "properties": {
        "model": {
          "type": "string"
        },
        "digest": {
          "type": "string"
        },
        "bps": {
          "type": [
            "integer",
            "null"
          ]
        },
        "amounts": {
          "type": "array",
          "items": {
            "type": [
              "string",
              "null"
            ]
          }
        },
        "revision": {
          "type": "integer"
        }
      },
      "required": [
        "model",
        "digest",
        "bps",
        "amounts",
        "revision"
      ],
      "additionalProperties": false
    }
  ]
}
```

## Responses

### HTTP 200

Platform extraction availability and nullable source with status, quotes, evidence, adjustments and failures.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "configured",
    "data"
  ],
  "properties": {
    "native_documents": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "suggested": {
      "type": [
        "object",
        "null"
      ],
      "properties": {
        "kind": {
          "type": "string",
          "enum": [
            "api",
            "doc"
          ]
        },
        "url": {
          "type": "string"
        }
      }
    },
    "configured": {
      "type": "boolean"
    },
    "data": {
      "type": [
        "object",
        "null"
      ]
    }
  }
}
```

### HTTP 400

Invalid source or adjustment

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 409

Stale revision or sync in progress

## Behavior and supported scope

Platform administrators only. API and document public prices and estimates are separate from active offers and selling prices. Revision zero creates a source. Set sync to queue extraction. Model overrides use the current snapshot digest and ordered amounts, with null entries inheriting the percentage. 10000 basis points represents the full price.

**Supported scope:** implemented
