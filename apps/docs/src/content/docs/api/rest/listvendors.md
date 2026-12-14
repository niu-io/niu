---
title: "List Provider API-key configurations without credentials"
description: "GET /api/v1/admin/providers/connections"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/connections`

Returns every matching configuration, including disabled configurations, in one data array. Optional Provider filtering uses explicit business ownership. No pagination or silent row cap; response memory grows with list size. Requires installation administration or an explicitly granted platform administrator. Each configuration has independent credentials and model bindings. Credentials are write-only and never returned.

Operation: `listVendors`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/connections" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### supplier

Location: **query**. Optional. Filter by explicit Provider business ownership; no name matching or unassociated fallback. Platform administration is required. A missing or deleted Provider returns 404; an active Provider without configurations returns an empty data array.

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

Vendor metadata. All management responses use Cache-Control no-store.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": [
          "id",
          "name",
          "adapter",
          "api_base",
          "enabled",
          "revision",
          "has_credential"
        ],
        "properties": {
          "id": {
            "type": "string",
            "format": "uuid"
          },
          "name": {
            "type": "string"
          },
          "adapter": {
            "type": "string",
            "enum": [
              "openrouter",
              "openai",
              "anthropic",
              "gemini",
              "ark"
            ]
          },
          "api_base": {
            "type": "string",
            "format": "uri"
          },
          "enabled": {
            "type": "boolean"
          },
          "revision": {
            "type": "integer",
            "minimum": 1
          },
          "has_credential": {
            "type": "boolean"
          },
          "integration_type": {
            "type": "string",
            "readOnly": true
          },
          "key_ordinal": {
            "type": [
              "integer",
              "null"
            ],
            "minimum": 1,
            "readOnly": true
          },
          "credential_hint": {
            "type": [
              "string",
              "null"
            ],
            "readOnly": true,
            "description": "Safe masked suffix for authorized administrators only; null for short or legacy un-hinted keys."
          },
          "credential_effective_revision": {
            "type": "integer",
            "minimum": 1,
            "readOnly": true
          },
          "credential_rotated_at": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time",
            "readOnly": true
          },
          "created_at": {
            "type": "string",
            "format": "date-time",
            "readOnly": true
          },
          "updated_at": {
            "type": "string",
            "format": "date-time",
            "readOnly": true
          },
          "verification_status": {
            "type": "string",
            "enum": [
              "unverified",
              "verifying",
              "verified",
              "failed",
              "transient_error"
            ],
            "readOnly": true
          },
          "verification_started_at": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time",
            "readOnly": true
          },
          "last_verified_at": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time",
            "readOnly": true
          },
          "last_verification_error": {
            "type": [
              "string",
              "null"
            ],
            "readOnly": true
          },
          "next_verification_at": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time",
            "readOnly": true
          },
          "pending_operation": {
            "type": [
              "string",
              "null"
            ],
            "enum": [
              "connect",
              "replace",
              "resume",
              null
            ],
            "readOnly": true
          },
          "pending_started_at": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time",
            "readOnly": true
          },
          "pending_error": {
            "type": [
              "string",
              "null"
            ],
            "readOnly": true
          },
          "pending_next_check_at": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time",
            "readOnly": true
          },
          "last_used_at": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time",
            "readOnly": true,
            "description": "Most recent dispatched business traffic timestamp for the current key version; excludes verification probes and prior rotated keys."
          },
          "active_job": {
            "type": [
              "object",
              "null"
            ],
            "readOnly": true
          },
          "cooling_down": {
            "type": "boolean",
            "readOnly": true,
            "description": "Whether this credential is currently paused by the passive safe-failure circuit breaker."
          },
          "cooldown_until": {
            "type": [
              "string",
              "null"
            ],
            "format": "date-time",
            "readOnly": true,
            "description": "Timestamp when the active credential cooldown expires, or null when not cooling down."
          },
          "owner_funded": {
            "type": "boolean",
            "readOnly": true,
            "description": "Configuration-list metadata identifying a credential paid directly by one account. Not accepted in configuration writes."
          },
          "access_scope": {
            "type": "string",
            "enum": [
              "commercial",
              "personal",
              "internal"
            ],
            "readOnly": true,
            "description": "Effective credential access scope. commercial is shared commercial supply; personal is restricted to its funding account; internal is an owner-funded credential shared with every organization while Internal use is active and restricted to its funding account in Resale."
          },
          "supplier": {
            "type": [
              "object",
              "null"
            ],
            "description": "Provider ownership on configuration-list reads; credentials and commercial data are excluded.",
            "required": [
              "id",
              "name"
            ],
            "additionalProperties": false,
            "properties": {
              "id": {
                "type": "string",
                "format": "uuid"
              },
              "name": {
                "type": "string"
              }
            }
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

Selected Provider does not exist or has been deleted.

## Behavior and supported scope

Returns every matching configuration, including disabled configurations, in one data array. Optional Provider filtering uses explicit business ownership. No pagination or silent row cap; response memory grows with list size. Requires installation administration or an explicitly granted platform administrator. Each configuration has independent credentials and model bindings. Credentials are write-only and never returned.

**Supported scope:** implemented
