---
title: "Create an encrypted Provider API-key configuration"
description: "POST /api/v1/admin/providers/connections"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections`

 Requires installation administration or an explicitly granted platform administrator. Each configuration has independent credentials and model bindings. Credentials are write-only and never returned.

Operation: `createVendor`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections" \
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
    "name",
    "adapter",
    "api_base",
    "api_key"
  ],
  "properties": {
    "name": {
      "type": "string",
      "minLength": 1,
      "maxLength": 100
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
      "format": "uri",
      "maxLength": 2048,
      "description": "HTTPS endpoint or HTTP loopback endpoint without URL credentials or query parameters."
    },
    "api_key": {
      "type": "string",
      "writeOnly": true,
      "minLength": 1,
      "maxLength": 8192
    },
    "enabled": {
      "type": "boolean",
      "default": true
    },
    "supplier_id": {
      "type": "string",
      "format": "uuid",
      "description": "Existing Provider business to own this API-key configuration. Mutually exclusive with create_supplier=true; ownership and creation commit atomically."
    },
    "personal_organization_id": {
      "type": "string",
      "format": "uuid",
      "description": "Internal use only: platform-administrator-selected account paying the Provider directly. Access scope is independent. Ownership is created atomically; routes remain owner-funded and do not require resale tariffs. Rejected in Resale mode."
    },
    "access_scope": {
      "type": "string",
      "enum": [
        "personal",
        "internal"
      ],
      "description": "Internal use only: explicit owner-funded credential access. personal restricts use to the funding account; internal shares the owner-funded credential with every organization while Internal use is active. Rejected in Resale mode, where connections are always shared commercial supply."
    },
    "create_supplier": {
      "type": "boolean",
      "default": false,
      "description": "Atomically create a Provider business with this name and its explicit configuration ownership link. Omission preserves legacy configuration-only creation."
    }
  }
}
```

## Responses

### HTTP 201

Created vendor metadata wrapped in data. The credential is never returned.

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
```

### HTTP 400

Invalid vendor configuration.

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 409

Vendor name already exists.

### HTTP 503

Storage or credential encryption unavailable.

## Behavior and supported scope

 Requires installation administration or an explicitly granted platform administrator. Each configuration has independent credentials and model bindings. Credentials are write-only and never returned.

**Supported scope:** implemented
