---
title: "Create or revise a Provider procurement agreement"
description: "POST /api/v1/admin/providers/{id}/agreements"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/{id}/agreements`

Platform administration only. Persists a versioned procurement agreement scoped to a Provider account or credential revision without altering customer selling prices. Ambiguous expressions are saved strictly as draft (`parse_status = needs_clarification`). Returns 409 Conflict with `active_agreement` when `expected_revision` is stale.

Operation: `upsertProviderProcurementAgreement`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/{id}/agreements" \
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
    "scope_kind",
    "basis_kind",
    "currency",
    "effective_from"
  ],
  "properties": {
    "vendor_id": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid"
    },
    "vendor_revision": {
      "type": [
        "integer",
        "null"
      ]
    },
    "account_scope_key": {
      "type": [
        "string",
        "null"
      ]
    },
    "scope_kind": {
      "type": "string",
      "enum": [
        "account",
        "credential",
        "model"
      ]
    },
    "model_aliases": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "basis_kind": {
      "type": "string",
      "enum": [
        "official_list",
        "channel_advertised",
        "custom_net"
      ]
    },
    "currency": {
      "type": "string",
      "pattern": "^[A-Z]{3}$"
    },
    "timezone": {
      "type": "string"
    },
    "effective_from": {
      "type": "string",
      "format": "date-time"
    },
    "effective_until": {
      "type": [
        "string",
        "null"
      ],
      "format": "date-time"
    },
    "status": {
      "type": "string",
      "enum": [
        "draft",
        "active",
        "scheduled"
      ]
    },
    "pricing_wait_status": {
      "type": "string"
    },
    "expected_revision": {
      "type": [
        "integer",
        "null"
      ]
    },
    "publish_at_cost_consent": {
      "type": "boolean",
      "default": false,
      "description": "With verify_model, publish a missing standard price at verified cost for this model only. Preserves existing prices and customer access."
    },
    "verify_model": {
      "type": "boolean",
      "default": false,
      "description": "Authorize one model verification on this credential, capped at 0.002 in the agreement currency (USD or CNY)."
    },
    "raw_expression": {
      "type": [
        "string",
        "null"
      ]
    },
    "terms": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": true
      }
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

### HTTP 201

Procurement agreement saved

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
        "provider_id",
        "status",
        "revision"
      ],
      "properties": {
        "id": {
          "type": "string",
          "format": "uuid"
        },
        "provider_id": {
          "type": "string",
          "format": "uuid"
        },
        "status": {
          "type": "string"
        },
        "revision": {
          "type": "integer"
        },
        "parse_status": {
          "type": "string"
        }
      }
    }
  }
}
```

### HTTP 400

Invalid agreement scope, currency, or cancellation expression

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 409

Revision conflict with latest active_agreement snapshot

## Behavior and supported scope

Platform administration only. Persists a versioned procurement agreement scoped to a Provider account or credential revision without altering customer selling prices. Ambiguous expressions are saved strictly as draft (`parse_status = needs_clarification`). Returns 409 Conflict with `active_agreement` when `expected_revision` is stale.

**Supported scope:** implemented
