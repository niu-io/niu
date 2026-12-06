---
title: "Convert spendable legacy customer balance into another currency"
description: "POST /api/v1/organizations/{organization}/billing/conversions"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/organizations/{organization}/billing/conversions`

Explicit platform administration required. Atomically debits genuinely available positive posted balance (never borrowing credit limits or touching active reservations) from source_currency and credits the exact integer-converted amount into target_currency using paired immutable adjustment ledger entries. Exact retries with the same organization-scoped idempotency_key and matching payload return the original receipt; differing reuse returns 409 Conflict.

Operation: `convertCustomerBalance`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/organizations/{organization}/billing/conversions" \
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

## Request body

### application/json

**Required.**



```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "source_currency",
    "target_currency",
    "exchange_rate",
    "reason",
    "idempotency_key"
  ],
  "properties": {
    "source_currency": {
      "type": "string",
      "pattern": "^[A-Z]{3}$"
    },
    "target_currency": {
      "type": "string",
      "pattern": "^[A-Z]{3}$"
    },
    "source_amount_nanos": {
      "type": [
        "string",
        "null"
      ],
      "pattern": "^[1-9][0-9]{0,18}$",
      "description": "Optional exact positive nanounits to debit from source_currency. Omit to convert the entire positive spendable posted balance."
    },
    "exchange_rate": {
      "type": "string",
      "pattern": "^[0-9]{1,12}(\\.[0-9]{1,9})?$",
      "description": "Exact decimal target-per-source multiplier (for example '7.0' or '7.25'). Computed with exact integer arithmetic."
    },
    "reason": {
      "type": "string",
      "minLength": 1,
      "maxLength": 500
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

Immutable balance conversion receipt

### HTTP 400

Invalid currency, amount, exchange rate, or reason

### HTTP 401

Authentication required

### HTTP 402

Insufficient spendable source currency balance

### HTTP 403

Explicit platform administration required

### HTTP 409

Unknown organization or conflicting idempotency key

## Behavior and supported scope

Explicit platform administration required. Atomically debits genuinely available positive posted balance (never borrowing credit limits or touching active reservations) from source_currency and credits the exact integer-converted amount into target_currency using paired immutable adjustment ledger entries. Exact retries with the same organization-scoped idempotency_key and matching payload return the original receipt; differing reuse returns 409 Conflict.

**Supported scope:** implemented
