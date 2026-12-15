---
title: "Read platform admin overview summary and deduplicated today's requests"
description: "GET /api/v1/admin/overview"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/overview`

Platform administration only. Returns real today's requests deduplicated by logical operation_id, top recent requests with billing/provider evidence, pending reconciliation count, credentials needing procurement decisions, and platform-automatic jobs.

Operation: `getPlatformOverview`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/overview" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### timezone

Location: **query**. Optional. IANA timezone name for today's day boundary (defaults to UTC).

```json
{
  "type": "string"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Platform overview snapshot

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
        "timezone",
        "window_start",
        "window_end",
        "today_requests",
        "recent_requests",
        "pending_reconciliation_count",
        "missing_agreement_credentials",
        "awaiting_official_pricing_credentials",
        "active_onboarding_jobs"
      ],
      "properties": {
        "timezone": {
          "type": "string"
        },
        "window_start": {
          "type": "string",
          "format": "date-time"
        },
        "window_end": {
          "type": "string",
          "format": "date-time"
        },
        "today_requests": {
          "type": "object",
          "additionalProperties": true
        },
        "recent_requests": {
          "type": "array",
          "items": {
            "type": "object",
            "additionalProperties": true
          }
        },
        "pending_reconciliation_count": {
          "type": "integer",
          "minimum": 0
        },
        "missing_agreement_credentials": {
          "type": "array",
          "items": {
            "type": "object",
            "additionalProperties": true
          }
        },
        "awaiting_official_pricing_credentials": {
          "type": "array",
          "items": {
            "type": "object",
            "additionalProperties": true
          }
        },
        "active_onboarding_jobs": {
          "type": "array",
          "items": {
            "type": "object",
            "additionalProperties": true
          }
        }
      }
    }
  }
}
```

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

## Behavior and supported scope

Platform administration only. Returns real today's requests deduplicated by logical operation_id, top recent requests with billing/provider evidence, pending reconciliation count, credentials needing procurement decisions, and platform-automatic jobs.

**Supported scope:** implemented
