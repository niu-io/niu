---
title: "Reconcile a pending Provider payable breakdown against invoice evidence"
description: "POST /api/v1/admin/providers/attempts/{attempt_id}/reconcile"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/attempts/{attempt_id}/reconcile`

Platform administration only. Records an exact non-negative 64-bit integer nanounit payable (accepted as a decimal integer string or integer up to i64::MAX) and variance reason for a pending or uncertain attempt, updating unified payables and financial summaries with an audit trail.

Operation: `reconcileProviderAttemptPayable`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/attempts/{attempt_id}/reconcile" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### attempt_id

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
    "reconciled_amount_nanos",
    "variance_reason"
  ],
  "properties": {
    "reconciled_amount_nanos": {
      "description": "Exact non-negative nanounit payable as a decimal integer string (preferred to prevent floating-point loss) or integer up to i64::MAX.",
      "oneOf": [
        {
          "type": "string",
          "pattern": "^[0-9]{1,19}$"
        },
        {
          "type": "integer",
          "minimum": 0
        }
      ]
    },
    "variance_reason": {
      "type": "string",
      "minLength": 1,
      "maxLength": 500
    }
  }
}
```

## Responses

### HTTP 200

Reconciled Provider payable breakdown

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
        "attempt_id",
        "reconciliation_status"
      ],
      "properties": {
        "attempt_id": {
          "type": "string",
          "format": "uuid"
        },
        "reconciliation_status": {
          "type": "string"
        },
        "reconciled_amount_nanos": {
          "type": [
            "string",
            "null"
          ]
        },
        "variance_reason": {
          "type": [
            "string",
            "null"
          ]
        }
      },
      "additionalProperties": true
    }
  }
}
```

### HTTP 400

Invalid nanounit amount or empty variance_reason

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Attempt breakdown not found

## Behavior and supported scope

Platform administration only. Records an exact non-negative 64-bit integer nanounit payable (accepted as a decimal integer string or integer up to i64::MAX) and variance reason for a pending or uncertain attempt, updating unified payables and financial summaries with an audit trail.

**Supported scope:** implemented
