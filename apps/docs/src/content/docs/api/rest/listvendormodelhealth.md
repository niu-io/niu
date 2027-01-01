---
title: "List per-model upstream health observations for a Provider connection"
description: "GET /api/v1/admin/providers/connections/{id}/health"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/connections/{id}/health`

Platform administration required. Returns recorded per-model health entries (refused 403, region_unavailable 451/403, rate_limited 429, not_found 404, or verified healthy) for this upstream API-key connection, including the remaining cooldown, pending verification and automatic recovery state. Healthy observations must match the current key, upstream model and serving revisions. A healthy observation alone does not establish public availability. Credentials are never returned.

Operation: `listVendorModelHealth`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/health" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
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

No request body is declared.

## Responses

### HTTP 200

Recorded per-model health entries wrapped in data.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "recovery": {
      "type": [
        "object",
        "null"
      ],
      "required": [
        "version",
        "active",
        "currency",
        "cap_nanos",
        "allocated_nanos",
        "expires_at"
      ],
      "properties": {
        "version": {
          "type": "integer",
          "minimum": 0
        },
        "active": {
          "type": "boolean"
        },
        "currency": {
          "type": [
            "string",
            "null"
          ],
          "enum": [
            "USD",
            "CNY",
            null
          ]
        },
        "cap_nanos": {
          "type": "integer",
          "minimum": 0,
          "maximum": 50000000
        },
        "allocated_nanos": {
          "type": "integer",
          "minimum": 0,
          "maximum": 50000000
        },
        "expires_at": {
          "type": [
            "string",
            "null"
          ],
          "format": "date-time"
        }
      }
    },
    "data": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": [
          "vendor_id",
          "model_alias",
          "status",
          "http_status",
          "consecutive_failures",
          "last_checked_at",
          "unhealthy_until",
          "active_unhealthy",
          "cooling_down",
          "awaiting_verification",
          "auto_recheck_state"
        ],
        "properties": {
          "vendor_id": {
            "type": "string",
            "format": "uuid"
          },
          "model_alias": {
            "type": "string"
          },
          "status": {
            "type": "string",
            "enum": [
              "healthy",
              "refused",
              "not_found",
              "region_unavailable",
              "rate_limited"
            ]
          },
          "http_status": {
            "type": [
              "integer",
              "null"
            ]
          },
          "consecutive_failures": {
            "type": "integer",
            "minimum": 0
          },
          "last_checked_at": {
            "type": "string",
            "format": "date-time"
          },
          "last_failure_at": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time"
          },
          "unhealthy_until": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time"
          },
          "retry_after_seconds": {
            "type": [
              "integer",
              "null"
            ],
            "minimum": 1
          },
          "retry_after_until": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time"
          },
          "retry_after_remaining_seconds": {
            "type": [
              "integer",
              "null"
            ],
            "minimum": 1
          },
          "active_unhealthy": {
            "type": "boolean"
          },
          "cooling_down": {
            "type": "boolean"
          },
          "awaiting_verification": {
            "type": "boolean"
          },
          "recovered_at": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time"
          },
          "recovery_evidence_source": {
            "type": [
              "string",
              "null"
            ]
          },
          "auto_recheck_state": {
            "type": "string"
          },
          "auto_recheck_blocked_reason": {
            "type": [
              "string",
              "null"
            ]
          }
        }
      }
    }
  }
}
```

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

Provider connection does not exist.

## Behavior and supported scope

Platform administration required. Returns recorded per-model health entries (refused 403, region_unavailable 451/403, rate_limited 429, not_found 404, or verified healthy) for this upstream API-key connection, including the remaining cooldown, pending verification and automatic recovery state. Healthy observations must match the current key, upstream model and serving revisions. A healthy observation alone does not establish public availability. Credentials are never returned.

**Supported scope:** implemented
