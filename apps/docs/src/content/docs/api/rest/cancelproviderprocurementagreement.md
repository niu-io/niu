---
title: "Cancel a Provider procurement agreement"
description: "POST /api/v1/admin/providers/{id}/agreements/{agreement_id}/cancel"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/{id}/agreements/{agreement_id}/cancel`

Platform administration only. Explicitly cancels an active, scheduled, or draft procurement agreement guarded by `expected_revision` without creating any replacement discount.

Operation: `cancelProviderProcurementAgreement`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/{id}/agreements/{agreement_id}/cancel" \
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

### agreement_id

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
    }
  }
}
```

## Responses

### HTTP 200

Cancelled procurement agreement record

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
        "status",
        "revision"
      ],
      "properties": {
        "id": {
          "type": "string",
          "format": "uuid"
        },
        "status": {
          "type": "string"
        },
        "revision": {
          "type": "integer"
        }
      }
    }
  }
}
```

### HTTP 400

Invalid expected_revision

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Agreement not found

### HTTP 409

Revision conflict

## Behavior and supported scope

Platform administration only. Explicitly cancels an active, scheduled, or draft procurement agreement guarded by `expected_revision` without creating any replacement discount.

**Supported scope:** implemented
