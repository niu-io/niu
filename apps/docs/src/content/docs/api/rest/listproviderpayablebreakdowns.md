---
title: "List itemized Provider payable breakdowns"
description: "GET /api/v1/admin/providers/{id}/breakdowns"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/{id}/breakdowns`

Platform administration only. Returns per-attempt procurement payable breakdowns including pinned agreement revision, supported vs. unsupported modality/pricing dimensions, exact decimal integer nanounit amounts, and reconciliation status. Uncertain payables remain pending reconciliation and are never silently coerced to zero.

Operation: `listProviderPayableBreakdowns`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/{id}/breakdowns" \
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

### after

Location: **query**. Optional.

```json
{
  "type": "string",
  "format": "uuid"
}
```

### only_pending

Location: **query**. Optional.

```json
{
  "type": "boolean"
}
```

### limit

Location: **query**. Optional.

```json
{
  "type": "integer",
  "minimum": 1,
  "maximum": 200
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Itemized Provider payable breakdowns

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "next_after": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid"
    },
    "data": {
      "type": "array",
      "items": {
        "type": "object",
        "required": [
          "attempt_id",
          "currency",
          "reconciliation_status"
        ],
        "properties": {
          "attempt_id": {
            "type": "string",
            "format": "uuid"
          },
          "currency": {
            "type": "string"
          },
          "reconciliation_status": {
            "type": "string"
          },
          "computed_amount_nanos": {
            "type": [
              "string",
              "null"
            ]
          },
          "reconciled_amount_nanos": {
            "type": [
              "string",
              "null"
            ]
          },
          "reserved_upper_bound_nanos": {
            "type": [
              "string",
              "null"
            ]
          },
          "supported_dimensions": {
            "type": "array",
            "items": {
              "type": "object",
              "additionalProperties": true
            }
          },
          "unsupported_dimensions": {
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
}
```

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

## Behavior and supported scope

Platform administration only. Returns per-attempt procurement payable breakdowns including pinned agreement revision, supported vs. unsupported modality/pricing dimensions, exact decimal integer nanounit amounts, and reconciliation status. Uncertain payables remain pending reconciliation and are never silently coerced to zero.

**Supported scope:** implemented
