---
title: "Retrieve one accessible model by ID"
description: "GET /v1/models/{id}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /v1/models/{id}`

Returns a single OpenAI-compatible model object for the authenticated workspace key (accepting Authorization: Bearer, X-Niu-API-Key, Anthropic x-api-key, or Google x-goog-api-key), supporting both slash aliases (e.g. openai/gpt-6-luna) and percent-encoded aliases (openai%2Fgpt-6-luna). Returns 404 when the model does not exist, is not callable, or is not granted to the key.

Operation: `getModel`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/v1/models/{id}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/v1/models/{id}" \
  -H "X-Niu-API-Key: $NIU_API_KEY"
```

## Parameters

### id

Location: **path**. **Required.**

```json
{
  "type": "string"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Single OpenAI-compatible model object

### HTTP 401

Authentication required

### HTTP 404

Model not found or not granted

## Behavior and supported scope

Returns a single OpenAI-compatible model object for the authenticated workspace key (accepting Authorization: Bearer, X-Niu-API-Key, Anthropic x-api-key, or Google x-goog-api-key), supporting both slash aliases (e.g. openai/gpt-6-luna) and percent-encoded aliases (openai%2Fgpt-6-luna). Returns 404 when the model does not exist, is not callable, or is not granted to the key.

**Supported scope:** implemented
