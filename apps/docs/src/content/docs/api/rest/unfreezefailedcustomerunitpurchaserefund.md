---
title: "Unfreeze original purchase ranges after a verified external refund failure"
description: "POST /api/v1/organizations/{organization}/billing/units/purchases/{order}/reversals/{reversal}/unfreeze"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/organizations/{organization}/billing/units/purchases/{order}/reversals/{reversal}/unfreeze`

Platform administration required. Releases frozen purchase lot ranges back to the customer's original cash-backed purchase lot ONLY when the reversal holds a verified external_refund_failed proof from the payment channel. Transitions irreversibly to external_refund_failed_unfrozen while preserving original reversal and failure audit records.

Operation: `unfreezeFailedCustomerUnitPurchaseRefund`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/organizations/{organization}/billing/units/purchases/{order}/reversals/{reversal}/unfreeze" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### organization

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
}
```

### order

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
}
```

### reversal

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
    "reason",
    "expected_revision",
    "idempotency_key"
  ],
  "properties": {
    "reason": {
      "type": "string",
      "minLength": 1,
      "maxLength": 500
    },
    "expected_revision": {
      "type": "string",
      "pattern": "^[1-9][0-9]*$"
    },
    "idempotency_key": {
      "type": "string",
      "format": "uuid"
    }
  }
}
```

## Responses

### HTTP 200

Purchase reversal unfrozen and original lot ranges restored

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
        "external_refund_status",
        "external_refund_revision"
      ],
      "properties": {
        "id": {
          "type": "string",
          "format": "uuid"
        },
        "external_refund_status": {
          "type": "string"
        },
        "external_refund_revision": {
          "type": "string"
        },
        "external_refund_unfrozen": {
          "type": "boolean"
        }
      }
    }
  }
}
```

### HTTP 400

Invalid reason or revision

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Purchase reversal not found

### HTTP 409

Reversal is not in verified external_refund_failed state, stale revision, or conflicting idempotency reuse

## Behavior and supported scope

Platform administration required. Releases frozen purchase lot ranges back to the customer's original cash-backed purchase lot ONLY when the reversal holds a verified external_refund_failed proof from the payment channel. Transitions irreversibly to external_refund_failed_unfrozen while preserving original reversal and failure audit records.

**Supported scope:** implemented
