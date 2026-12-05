---
title: "Get generation usage and customer charge by query parameter id"
description: "GET /v1/generation"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /v1/generation`

OpenRouter-compatible alias for GET /v1/generations/{id}. Accepts either the Niu attempt UUID or the returned completion ID (chatcmpl-..., resp_..., msg_...) scoped to the caller's API key (or workspace when activity:read is granted).

Operation: `getGenerationByQuery`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/v1/generation" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  --url-query 'id=<ID>'
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/v1/generation" \
  -H "X-Niu-API-Key: $NIU_API_KEY" \
  --url-query 'id=<ID>'
```

## Parameters

### id

Location: **query**. **Required.**

```json
{
  "type": "string"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Generation telemetry and customer charge

### HTTP 400

Invalid generation id

### HTTP 401

Authentication required

### HTTP 404

Generation not found

## Behavior and supported scope

OpenRouter-compatible alias for GET /v1/generations/{id}. Accepts either the Niu attempt UUID or the returned completion ID (chatcmpl-..., resp_..., msg_...) scoped to the caller's API key (or workspace when activity:read is granted).

**Supported scope:** implemented
