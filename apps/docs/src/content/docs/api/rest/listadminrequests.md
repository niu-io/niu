---
title: "List deduplicated customer requests across all workspaces for platform administration"
description: "GET /api/v1/admin/requests"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/requests`

Platform administration only. Returns deduplicated requests across all customer workspaces with filterable workspace slugs, token usage (including cached prompt tokens), customer billing, and provider payable summaries without exposing prompt/response content or internal UUIDs.

Operation: `listAdminRequests`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/requests" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### workspace

Location: **query**. Optional.

```json
{
  "type": "string"
}
```

### customer

Location: **query**. Optional.

```json
{
  "type": "string"
}
```

### outcome

Location: **query**. Optional.

```json
{
  "type": "string",
  "enum": [
    "direct_completed",
    "auto_failover",
    "not_executed",
    "pending_verification"
  ]
}
```

### model

Location: **query**. Optional.

```json
{
  "type": "string"
}
```

### before

Location: **query**. Optional.

```json
{
  "type": "string",
  "format": "date-time"
}
```

### limit

Location: **query**. Optional.

```json
{
  "type": "integer",
  "minimum": 1,
  "maximum": 100
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Platform request list with summary and workspace filter list

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "summary",
    "workspaces",
    "data",
    "next_before"
  ],
  "properties": {
    "summary": {
      "type": "object",
      "additionalProperties": true
    },
    "workspaces": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": true
      }
    },
    "data": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": true
      }
    },
    "next_before": {
      "type": [
        "string",
        "null"
      ]
    }
  }
}
```

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

## Behavior and supported scope

Platform administration only. Returns deduplicated requests across all customer workspaces with filterable workspace slugs, token usage (including cached prompt tokens), customer billing, and provider payable summaries without exposing prompt/response content or internal UUIDs.

**Supported scope:** implemented
