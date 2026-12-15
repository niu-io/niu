---
title: "Read customer-scoped bank transfer instructions with organization memo"
description: "GET /api/v1/organizations/{organization}/billing/bank"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/organizations/{organization}/billing/bank`

Authorized billing reader for the organization required. Returns null when bank transfer details are not configured.

Operation: `getCustomerBankPaymentDetails`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/organizations/{organization}/billing/bank" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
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

No request body is declared.

## Responses

### HTTP 200

Customer bank transfer instructions or null

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "oneOf": [
        {
          "type": "object",
          "required": [
            "beneficiary",
            "bank",
            "account",
            "currency",
            "memo"
          ],
          "properties": {
            "beneficiary": {
              "type": "string"
            },
            "bank": {
              "type": "string"
            },
            "account": {
              "type": "string"
            },
            "currency": {
              "type": "string",
              "pattern": "^[A-Z]{3}$"
            },
            "memo": {
              "type": "string"
            }
          }
        },
        {
          "type": "null"
        }
      ]
    }
  }
}
```

### HTTP 401

Authentication required

### HTTP 404

Organization unavailable in authorized scope

## Behavior and supported scope

Authorized billing reader for the organization required. Returns null when bank transfer details are not configured.

**Supported scope:** implemented
