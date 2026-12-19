---
title: "Read credential safe-failure cooldown"
description: "GET /api/v1/admin/providers/connections/{vendor}/cooldown"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/connections/{vendor}/cooldown`

Platform administration only. Evidence-gated passive circuit breaker: three new confirmed pre-execution failures (HTTP 401/502/503/529 or connection error) across managed text routes within 60 seconds isolate new selection; upstream HTTP 503/529 responses with a Retry-After header or HTTP 402/insufficient_quota immediately isolate the credential, honoring the upstream Retry-After wait window without premature truncation. Per-model HTTP 429 rate limits isolate only the affected model in per-model health rather than unrelated sibling models. Uncertain execution never counts. State is shared in PostgreSQL, survives restart, and cooldown expiry only permits bounded verification rechecks — recovery requires new valid execution evidence after the failure, and manual clearing without evidence is forbidden.

Operation: `getVendorCooldown`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/connections/{vendor}/cooldown" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### vendor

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

Current isolation state and recovery status. When active is true, cooling_down indicates an active wait window while awaiting_verification indicates the wait window elapsed and new valid execution evidence is still required before traffic resumes.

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
        "policy_revision",
        "failure_threshold",
        "window_seconds",
        "cooldown_seconds",
        "active",
        "cooling_down",
        "awaiting_verification",
        "cooldown_until",
        "qualifying_failures",
        "auto_recheck_state"
      ],
      "properties": {
        "policy_revision": {
          "type": "string",
          "enum": [
            "openrouter-auth-cooldown-v1",
            "gateway-safe-cooldown-v2",
            "gateway-safe-cooldown-v3"
          ]
        },
        "failure_threshold": {
          "type": "integer",
          "const": 3
        },
        "window_seconds": {
          "type": "integer",
          "const": 60
        },
        "cooldown_seconds": {
          "type": "integer",
          "const": 60
        },
        "active": {
          "type": "boolean"
        },
        "cooling_down": {
          "type": "boolean"
        },
        "awaiting_verification": {
          "type": "boolean"
        },
        "recovery_required": {
          "type": "boolean"
        },
        "cooldown_until": {
          "type": [
            "string",
            "null"
          ],
          "format": "date-time"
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
        "tripped_at": {
          "type": [
            "string",
            "null"
          ],
          "format": "date-time"
        },
        "last_failure_http_status": {
          "type": [
            "integer",
            "null"
          ]
        },
        "last_failure_kind": {
          "type": [
            "string",
            "null"
          ]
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
        },
        "qualifying_failures": {
          "type": "integer",
          "minimum": 0,
          "description": "New qualifying failures recorded in the current rolling window, not total upstream failures."
        }
      }
    }
  }
}
```

### HTTP 401

Invalid administrative credential.

### HTTP 403

Platform permission required.

### HTTP 404

Credential not found.

### HTTP 503

Storage unavailable.

## Behavior and supported scope

Platform administration only. Evidence-gated passive circuit breaker: three new confirmed pre-execution failures (HTTP 401/502/503/529 or connection error) across managed text routes within 60 seconds isolate new selection; upstream HTTP 503/529 responses with a Retry-After header or HTTP 402/insufficient_quota immediately isolate the credential, honoring the upstream Retry-After wait window without premature truncation. Per-model HTTP 429 rate limits isolate only the affected model in per-model health rather than unrelated sibling models. Uncertain execution never counts. State is shared in PostgreSQL, survives restart, and cooldown expiry only permits bounded verification rechecks — recovery requires new valid execution evidence after the failure, and manual clearing without evidence is forbidden.

**Supported scope:** implemented
