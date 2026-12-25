---
title: "Generate images with an OpenAI-compatible, OpenRouter, or native Gemini image model"
description: "POST /v1/images/generations"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /v1/images/generations`

Authorized under the chat invocation protocol so existing workspace API keys can invoke both Chat Completions image output and /v1/images/generations without key re-issuance. Image-only OpenRouter routes use /images. Multimodal chat-image routes are bridged transparently onto /chat/completions with modalities:['image','text'] and translated into the canonical OpenAI Images response shape; native Gemini image routes are bridged onto /models/{model}:generateContent with responseModalities:['IMAGE','TEXT']; dedicated OpenAI-compatible image routes forward directly to upstream /images/generations. Workspace model grants, IP policy, Guardrails input inspection, rate/concurrency/token limits, commercial response sanitization, and configured billing apply before dispatch.

Operation: `createImageGeneration`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/v1/images/generations" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X POST "$NIU_ORIGIN/v1/images/generations" \
  -H "X-Niu-API-Key: $NIU_API_KEY" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### x-niu-log-payloads

Location: **header**. Optional. Request and sanitized customer response content is retained until 24 hours after the original request creation time by default. Send false (case-insensitive) to disable capture for this request; true or an omitted header retains content. Invalid values or repeated headers are rejected before inference.

```json
{
  "type": "string",
  "enum": [
    "true",
    "false"
  ],
  "default": "true"
}
```

### X-Niu-Task-ID

Location: **header**. Optional. Optional opaque task correlation key. Requests with the same value can be grouped in workspace activity. Niu stores the value as metadata and does not forward it to the provider.

```json
{
  "type": "string",
  "minLength": 1,
  "maxLength": 200,
  "pattern": "^[!-~]{1,200}$"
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
    "model",
    "prompt"
  ],
  "properties": {
    "model": {
      "type": "string",
      "minLength": 1
    },
    "prompt": {
      "type": "string",
      "minLength": 1,
      "maxLength": 32000
    },
    "n": {
      "type": [
        "integer",
        "null"
      ],
      "minimum": 1,
      "maximum": 4
    },
    "size": {
      "type": [
        "string",
        "null"
      ],
      "description": "Resolution preset ('0.5K', '1K', '2K', '4K', 'auto') or WxH dimensions (for example '1024x1024' or '1536x1024')."
    },
    "aspect_ratio": {
      "type": [
        "string",
        "null"
      ],
      "description": "Optional positive W:H aspect ratio such as '1:1', '16:9', or '9:16'."
    },
    "quality": {
      "type": [
        "string",
        "null"
      ],
      "enum": [
        "low",
        "medium",
        "high",
        "auto",
        "standard",
        "hd",
        null
      ]
    },
    "style": {
      "type": [
        "string",
        "null"
      ],
      "enum": [
        "vivid",
        "natural",
        null
      ]
    },
    "response_format": {
      "type": [
        "string",
        "null"
      ],
      "enum": [
        "b64_json",
        "url",
        null
      ]
    },
    "output_format": {
      "type": [
        "string",
        "null"
      ],
      "enum": [
        "png",
        "jpeg",
        "webp",
        null
      ]
    },
    "background": {
      "type": [
        "string",
        "null"
      ],
      "enum": [
        "transparent",
        "opaque",
        "auto",
        null
      ]
    },
    "user": {
      "type": [
        "string",
        "null"
      ],
      "maxLength": 512
    },
    "store": {
      "type": [
        "boolean",
        "null"
      ],
      "const": false
    }
  }
}
```

## Responses

### HTTP 200

Generated image payload(s) sanitized of upstream commercial metadata, with public model alias and optional reported usage.

Response headers:

```json
{
  "x-niu-attempt-id": {
    "description": "Niu attempt UUID, available once an attempt has been dispatched.",
    "schema": {
      "type": "string",
      "format": "uuid"
    }
  },
  "x-niu-operation-id": {
    "description": "Niu operation UUID grouping the request execution.",
    "schema": {
      "type": "string",
      "format": "uuid"
    }
  }
}
```

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "created",
    "data"
  ],
  "properties": {
    "created": {
      "type": "integer"
    },
    "model": {
      "type": "string"
    },
    "data": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "b64_json": {
            "type": "string"
          },
          "url": {
            "type": "string"
          },
          "revised_prompt": {
            "type": "string"
          }
        },
        "additionalProperties": true
      }
    },
    "usage": {
      "type": "object",
      "properties": {
        "input_tokens": {
          "type": "integer",
          "minimum": 0
        },
        "output_tokens": {
          "type": "integer",
          "minimum": 0
        },
        "total_tokens": {
          "type": "integer",
          "minimum": 0
        }
      },
      "additionalProperties": true
    }
  },
  "additionalProperties": true
}
```

### HTTP 400

Invalid request body, unsupported field, or out-of-range parameter.

### HTTP 401

Missing or invalid gateway credentials.

### HTTP 402

Insufficient balance or configured spending limit exceeded.

### HTTP 403

Source IP, credential scope, or enforced Guardrails policy denies the request.

### HTTP 404

Model alias does not exist or is unavailable to this key.

### HTTP 409

Admission conflict before dispatch.

### HTTP 413

Request body exceeds 32 MiB.

### HTTP 422

Invalid JSON or unsupported token admission/pricing requirements.

### HTTP 429

API key request, concurrency, or token rate limit exceeded.

### HTTP 501

The selected model route does not declare image generation capability or uses an unsupported protocol.

### HTTP 502

Provider request failed or returned an invalid image payload.

### HTTP 503

Durable storage or configured route unavailable.

## Behavior and supported scope

Authorized under the chat invocation protocol so existing workspace API keys can invoke both Chat Completions image output and /v1/images/generations without key re-issuance. Image-only OpenRouter routes use /images. Multimodal chat-image routes are bridged transparently onto /chat/completions with modalities:['image','text'] and translated into the canonical OpenAI Images response shape; native Gemini image routes are bridged onto /models/{model}:generateContent with responseModalities:['IMAGE','TEXT']; dedicated OpenAI-compatible image routes forward directly to upstream /images/generations. Workspace model grants, IP policy, Guardrails input inspection, rate/concurrency/token limits, commercial response sanitization, and configured billing apply before dispatch.

**Supported scope:** implemented

**Supported scope:** Supports OpenRouter image-only routes via /images, chat-image routes via /chat/completions, native Gemini image routes via :generateContent, and dedicated OpenAI-compatible /images/generations routes.
