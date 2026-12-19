---
title: "Stage and verify a candidate replacement key before atomic cutover"
description: "POST /api/v1/admin/providers/connections/{id}/rotate"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/rotate`

Platform administration only. Stages a candidate API key encrypted under the target revision without interrupting the active key. Verifies model coverage and procurement account scope before cutting over; pauses at `waiting_confirmation` if coverage narrows or procurement scope differs.

Operation: `startProviderConnectionRotation`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/rotate" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### id

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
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
    "api_key",
    "expected_revision"
  ],
  "properties": {
    "api_key": {
      "type": "string",
      "minLength": 1
    },
    "expected_revision": {
      "type": "integer",
      "minimum": 1
    },
    "candidate_account_scope_key": {
      "type": [
        "string",
        "null"
      ]
    },
    "probe_budget_authorized": {
      "type": "boolean"
    },
    "probe_budget_currency": {
      "type": "string",
      "enum": [
        "USD",
        "CNY"
      ],
      "default": "USD"
    },
    "probe_budget_cap_nanos": {
      "type": [
        "integer",
        "null"
      ],
      "minimum": 0
    },
    "idempotency_key": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid"
    }
  }
}
```

## Responses

### HTTP 202

Candidate rotation job accepted

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "object",
      "required": [
        "id",
        "status"
      ],
      "properties": {
        "id": {
          "type": "string",
          "format": "uuid"
        },
        "status": {
          "type": "string"
        }
      },
      "additionalProperties": true
    }
  }
}
```

### HTTP 400

Invalid API key or revision

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Credential not found

### HTTP 409

Duplicate credential, stale revision, or active rotation conflict

## Behavior and supported scope

Platform administration only. Stages a candidate API key encrypted under the target revision without interrupting the active key. Verifies model coverage and procurement account scope before cutting over; pauses at `waiting_confirmation` if coverage narrows or procurement scope differs.

**Supported scope:** implemented
