---
title: "Read platform bank wire transfer details"
description: "GET /api/v1/admin/payments/bank"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/payments/bank`

Platform administration required. Returns the current revision and optional bank transfer instructions configured for manual customer top-ups.

Operation: `getPlatformBankPaymentDetails`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/payments/bank" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

No path, query, or header parameters are declared.

## Request body

No request body is declared.

## Responses

### HTTP 200

Current bank transfer configuration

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
        "revision",
        "details"
      ],
      "properties": {
        "revision": {
          "type": "string",
          "pattern": "^[0-9]+$"
        },
        "details": {
          "oneOf": [
            {
              "type": "object",
              "additionalProperties": false,
              "required": [
                "beneficiary",
                "bank",
                "account",
                "currency"
              ],
              "properties": {
                "beneficiary": {
                  "type": "string",
                  "minLength": 1,
                  "maxLength": 200
                },
                "bank": {
                  "type": "string",
                  "minLength": 1,
                  "maxLength": 200
                },
                "account": {
                  "type": "string",
                  "minLength": 1,
                  "maxLength": 200
                },
                "currency": {
                  "type": "string",
                  "pattern": "^[A-Z]{3}$"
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
  }
}
```

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

## Behavior and supported scope

Platform administration required. Returns the current revision and optional bank transfer instructions configured for manual customer top-ups.

**Supported scope:** implemented
