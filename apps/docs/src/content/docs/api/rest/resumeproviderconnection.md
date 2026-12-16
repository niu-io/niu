---
title: "Re-verify and resume a paused Provider credential"
description: "POST /api/v1/admin/providers/connections/{id}/resume"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/resume`

Platform administration only. Persists a durable re-verification job while keeping the credential paused and isolated until live auth, catalog, pricing, and bounded verification pass; then atomically re-enables ONLY verified models.

Operation: `resumeProviderConnection`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/resume" \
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
    },
    "probe_budget_currency": {
      "type": "string",
      "enum": [
        "USD",
        "CNY"
      ],
      "default": "USD"
    },
    "probe_budget_cap_nanos": {
      "type": [
        "integer",
        "null"
      ],
      "minimum": 0
    },
    "auto_publish_standard_price": {
      "type": "boolean"
    },
    "retail_publication_consent": {
      "type": "boolean"
    },
    "auto_publish_retail_margin_bps": {
      "type": [
        "integer",
        "null"
      ],
      "minimum": 0,
      "maximum": 9999
    },
    "idempotency_key": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid"
    }
  }
}
```

## Responses

### HTTP 202

Durable re-verification job accepted; credential remains paused until verified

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
        "status",
        "vendor",
        "job"
      ],
      "properties": {
        "status": {
          "type": "string",
          "enum": [
            "verifying"
          ]
        },
        "vendor": {
          "type": "object",
          "additionalProperties": true
        },
        "job": {
          "type": "object",
          "additionalProperties": true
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

Stale expected_revision or retired credential

## Behavior and supported scope

Platform administration only. Persists a durable re-verification job while keeping the credential paused and isolated until live auth, catalog, pricing, and bounded verification pass; then atomically re-enables ONLY verified models.

**Supported scope:** implemented
