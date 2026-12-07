---
title: "List accessible models in Google GenAI v1beta format"
description: "GET /v1beta/models"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /v1beta/models`

Requires a current workspace API key sent via x-goog-api-key, Authorization: Bearer, X-Niu-API-Key, or x-api-key (query ?key= is rejected). Returns key-accessible models formatted for official Google GenAI SDKs (`ai.models.list()`). supportedGenerationMethods honestly reflects whether generateContent / streamGenerateContent is configured on each route.

Operation: `listGeminiModels`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/v1beta/models" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/v1beta/models" \
  -H "X-Niu-API-Key: $NIU_API_KEY"
```

## Parameters

### pageSize

Location: **query**. Optional. Optional maximum number of models to return (clamped to 1..1000).

```json
{
  "type": "integer",
  "minimum": 1,
  "maximum": 1000
}
```

### pageToken

Location: **query**. Optional. Optional pagination offset token returned by a previous page.

```json
{
  "type": "string"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Google GenAI v1beta model list.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "models"
  ],
  "properties": {
    "models": {
      "type": "array",
      "items": {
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
    },
    "nextPageToken": {
      "type": "string"
    }
  }
}
```

### HTTP 400

Unsupported query parameter such as ?key=.

### HTTP 401

Missing, revoked, expired or invalid key.

## Behavior and supported scope

Requires a current workspace API key sent via x-goog-api-key, Authorization: Bearer, X-Niu-API-Key, or x-api-key (query ?key= is rejected). Returns key-accessible models formatted for official Google GenAI SDKs (`ai.models.list()`). supportedGenerationMethods honestly reflects whether generateContent / streamGenerateContent is configured on each route.

**Supported scope:** implemented
