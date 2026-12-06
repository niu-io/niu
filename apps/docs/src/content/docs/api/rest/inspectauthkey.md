---
title: "OpenRouter-compatible alias for GET /v1/key"
description: "GET /v1/auth/key"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /v1/auth/key`

Requires a current workspace API key. Returns the same key metadata, spending limits, rate limits, usage counters, and management capabilities payload as GET /v1/key.

Operation: `inspectAuthKey`.

## Authentication

Use the credential and permission scope described above. Each object below is an alternative; schemes within one object are required together.

```json
[
  {
    "bearerAuth": []
  },
  {
    "niuApiKeyAuth": []
  }
]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

Authentication alternative: `bearerAuth`.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/v1/auth/key" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/v1/auth/key" \
  -H "X-Niu-API-Key: $NIU_API_KEY"
```

## Parameters

No path, query, or header parameters are declared.

## Request body

No request body is declared.

## Responses

### HTTP 200

Current API key metadata, limits and recent usage window counters.

Content type: `application/json`.

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "object",
      "description": "Same workspace API key introspection object returned by GET /v1/key."
    }
  }
}
```

### HTTP 401

Missing, revoked, expired or invalid key.

## Behavior and supported scope

Requires a current workspace API key. Returns the same key metadata, spending limits, rate limits, usage counters, and management capabilities payload as GET /v1/key.

**Supported scope:** implemented
