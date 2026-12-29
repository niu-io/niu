---
title: "Record a Provider statement for one uncertain platform expense"
description: "POST /api/v1/admin/providers/connections/{id}/expenses/{expense}/reconcile"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/expenses/{expense}/reconcile`

Platform administrators only. Use the X-Client-Request-Id observed by the Provider, the SHA-256 of its request identifier in UTF-8 and the digest of the original receipt for this one request. The caller attests the source. Hashes detect reuse and do not authenticate the issuer. For executed requests include all five token counts, including cache reads and writes in prompt tokens and reasoning in completion tokens. For not_executed require explicit confirmation of non-execution, zero cost and null usage. Supply the exact purchase amount as a decimal string in nanounits. Only terminal jobs qualify. Exact repeats return the saved outcome. No inference, customer charge or route activation occurs.

Operation: `reconcileProviderProbeExpense`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/expenses/{expense}/reconcile" \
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

### expense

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
    "job_id",
    "vendor_revision",
    "model_alias",
    "upstream_model",
    "currency",
    "client_request_id",
    "provider_request_id_sha256",
    "receipt_sha256",
    "provider_confirmed",
    "outcome",
    "actual_cost_nanos",
    "usage"
  ],
  "properties": {
    "job_id": {
      "type": "string",
      "format": "uuid"
    },
    "vendor_revision": {
      "type": "integer",
      "minimum": 1,
      "format": "int64"
    },
    "model_alias": {
      "type": "string"
    },
    "upstream_model": {
      "type": "string"
    },
    "currency": {
      "type": "string",
      "pattern": "^[A-Z]{3}$"
    },
    "client_request_id": {
      "type": "string",
      "format": "uuid"
    },
    "provider_request_id_sha256": {
      "type": "string",
      "pattern": "^[0-9a-f]{64}$"
    },
    "receipt_sha256": {
      "type": "string",
      "pattern": "^[0-9a-f]{64}$"
    },
    "provider_confirmed": {
      "type": "boolean",
      "enum": [
        true
      ]
    },
    "outcome": {
      "type": "string",
      "enum": [
        "executed",
        "not_executed"
      ]
    },
    "actual_cost_nanos": {
      "type": "string",
      "pattern": "^(0|[1-9][0-9]*)$"
    },
    "usage": {
      "oneOf": [
        {
          "type": "object",
          "additionalProperties": false,
          "required": [
            "prompt_tokens",
            "cached_input_tokens",
            "cache_write_tokens",
            "completion_tokens",
            "reasoning_tokens"
          ],
          "properties": {
            "prompt_tokens": {
              "type": "integer",
              "minimum": 1,
              "format": "int64"
            },
            "cached_input_tokens": {
              "type": "integer",
              "minimum": 0,
              "format": "int64"
            },
            "cache_write_tokens": {
              "type": "integer",
              "minimum": 0,
              "format": "int64"
            },
            "completion_tokens": {
              "type": "integer",
              "minimum": 0,
              "format": "int64"
            },
            "reasoning_tokens": {
              "type": "integer",
              "minimum": 0,
              "format": "int64"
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

Recorded or replayed expense

Content type: `application/json`.

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "id",
        "job_id",
        "settlement_status",
        "actual_cost_nanos",
        "currency",
        "receipt_sha256",
        "replayed"
      ],
      "properties": {
        "id": {
          "type": "string",
          "format": "uuid"
        },
        "job_id": {
          "type": "string",
          "format": "uuid"
        },
        "settlement_status": {
          "type": "string",
          "enum": [
            "settled",
            "released_not_executed"
          ]
        },
        "actual_cost_nanos": {
          "type": "string",
          "pattern": "^(0|[1-9][0-9]*)$"
        },
        "currency": {
          "type": "string",
          "pattern": "^[A-Z]{3}$"
        },
        "receipt_sha256": {
          "type": "string",
          "pattern": "^[0-9a-f]{64}$"
        },
        "replayed": {
          "type": "boolean"
        }
      }
    }
  }
}
```

### HTTP 400

Invalid input

### HTTP 401

An administrator credential is required

### HTTP 403

Platform administrator access is required

### HTTP 404

No platform expense for this connection

### HTTP 409

Ineligible job, conflicting evidence or reused receipt

### HTTP 413

The statement exceeds 8192 bytes

### HTTP 503

The database is unavailable or busy

## Behavior and supported scope

Platform administrators only. Use the X-Client-Request-Id observed by the Provider, the SHA-256 of its request identifier in UTF-8 and the digest of the original receipt for this one request. The caller attests the source. Hashes detect reuse and do not authenticate the issuer. For executed requests include all five token counts, including cache reads and writes in prompt tokens and reasoning in completion tokens. For not_executed require explicit confirmation of non-execution, zero cost and null usage. Supply the exact purchase amount as a decimal string in nanounits. Only terminal jobs qualify. Exact repeats return the saved outcome. No inference, customer charge or route activation occurs.

**Supported scope:** implemented
