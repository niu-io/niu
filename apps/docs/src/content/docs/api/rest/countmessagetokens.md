---
title: "Count input tokens for an Anthropic Messages payload"
description: "POST /v1/messages/count_tokens"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /v1/messages/count_tokens`

Requires a workspace API key authorized for the messages protocol and target model. Accepts Authorization Bearer, x-api-key, or X-Niu-API-Key headers. Proxies to native Anthropic /v1/messages/count_tokens when supported by the upstream route, or returns a bounded local token estimate for OpenAI-compatible routes.

Operation: `countMessageTokens`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/v1/messages/count_tokens" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/v1/messages/count_tokens" \
  -H "X-Niu-API-Key: $NIU_API_KEY" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### anthropic-version

Location: **header**. Optional. One API version date, forwarded for native token counts.

```json
{
  "type": "string",
  "format": "date",
  "default": "2023-06-01"
}
```

## Request body

### application/json

**Required.**



```json
{
  "type": "object",
  "required": [
    "model",
    "messages"
  ],
  "properties": {
    "model": {
      "type": "string"
    },
    "messages": {
      "type": "array"
    },
    "system": {
      "description": "Optional system prompt string or Anthropic content block array."
    },
    "tools": {
      "type": "array"
    }
  }
}
```

## Responses

### HTTP 200

Input token count for the request payload.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "input_tokens"
  ],
  "properties": {
    "input_tokens": {
      "type": "integer",
      "minimum": 0
    }
  }
}
```

### HTTP 400

Invalid count_tokens request.

### HTTP 401

Missing or invalid workspace API key.

### HTTP 403

Key is not allowed to invoke this protocol or model.

## Behavior and supported scope

Requires a workspace API key authorized for the messages protocol and target model. Accepts Authorization Bearer, x-api-key, or X-Niu-API-Key headers. Proxies to native Anthropic /v1/messages/count_tokens when supported by the upstream route, or returns a bounded local token estimate for OpenAI-compatible routes.

**Supported scope:** implemented
