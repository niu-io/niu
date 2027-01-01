---
title: "Inspect pending or reconciled platform probe expenses"
description: "GET /api/v1/admin/providers/connections/{id}/expenses"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/connections/{id}/expenses`

Platform administrators only. Pages contain up to 50 platform-paid records, newest first. Follow next_before as before. A missing client_request_id means no correlated receipt can be submitted. This endpoint never calls a Provider.

Operation: `listProviderProbeExpenses`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/expenses" \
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

### before

Location: **query**. Optional.

```json
{
  "type": "string",
  "format": "uuid"
}
```

### status

Location: **query**. Optional.

```json
{
  "type": "string",
  "enum": [
    "pending",
    "reconciled"
  ],
  "default": "pending"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

A private page without request bodies or credentials

Content type: `application/json`.

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "data",
    "next_before"
  ],
  "properties": {
    "data": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": [
          "id",
          "job_id",
          "vendor_revision",
          "model_alias",
          "upstream_model",
          "currency",
          "job_kind",
          "job_status",
          "reserved_bound_nanos",
          "actual_cost_nanos",
          "settlement_status",
          "client_request_id",
          "receipt_sha256",
          "created_at",
          "settled_at"
        ],
        "properties": {
          "id": {
            "type": "string",
            "format": "uuid"
          },
          "job_id": {
            "type": "string",
            "format": "uuid"
          },
          "vendor_revision": {
            "type": "integer",
            "minimum": 1,
            "format": "int64"
          },
          "model_alias": {
            "type": "string"
          },
          "upstream_model": {
            "type": "string"
          },
          "currency": {
            "type": "string",
            "pattern": "^[A-Z]{3}$"
          },
          "job_kind": {
            "type": "string"
          },
          "job_status": {
            "type": "string"
          },
          "reserved_bound_nanos": {
            "type": "string",
            "pattern": "^(0|[1-9][0-9]*)$"
          },
          "actual_cost_nanos": {
            "type": [
              "string",
              "null"
            ]
          },
          "settlement_status": {
            "type": "string",
            "enum": [
              "reconciliation_required",
              "settled",
              "released_not_executed"
            ]
          },
          "client_request_id": {
            "type": [
              "string",
              "null"
            ],
            "format": "uuid"
          },
          "receipt_sha256": {
            "type": [
              "string",
              "null"
            ]
          },
          "created_at": {
            "type": "string",
            "format": "date-time"
          },
          "settled_at": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time"
          }
        }
      }
    },
    "next_before": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid"
    }
  }
}
```

### HTTP 400

Invalid input

### HTTP 401

An administrator credential is required

### HTTP 403

Platform administrator access is required

### HTTP 503

The database is unavailable or busy

## Behavior and supported scope

Platform administrators only. Pages contain up to 50 platform-paid records, newest first. Follow next_before as before. A missing client_request_id means no correlated receipt can be submitted. This endpoint never calls a Provider.

**Supported scope:** implemented
