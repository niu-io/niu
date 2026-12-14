---
title: "Connect a custom endpoint with only endpoint URL and API key"
description: "POST /api/v1/admin/providers/custom/connect"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/custom/connect`

Platform administrators only. Validates endpoint safety, routes official preset URLs to their canonical preset identity, derives a readable provider name and unique slug atomically for custom origins, deduplicates by scoped credential fingerprint and Idempotency-Key, verifies against only the exact authorized destination without redirects, never leaves an orphan provider on failure, and starts background model discovery.

Operation: `connectCustomEndpoint`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/custom/connect" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### Idempotency-Key

Location: **header**. Optional.

```json
{
  "type": "string",
  "minLength": 1,
  "maxLength": 120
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
    "api_base",
    "api_key"
  ],
  "properties": {
    "api_base": {
      "type": "string",
      "minLength": 1,
      "maxLength": 2048
    },
    "api_key": {
      "type": "string",
      "minLength": 1,
      "maxLength": 4096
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

Duplicate credential or idempotent replay.

### HTTP 201

Custom provider and credential saved atomically.

### HTTP 202

Saved and queued for background verification.

### HTTP 400

Invalid endpoint URL or API key.

### HTTP 422

Endpoint blocked or credential rejected; no provider was created.

## Behavior and supported scope

Platform administrators only. Validates endpoint safety, routes official preset URLs to their canonical preset identity, derives a readable provider name and unique slug atomically for custom origins, deduplicates by scoped credential fingerprint and Idempotency-Key, verifies against only the exact authorized destination without redirects, never leaves an orphan provider on failure, and starts background model discovery.

**Supported scope:** implemented
