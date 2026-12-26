---
title: "Create a System One structured judgment response"
description: "POST /v1/systemone"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /v1/systemone`

Native TypeSafe / Jev System One structured-judgment endpoint. Evaluates one or more named typed questions (`noul`, `choice`, `score`, `box`, or future native upstream question objects) against a shared `state` payload in a single upstream call so shared input tokens are billed once. Enforces workspace model and `pool/` authorization under the `decisions` protocol so structured payloads are never dispatched to ordinary chat sources. Obeys the Gateway Pass-Through Charter: every dispatched upstream response (including HTTP 451 region blocks and 2xx bodies with partial or missing usage metadata) is returned faithfully with its original status, unmodified body, and safe headers while missing billing evidence is marked for reconciliation rather than confiscating the result.

Operation: `createSystemOne`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/v1/systemone" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### TypeSafe-Danger-Zone-Images

Location: **header**. Optional. Optional native TypeSafe opt-in header forwarded verbatim to enable image asset evaluation when supported by the upstream model.

```json
{
  "type": "string"
}
```

### TypeSafe-Danger-Zone-Long-Context

Location: **header**. Optional. Optional native TypeSafe opt-in header forwarded verbatim to allow extended context windows when supported by the upstream model.

```json
{
  "type": "string"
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
    "state",
    "questions"
  ],
  "properties": {
    "model": {
      "type": "string",
      "description": "Public model name or authorized `pool/<alias>` enabled for the `decisions` protocol (for example `typesafe/jev-1.14`)."
    },
    "state": {
      "description": "Shared input state evaluated across all questions (string, JSON object, or JSON array).",
      "oneOf": [
        {
          "type": "string"
        },
        {
          "type": "object",
          "additionalProperties": true
        },
        {
          "type": "array",
          "items": {}
        }
      ]
    },
    "questions": {
      "type": "object",
      "minProperties": 1,
      "description": "Named map of typed question objects (`type`: `noul`, `choice`, `score`, `box`, or native upstream extension).",
      "additionalProperties": {
        "type": "object",
        "required": [
          "type"
        ],
        "properties": {
          "type": {
            "type": "string"
          },
          "instructions": {
            "type": "string"
          },
          "criteria": {
            "description": "For `choice`, a non-empty option map (1-255 entries). For `score`, a non-empty rubric array (1-10 levels)."
          }
        },
        "additionalProperties": true
      }
    },
    "assets": {
      "type": "object",
      "minProperties": 1,
      "description": "Optional named asset map keyed by placeholder referenced inside `state`.",
      "additionalProperties": true
    }
  },
  "additionalProperties": true
}
```

## Responses

### HTTP 200

Faithful upstream System One structured judgment response

Content type: `application/json`.

```json
{
  "type": "object",
  "properties": {
    "id": {
      "type": "string"
    },
    "model": {
      "type": "string"
    },
    "answers": {
      "type": "object",
      "additionalProperties": {
        "type": "object",
        "properties": {
          "type": {
            "type": "string"
          },
          "answer": {},
          "confidence": {
            "type": "number"
          },
          "reasoning": {
            "type": "string"
          }
        },
        "additionalProperties": true
      }
    },
    "usage": {
      "type": "object",
      "properties": {
        "prompt_tokens": {
          "type": "integer"
        },
        "completion_tokens": {
          "type": "integer"
        },
        "total_tokens": {
          "type": "integer"
        },
        "input_tokens": {
          "type": "integer"
        },
        "output_tokens": {
          "type": "integer"
        }
      },
      "additionalProperties": true
    }
  },
  "additionalProperties": true
}
```

### HTTP 400

Invalid System One request payload or unsupported streaming flag

### HTTP 401

Authentication required

### HTTP 402

Insufficient balance, credit limit, or Credits units

### HTTP 403

Model, workspace, or decisions protocol not authorized

### HTTP 404

Model or pool not found

### HTTP 429

Rate limit or concurrency limit reached

### HTTP 451

Upstream region/legal restriction passed through verbatim

### HTTP 502

Upstream transport error before response

### HTTP 503

No qualified decisions upstream available

## Behavior and supported scope

Native TypeSafe / Jev System One structured-judgment endpoint. Evaluates one or more named typed questions (`noul`, `choice`, `score`, `box`, or future native upstream question objects) against a shared `state` payload in a single upstream call so shared input tokens are billed once. Enforces workspace model and `pool/` authorization under the `decisions` protocol so structured payloads are never dispatched to ordinary chat sources. Obeys the Gateway Pass-Through Charter: every dispatched upstream response (including HTTP 451 region blocks and 2xx bodies with partial or missing usage metadata) is returned faithfully with its original status, unmodified body, and safe headers while missing billing evidence is marked for reconciliation rather than confiscating the result.

**Supported scope:** implemented
