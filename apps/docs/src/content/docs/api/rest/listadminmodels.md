---
title: "List distinct canonical platform models with per-provider readiness and source progress"
description: "GET /api/v1/admin/models"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/models`

Platform administrators only. Returns distinct canonical public models deduplicated across keys and providers, optionally filtered by durable readable provider slug or ID (?provider=) and search query (?q=). Pure read with zero upstream side effects on open. Counts verified ready supply strictly within the requested scope while distinguishing global availability (served_elsewhere). Excludes provider credentials and raw upstream errors.

Operation: `listAdminModels`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/models" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### provider

Location: **query**. Optional. Optional durable provider slug or UUID to scope the model index.

```json
{
  "type": "string",
  "maxLength": 200
}
```

### q

Location: **query**. Optional. Optional case-insensitive filter across canonical model ID, display name, upstream model ID, and provider name.

```json
{
  "type": "string",
  "maxLength": 200
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Canonical model index with readiness summary and admin-only source progress.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "summary",
    "data"
  ],
  "properties": {
    "provider": {
      "type": [
        "object",
        "null"
      ]
    },
    "summary": {
      "type": "object"
    },
    "data": {
      "type": "array",
      "items": {
        "type": "object"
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

Requested provider filter does not exist.

## Behavior and supported scope

Platform administrators only. Returns distinct canonical public models deduplicated across keys and providers, optionally filtered by durable readable provider slug or ID (?provider=) and search query (?q=). Pure read with zero upstream side effects on open. Counts verified ready supply strictly within the requested scope while distinguishing global availability (served_elsewhere). Excludes provider credentials and raw upstream errors.

**Supported scope:** implemented
