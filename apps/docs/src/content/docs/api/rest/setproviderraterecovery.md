---
title: "Authorize or revoke bounded HTTP 429 recovery for one Provider key"
description: "PUT /api/v1/admin/providers/connections/{id}/recovery"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/admin/providers/connections/{id}/recovery`

Platform administrators only. Authorize a separate 24-hour total of reserved verification bounds across enabled models on this credential revision. Only after rate-limit waits. Use the version from GET health. Set authorize_rate_recovery false and cap_nanos zero to revoke future reservations. An actual cost above its reservation ends the affected grant early. There is no automatic renewal or reuse of single-run budgets.

Operation: `setProviderRateRecovery`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/recovery" \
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
  "required": [
    "expected_revision",
    "expected_version",
    "authorize_rate_recovery",
    "currency",
    "cap_nanos"
  ],
  "properties": {
    "expected_revision": {
      "type": "integer",
      "minimum": 1
    },
    "expected_version": {
      "type": "integer",
      "minimum": 0
    },
    "authorize_rate_recovery": {
      "type": "boolean"
    },
    "currency": {
      "type": "string",
      "enum": [
        "USD",
        "CNY"
      ]
    },
    "cap_nanos": {
      "type": "integer",
      "minimum": 0,
      "maximum": 50000000
    }
  }
}
```

## Responses

### HTTP 200

Current recovery decision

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
    }
  }
}
```

### HTTP 400

Invalid authorization or limit

### HTTP 401

Authentication required

### HTTP 403

Platform administrator required

### HTTP 409

Key or decision changed, or key not eligible

## Behavior and supported scope

Platform administrators only. Authorize a separate 24-hour total of reserved verification bounds across enabled models on this credential revision. Only after rate-limit waits. Use the version from GET health. Set authorize_rate_recovery false and cap_nanos zero to revoke future reservations. An actual cost above its reservation ends the affected grant early. There is no automatic renewal or reuse of single-run budgets.

**Supported scope:** implemented
