---
title: "Run a budgeted, idempotent live verification probe on enabled models of a Provider connection"
description: "POST /api/v1/admin/providers/connections/{id}/health"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/health`

Platform administration required. Requires explicit probe_budget_authorized=true, a client-supplied idempotency_key (body or Idempotency-Key header), verified procurement pricing, and a pre-dispatch reservation within probe_budget_cap_nanos (default 2000000 nanos = $0.002). The reservation includes an allowance for Provider input templates and a bounded generation limit. Provider-reported actual costs are recorded in full. A cost above its reservation blocks further paid dispatches in this job. Replays with the same idempotency_key return durable results without resending upstream requests. Recovery requires usable output, a matching model, usage within the reservation and recorded settlement. The unhealthy count includes all probes that did not establish health. For free read-only catalog checks without inference charges, call POST /api/v1/admin/providers/connections/{id}/check.

Operation: `probeVendorModelHealth`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/health" \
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
    "probe_budget_authorized",
    "idempotency_key"
  ],
  "properties": {
    "aliases": {
      "type": "array",
      "maxItems": 50,
      "items": {
        "type": "string",
        "minLength": 1,
        "maxLength": 200
      }
    },
    "limit": {
      "type": "integer",
      "minimum": 1,
      "maximum": 50
    },
    "expected_revision": {
      "type": "integer",
      "minimum": 1,
      "description": "Credential revision approved for this run."
    },
    "expected_model_revision": {
      "type": "integer",
      "minimum": 1,
      "description": "Pin a saved model revision before a paid check. Requires exactly one explicit alias."
    },
    "probe_budget_authorized": {
      "type": "boolean"
    },
    "probe_budget_currency": {
      "type": "string",
      "enum": [
        "USD",
        "CNY"
      ],
      "default": "USD"
    },
    "probe_budget_cap_nanos": {
      "type": "integer",
      "minimum": 0,
      "maximum": 50000000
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

Budgeted per-model probe summary and expense accounting wrapped in data.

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
        "job_id",
        "replayed",
        "probed",
        "healthy",
        "unhealthy",
        "skipped",
        "probe_budget_cap_nanos",
        "probe_spent_nanos",
        "results"
      ],
      "properties": {
        "job_id": {
          "type": "string",
          "format": "uuid"
        },
        "replayed": {
          "type": "boolean"
        },
        "probed": {
          "type": "integer",
          "minimum": 0
        },
        "healthy": {
          "type": "integer",
          "minimum": 0
        },
        "unhealthy": {
          "type": "integer",
          "minimum": 0
        },
        "skipped": {
          "type": "integer",
          "minimum": 0
        },
        "probe_budget_cap_nanos": {
          "type": "integer",
          "minimum": 0
        },
        "probe_spent_nanos": {
          "type": "integer",
          "minimum": 0
        },
        "results": {
          "type": "array",
          "items": {
            "type": "object",
            "required": [
              "alias",
              "upstream_model",
              "status",
              "http_status",
              "duration_ms"
            ],
            "properties": {
              "alias": {
                "type": "string"
              },
              "upstream_model": {
                "type": "string"
              },
              "status": {
                "type": "string",
                "enum": [
                  "healthy",
                  "refused",
                  "region_unavailable",
                  "not_found",
                  "credentials_rejected",
                  "rate_limited",
                  "capability_unconfirmed",
                  "uncertain",
                  "skipped_unpriced",
                  "skipped_unbounded",
                  "skipped_budget_exhausted",
                  "skipped_changed",
                  "skipped_retry_after_active",
                  "error"
                ]
              },
              "http_status": {
                "type": [
                  "integer",
                  "null"
                ]
              },
              "duration_ms": {
                "type": "integer",
                "minimum": 0
              },
              "reserved_bound_nanos": {
                "type": [
                  "integer",
                  "null"
                ]
              },
              "actual_cost_nanos": {
                "type": [
                  "integer",
                  "null"
                ]
              },
              "retry_after_seconds": {
                "type": [
                  "integer",
                  "null"
                ]
              },
              "retry_after_until": {
                "type": [
                  "string",
                  "null"
                ],
                "format": "date-time"
              }
            }
          }
        }
      }
    }
  }
}
```

### HTTP 400

Missing probe_budget_authorized=true, missing idempotency_key, invalid payload, or connection has no stored API key.

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

Provider connection does not exist.

### HTTP 409

Credential or model revision mismatch, idempotency key reused with different target or parameters, or probe job already running.

### HTTP 429

An explicit upstream Retry-After wait window is still active for the target credential/models; probing is blocked until it elapses.

### HTTP 503

Credential decryption or storage unavailable.

## Behavior and supported scope

Platform administration required. Requires explicit probe_budget_authorized=true, a client-supplied idempotency_key (body or Idempotency-Key header), verified procurement pricing, and a pre-dispatch reservation within probe_budget_cap_nanos (default 2000000 nanos = $0.002). The reservation includes an allowance for Provider input templates and a bounded generation limit. Provider-reported actual costs are recorded in full. A cost above its reservation blocks further paid dispatches in this job. Replays with the same idempotency_key return durable results without resending upstream requests. Recovery requires usable output, a matching model, usage within the reservation and recorded settlement. The unhealthy count includes all probes that did not establish health. For free read-only catalog checks without inference charges, call POST /api/v1/admin/providers/connections/{id}/check.

**Supported scope:** implemented
