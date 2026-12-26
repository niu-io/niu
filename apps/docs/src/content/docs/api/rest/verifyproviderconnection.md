---
title: "Start bounded live verification on a saved Provider credential"
description: "POST /api/v1/admin/providers/connections/{id}/verify"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/verify`

Platform administration only. Starts a lease-fenced verification job on an existing credential revision without re-entering the secret. Enforces explicit operator consent before publishing standard selling prices.

Operation: `verifyProviderConnection`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/verify" \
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
    "upstream_models": {
      "type": "array",
      "minItems": 1,
      "maxItems": 500,
      "uniqueItems": true,
      "items": {
        "type": "string",
        "minLength": 1,
        "maxLength": 200
      },
      "description": "Exact upstream IDs from this key’s catalog. Import and verify only this selection. Omit for full discovery. Up to three live checks per job within the authorized budget."
    },
    "expected_revision": {
      "type": "integer",
      "minimum": 1
    },
    "probe_budget_authorized": {
      "type": "boolean"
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

Verification job started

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
        "status"
      ],
      "properties": {
        "id": {
          "type": "string",
          "format": "uuid"
        },
        "status": {
          "type": "string"
        }
      },
      "additionalProperties": true
    }
  }
}
```

### HTTP 400

Invalid revision or missing publication consent

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Credential not found

### HTTP 409

Stale credential revision or active job conflict

## Behavior and supported scope

Platform administration only. Starts a lease-fenced verification job on an existing credential revision without re-entering the secret. Enforces explicit operator consent before publishing standard selling prices.

**Supported scope:** implemented
