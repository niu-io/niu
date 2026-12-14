---
title: "Verify and atomically replace one saved provider API key"
description: "POST /api/v1/admin/providers/connections/{id}/replace"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/replace`

Platform administration required. Verifies the candidate API key against private provider authentication AND confirms it can serve all currently active models on this connection before mutating the live credential. Preserves the active key, routes, pricing, traffic, and enabled state on definitive rejection or transient upstream failure. Enforces optimistic revision fencing and scoped duplicate checks against both saved credentials and unfinished jobs.

Operation: `replaceVendorKey`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/replace" \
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
    "api_key",
    "expected_revision"
  ],
  "properties": {
    "api_key": {
      "type": "string",
      "writeOnly": true,
      "minLength": 1,
      "maxLength": 8192
    },
    "expected_revision": {
      "type": "integer",
      "minimum": 1
    },
    "require_incident_active": {
      "type": "boolean"
    },
    "incident_reference": {
      "type": [
        "string",
        "null"
      ]
    }
  }
}
```

## Responses

### HTTP 200

Replacement committed, or duplicate/idempotent match returned without changing live state.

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
        "replaced",
        "duplicate",
        "idempotent",
        "already_recovered"
      ]
    },
    "duplicate": {
      "type": "boolean"
    },
    "recovered_at": {
      "type": [
        "string",
        "null"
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
    "reauthorized_offers": {
      "type": "integer",
      "minimum": 0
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

### HTTP 202

Replacement verification is in progress or deferred for automatic retry while the current key continues serving.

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
    }
  }
}
```

### HTTP 400

Invalid API key or revision.

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

Connection does not exist.

### HTTP 409

Stale revision or concurrent modification.

### HTTP 422

Candidate API key was definitively rejected or lacks required model access; existing key and service state are unchanged.

## Behavior and supported scope

Platform administration required. Verifies the candidate API key against private provider authentication AND confirms it can serve all currently active models on this connection before mutating the live credential. Preserves the active key, routes, pricing, traffic, and enabled state on definitive rejection or transient upstream failure. Enforces optimistic revision fencing and scoped duplicate checks against both saved credentials and unfinished jobs.

**Supported scope:** implemented
