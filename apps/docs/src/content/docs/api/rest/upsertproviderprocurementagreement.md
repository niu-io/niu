---
title: "Create or revise a Provider procurement agreement"
description: "POST /api/v1/admin/providers/{id}/agreements"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/{id}/agreements`

Platform administration only. Persists a versioned procurement agreement scoped to a Provider account or credential revision without altering customer selling prices. Ambiguous expressions are saved strictly as draft (`parse_status = needs_clarification`). Returns 409 Conflict with `active_agreement` when `expected_revision` is stale.

Operation: `upsertProviderProcurementAgreement`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/{id}/agreements" \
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

## Request body

### application/json

**Required.**



```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "scope_kind",
    "basis_kind",
    "currency",
    "effective_from"
  ],
  "properties": {
    "vendor_id": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid"
    },
    "vendor_revision": {
      "type": [
        "integer",
        "null"
      ]
    },
    "account_scope_key": {
      "type": [
        "string",
        "null"
      ]
    },
    "scope_kind": {
      "type": "string",
      "enum": [
        "account",
        "credential",
        "model"
      ]
    },
    "model_aliases": {
      "type": "array",
      "items": {
        "type": "string"
      }
    },
    "basis_kind": {
      "type": "string",
      "enum": [
        "official_list",
        "channel_advertised",
        "custom_net"
      ]
    },
    "currency": {
      "type": "string",
      "pattern": "^[A-Z]{3}$"
    },
    "timezone": {
      "type": "string"
    },
    "effective_from": {
      "type": "string",
      "format": "date-time"
    },
    "effective_until": {
      "type": [
        "string",
        "null"
      ],
      "format": "date-time"
    },
    "status": {
      "type": "string",
      "enum": [
        "draft",
        "active",
        "scheduled"
      ]
    },
    "pricing_wait_status": {
      "type": "string"
    },
    "expected_revision": {
      "type": [
        "integer",
        "null"
      ]
    },
    "publish_at_cost_consent": {
      "type": "boolean",
      "default": false,
      "description": "With verify_model, publish a missing standard price at verified cost for this model only. Preserves existing prices and customer access."
    },
    "settlement_quote": {
      "type": "object",
      "additionalProperties": false,
      "required": [
        "currency",
        "rate",
        "confirmed",
        "bands"
      ],
      "description": "Instead of terms, an explicitly confirmed single-model fixed settlement schedule. With verify_model and custom_net, multiply each source rate by target units per source unit and round up to a nano. The agreement currency must match the platform.",
      "properties": {
        "purchase_request_fee_nanos": {
          "type": "string",
          "pattern": "^[0-9]+$",
          "description": "Source nanounits per completed provider attempt, converted independently from token rates."
        },
        "currency": {
          "type": "string",
          "enum": [
            "USD",
            "CNY"
          ]
        },
        "rate": {
          "type": "string",
          "description": "Positive decimal, at most nine fractional digits."
        },
        "confirmed": {
          "const": true
        },
        "bands": {
          "type": "array",
          "minItems": 1,
          "maxItems": 33,
          "items": {
            "type": "object",
            "description": "ContextPriceTier in source nanos per million tokens. The first threshold is 0.",
            "required": [
              "minimum_input_tokens",
              "prompt_rate",
              "completion_rate"
            ],
            "properties": {
              "minimum_input_tokens": {
                "type": "string"
              },
              "prompt_rate": {
                "type": "string"
              },
              "completion_rate": {
                "type": "string"
              },
              "cached_prompt_rate": {
                "type": [
                  "string",
                  "null"
                ]
              },
              "cache_write_prompt_rate": {
                "type": [
                  "string",
                  "null"
                ]
              },
              "reasoning_completion_rate": {
                "type": [
                  "string",
                  "null"
                ]
              }
            }
          }
        }
      }
    },
    "verify_model": {
      "type": "boolean",
      "default": false,
      "description": "Authorize one model verification on this credential, capped at 0.002 in the agreement currency (USD or CNY)."
    },
    "raw_expression": {
      "type": [
        "string",
        "null"
      ]
    },
    "terms": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": true
      }
    },
    "idempotency_key": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid"
    }
  }
}
```

## Responses

### HTTP 201

Procurement agreement saved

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
        "provider_id",
        "status",
        "revision"
      ],
      "properties": {
        "id": {
          "type": "string",
          "format": "uuid"
        },
        "provider_id": {
          "type": "string",
          "format": "uuid"
        },
        "status": {
          "type": "string"
        },
        "revision": {
          "type": "integer"
        },
        "parse_status": {
          "type": "string"
        }
      }
    }
  }
}
```

### HTTP 400

Invalid agreement scope, currency, or cancellation expression

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 409

Revision conflict with latest active_agreement snapshot

## Behavior and supported scope

Platform administration only. Persists a versioned procurement agreement scoped to a Provider account or credential revision without altering customer selling prices. Ambiguous expressions are saved strictly as draft (`parse_status = needs_clarification`). Returns 409 Conflict with `active_agreement` when `expected_revision` is stale.

**Supported scope:** implemented
