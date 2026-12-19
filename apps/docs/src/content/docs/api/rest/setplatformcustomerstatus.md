---
title: "Suspend or reactivate a customer organization while preserving financial history"
description: "PUT /api/v1/admin/customers/{customer}/status"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/admin/customers/{customer}/status`

Explicit platform administration required. Suspending a customer immediately blocks new inference dispatches across all its API keys while allowing in-flight attempts to settle and keeping all financial ledgers, balances, and request history read-only and non-deletable.

Operation: `setPlatformCustomerStatus`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/admin/customers/{customer}/status" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### customer

Location: **path**. **Required.**

```json
{
  "type": "string"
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
    "active"
  ],
  "properties": {
    "active": {
      "type": "boolean"
    },
    "reason": {
      "type": [
        "string",
        "null"
      ],
      "maxLength": 500
    }
  }
}
```

## Responses

### HTTP 200

Updated customer lifecycle status and in-flight settlement counts

### HTTP 400

Invalid reason

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Customer not found

## Behavior and supported scope

Explicit platform administration required. Suspending a customer immediately blocks new inference dispatches across all its API keys while allowing in-flight attempts to settle and keeping all financial ledgers, balances, and request history read-only and non-deletable.

**Supported scope:** implemented
