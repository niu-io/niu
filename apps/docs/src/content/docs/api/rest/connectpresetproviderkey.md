---
title: "Verify and save one API key for a built-in provider preset"
description: "POST /api/v1/admin/providers/presets/{preset}/keys"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/presets/{preset}/keys`

Platform administration required. Server resolves the preset endpoint and protocol. Checks idempotency, existing saved keys (including paused keys), and in-flight reservations under a scoped protected equality key BEFORE calling upstream. Requires adapter-specific private authentication proof; rejects invalid keys without creating orphan records; saves keys experiencing transient upstream failures as disabled pending automatic background verification.

Operation: `connectPresetProviderKey`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/presets/{preset}/keys" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### preset

Location: **path**. **Required.**

```json
{
  "type": "string",
  "minLength": 1,
  "maxLength": 64
}
```

### Idempotency-Key

Location: **header**. Optional.

```json
{
  "type": "string",
  "minLength": 1,
  "maxLength": 128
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
    "api_key"
  ],
  "properties": {
    "api_key": {
      "type": "string",
      "writeOnly": true,
      "minLength": 1,
      "maxLength": 8192
    },
    "provider_id": {
      "type": "string",
      "format": "uuid"
    }
  }
}
```

## Responses

### HTTP 200

Existing duplicate key or idempotent retry matched without side effects.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "outcome"
  ],
  "properties": {
    "outcome": {
      "type": "string",
      "enum": [
        "duplicate",
        "idempotent"
      ]
    },
    "duplicate": {
      "type": "boolean"
    },
    "data": {
      "type": [
        "object",
        "null"
      ]
    },
    "job": {
      "type": [
        "object",
        "null"
      ]
    }
  }
}
```

### HTTP 201

Key verified and saved.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "outcome",
    "data"
  ],
  "properties": {
    "outcome": {
      "type": "string",
      "enum": [
        "created"
      ]
    },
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
    },
    "job_id": {
      "type": "string",
      "format": "uuid"
    },
    "provider_id": {
      "type": "string",
      "format": "uuid"
    }
  }
}
```

### HTTP 202

Verification is in progress or scheduled for automatic background retry.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "outcome"
  ],
  "properties": {
    "outcome": {
      "type": "string",
      "enum": [
        "in_progress",
        "pending_verification",
        "verification_uncertain"
      ]
    },
    "data": {
      "type": [
        "object",
        "null"
      ]
    },
    "job": {
      "type": [
        "object",
        "null"
      ]
    },
    "job_id": {
      "type": "string",
      "format": "uuid"
    },
    "provider_id": {
      "type": "string",
      "format": "uuid"
    }
  }
}
```

### HTTP 400

Invalid API key format or header.

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

Unknown provider preset.

### HTTP 409

Concurrent state change superseded this request.

### HTTP 422

Upstream provider definitively rejected the API key; no record was created.

## Behavior and supported scope

Platform administration required. Server resolves the preset endpoint and protocol. Checks idempotency, existing saved keys (including paused keys), and in-flight reservations under a scoped protected equality key BEFORE calling upstream. Requires adapter-specific private authentication proof; rejects invalid keys without creating orphan records; saves keys experiencing transient upstream failures as disabled pending automatic background verification.

**Supported scope:** implemented
