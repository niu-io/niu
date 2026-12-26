---
title: "Save or clear platform bank wire transfer details"
description: "PUT /api/v1/admin/payments/bank"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/admin/payments/bank`

Platform administration with write permission required. Guarded by optimistic revision. Pass details: null to clear configured bank instructions. Never records customer funding.

Operation: `savePlatformBankPaymentDetails`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/admin/payments/bank" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

No path, query, or header parameters are declared.

## Request body

### application/json

**Required.**



```json
{
  "type": "object",
  "additionalProperties": false,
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
```

## Responses

### HTTP 200

Saved bank transfer configuration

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

### HTTP 400

Invalid revision or incomplete bank details

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 409

Revision conflict

## Behavior and supported scope

Platform administration with write permission required. Guarded by optimistic revision. Pass details: null to clear configured bank instructions. Never records customer funding.

**Supported scope:** implemented
