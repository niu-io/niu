---
title: "Update Provider connection metadata or attach a key to a credential-less connection"
description: "PUT /api/v1/admin/providers/connections/{id}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/admin/providers/connections/{id}`

Adapter is immutable. Updates metadata (name, api_base, enabled) without clearing upstream health, cooldown, or Retry-After isolation. Direct api_key replacement on an already-configured connection (has_credential=true) is rejected with 409 safe_key_rotation_required; use POST /api/v1/admin/providers/connections/{id}/rotate to verify a replacement candidate key before cutover. Paused connections must be re-verified via POST /api/v1/admin/providers/connections/{id}/resume. Requires installation administration or an explicitly granted platform administrator. Credentials are write-only and never returned.

Operation: `updateVendor`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}" \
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
    "name",
    "api_base",
    "enabled",
    "expected_revision"
  ],
  "properties": {
    "name": {
      "type": "string",
      "minLength": 1,
      "maxLength": 100
    },
    "api_base": {
      "type": "string",
      "format": "uri",
      "maxLength": 2048
    },
    "api_key": {
      "type": "string",
      "writeOnly": true,
      "minLength": 1,
      "maxLength": 8192,
      "description": "Omit for metadata updates. Only permitted when attaching an initial or reconnected secret to a connection with has_credential=false; connections already holding a key MUST use POST /api/v1/admin/providers/connections/{id}/rotate (otherwise 409 safe_key_rotation_required)."
    },
    "enabled": {
      "type": "boolean"
    },
    "expected_revision": {
      "type": "integer",
      "minimum": 1
    },
    "preserve_active_offers": {
      "type": "boolean",
      "default": true,
      "deprecated": true,
      "description": "Deprecated compatibility field (no-op). Direct PUT never clears upstream health/Retry-After isolation or silently re-authorizes commercial offers; use POST /api/v1/admin/providers/connections/{id}/rotate for candidate-verified rotation."
    }
  }
}
```

## Responses

### HTTP 200

Updated vendor metadata wrapped in data.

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
    },
    "reauthorized_offers": {
      "type": "integer",
      "minimum": 0,
      "description": "Always 0 for direct PUT (deprecated compatibility field; verified offer re-authorization occurs only via POST /api/v1/admin/providers/connections/{id}/rotate)."
    }
  }
}
```

### HTTP 400

Invalid configuration or credential.

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

Vendor does not exist.

### HTTP 409

Stale revision, conflicting name, direct key overwrite on an active connection (safe_key_rotation_required), paused credential requiring POST /resume (resume_reverification_required), or duplicate secret (duplicate_credential).

## Behavior and supported scope

Adapter is immutable. Updates metadata (name, api_base, enabled) without clearing upstream health, cooldown, or Retry-After isolation. Direct api_key replacement on an already-configured connection (has_credential=true) is rejected with 409 safe_key_rotation_required; use POST /api/v1/admin/providers/connections/{id}/rotate to verify a replacement candidate key before cutover. Paused connections must be re-verified via POST /api/v1/admin/providers/connections/{id}/resume. Requires installation administration or an explicitly granted platform administrator. Credentials are write-only and never returned.

**Supported scope:** implemented
