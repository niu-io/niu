---
title: "Retrieve one accessible model in Google GenAI v1beta format"
description: "GET /v1beta/models/{model_action}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /v1beta/models/{model_action}`

Requires a current workspace API key sent via x-goog-api-key, Authorization: Bearer, X-Niu-API-Key, or x-api-key (query ?key= is rejected). Accepts slash aliases (e.g. google/gemini-2.5-pro) or percent-encoded aliases, and returns the Google GenAI v1beta Model object.

Operation: `getGeminiModel`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/v1beta/models/{model_action}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/v1beta/models/{model_action}" \
  -H "X-Niu-API-Key: $NIU_API_KEY"
```

## Parameters

### model_action

Location: **path**. **Required.** Public model alias (with optional leading models/ prefix).

```json
{
  "type": "string"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Single Google GenAI v1beta Model object.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "name",
    "baseModelId",
    "displayName",
    "supportedGenerationMethods"
  ],
  "properties": {
    "name": {
      "type": "string"
    },
    "baseModelId": {
      "type": "string"
    },
    "version": {
      "type": "string"
    },
    "displayName": {
      "type": "string"
    },
    "description": {
      "type": "string"
    },
    "inputTokenLimit": {
      "type": "integer"
    },
    "outputTokenLimit": {
      "type": "integer"
    },
    "supportedGenerationMethods": {
      "type": "array",
      "items": {
        "type": "string"
      }
    }
  }
}
```

### HTTP 400

Unsupported query parameter such as ?key=.

### HTTP 401

Authentication required.

### HTTP 404

Model not found or not granted.

## Behavior and supported scope

Requires a current workspace API key sent via x-goog-api-key, Authorization: Bearer, X-Niu-API-Key, or x-api-key (query ?key= is rejected). Accepts slash aliases (e.g. google/gemini-2.5-pro) or percent-encoded aliases, and returns the Google GenAI v1beta Model object.

**Supported scope:** implemented
