---
title: "Submit an external refund voucher reference for pending verification"
description: "POST /api/v1/organizations/{organization}/billing/units/purchases/{order}/reversals/{reversal}/receipt"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/organizations/{organization}/billing/units/purchases/{order}/reversals/{reversal}/receipt`

Platform administration required. Submits an external refund voucher reference for a cash-backed Credits purchase reversal, transitioning strictly to receipt_submitted_pending_verification. Manual operator input can never confirm an external refund (confirmed_external_refund requires cryptographic payment-channel refund verification matching merchant, original transaction, unique refund id, currency, and exact refund amount). Simulated and zero-cash-backing purchases, pending/unknown reversals, and terminal states are rejected with 409.

Operation: `submitCustomerUnitPurchaseRefundReceipt`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/organizations/{organization}/billing/units/purchases/{order}/reversals/{reversal}/receipt" \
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
    "external_reference",
    "expected_revision",
    "idempotency_key"
  ],
  "properties": {
    "external_channel": {
      "type": [
        "string",
        "null"
      ],
      "maxLength": 80
    },
    "external_reference": {
      "type": "string",
      "minLength": 1,
      "maxLength": 200
    },
    "note": {
      "type": [
        "string",
        "null"
      ],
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

Purchase reversal updated to receipt_submitted_pending_verification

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
        "external_refund_channel": {
          "type": [
            "string",
            "null"
          ]
        },
        "external_refund_reference": {
          "type": [
            "string",
            "null"
          ]
        }
      }
    }
  }
}
```

### HTTP 400

Invalid voucher fields

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Purchase reversal not found

### HTTP 409

Stale revision, already pending/terminal, duplicate reference, simulated purchase, or conflicting idempotency reuse

## Behavior and supported scope

Platform administration required. Submits an external refund voucher reference for a cash-backed Credits purchase reversal, transitioning strictly to receipt_submitted_pending_verification. Manual operator input can never confirm an external refund (confirmed_external_refund requires cryptographic payment-channel refund verification matching merchant, original transaction, unique refund id, currency, and exact refund amount). Simulated and zero-cash-backing purchases, pending/unknown reversals, and terminal states are rejected with 409.

**Supported scope:** implemented
