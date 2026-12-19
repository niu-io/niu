---
title: "Read durable onboarding and rotation state for a Provider credential"
description: "GET /api/v1/admin/providers/connections/{id}/onboarding"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/connections/{id}/onboarding`

Platform administration only. Returns current credential revision, active or recent onboarding/rotation job progress, probe spend and coverage diff, and per-model pricing/verification readiness.

Operation: `getProviderConnectionOnboardingState`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/onboarding" \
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

Durable onboarding and readiness snapshot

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
        "vendor_id"
      ],
      "properties": {
        "vendor_id": {
          "type": "string",
          "format": "uuid"
        },
        "latest_job": {
          "type": [
            "object",
            "null"
          ],
          "additionalProperties": true
        },
        "models": {
          "type": "array",
          "items": {
            "type": "object",
            "additionalProperties": true
          }
        }
      },
      "additionalProperties": true
    }
  }
}
```

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Credential not found

## Behavior and supported scope

Platform administration only. Returns current credential revision, active or recent onboarding/rotation job progress, probe spend and coverage diff, and per-model pricing/verification readiness.

**Supported scope:** implemented
