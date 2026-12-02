---
title: "List recent generation telemetry and customer charges in the workspace"
description: "GET /v1/generations"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /v1/generations`

Returns recent generation attempts in the authenticated API key's workspace with token usage, latency timings, execution status, failure diagnostics, and customer-facing charges. Supports bounded pagination and filtering by model, execution status, or operation_id (for retry chains). Never exposes Provider purchase costs, margins, or credentials.

Operation: `listGenerations`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/v1/generations" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/v1/generations" \
  -H "X-Niu-API-Key: $NIU_API_KEY"
```

## Parameters

### limit

Location: **query**. Optional.

```json
{
  "type": "integer",
  "minimum": 1,
  "maximum": 50,
  "default": 20
}
```

### after

Location: **query**. Optional. Attempt UUID cursor returned in next_after.

```json
{
  "type": "string",
  "format": "uuid"
}
```

### model

Location: **query**. Optional.

```json
{
  "type": "string",
  "minLength": 1,
  "maxLength": 200
}
```

### status

Location: **query**. Optional.

```json
{
  "type": "string",
  "enum": [
    "confirmed_completed",
    "confirmed_not_executed",
    "may_have_executed"
  ]
}
```

### operation_id

Location: **query**. Optional. Filter by Niu operation UUID to inspect all attempts in a retry chain.

```json
{
  "type": "string",
  "format": "uuid"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Recent workspace generations.

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data",
    "has_more",
    "next_after"
  ],
  "properties": {
    "data": {
      "type": "array",
      "items": {
        "type": "object"
      }
    },
    "has_more": {
      "type": "boolean"
    },
    "next_after": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid"
    }
  }
}
```

### HTTP 400

Invalid query parameter.

### HTTP 401

Missing, revoked, expired or invalid key.

## Behavior and supported scope

Returns recent generation attempts in the authenticated API key's workspace with token usage, latency timings, execution status, failure diagnostics, and customer-facing charges. Supports bounded pagination and filtering by model, execution status, or operation_id (for retry chains). Never exposes Provider purchase costs, margins, or credentials.

**Supported scope:** implemented
