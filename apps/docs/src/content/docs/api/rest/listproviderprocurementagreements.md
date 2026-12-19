---
title: "List procurement agreements for a Provider"
description: "GET /api/v1/admin/providers/{id}/agreements"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/{id}/agreements`

Platform administration only. Returns active, scheduled, draft, and optionally cancelled/historical procurement agreements scoped to the Provider, a specific credential, or its proven procurement account. Strictly excluded from customer surfaces.

Operation: `listProviderProcurementAgreements`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/{id}/agreements" \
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

### vendor_id

Location: **query**. Optional.

```json
{
  "type": "string",
  "format": "uuid"
}
```

### include_inactive

Location: **query**. Optional.

```json
{
  "type": "boolean"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Provider procurement agreements

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "array",
      "items": {
        "type": "object",
        "required": [
          "id",
          "provider_id",
          "scope_kind",
          "basis_kind",
          "currency",
          "timezone",
          "effective_from",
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
            "type": "string"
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
              "scheduled",
              "expired",
              "cancelled",
              "superseded"
            ]
          },
          "pricing_wait_status": {
            "type": "string"
          },
          "revision": {
            "type": "integer"
          },
          "raw_expression": {
            "type": [
              "string",
              "null"
            ]
          },
          "parse_status": {
            "type": "string"
          },
          "parse_gaps": {
            "type": "array",
            "items": {
              "type": "string"
            }
          },
          "terms": {
            "type": "array",
            "items": {
              "type": "object",
              "additionalProperties": true
            }
          },
          "computation_tree": {
            "type": "object",
            "additionalProperties": true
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

Platform administration required

## Behavior and supported scope

Platform administration only. Returns active, scheduled, draft, and optionally cancelled/historical procurement agreements scoped to the Provider, a specific credential, or its proven procurement account. Strictly excluded from customer surfaces.

**Supported scope:** implemented
