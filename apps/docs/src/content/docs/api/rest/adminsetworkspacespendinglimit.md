---
title: "Set a workspace spending limit as platform administrator"
description: "PUT /api/v1/admin/workspaces/{workspace}/limits/{currency}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/admin/workspaces/{workspace}/limits/{currency}`

Platform administration only. Updates the spending limit for a customer workspace in the specified currency guarded by expected_revision, recording the real platform administrator in audit history without requiring workspace membership.

Operation: `adminSetWorkspaceSpendingLimit`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/admin/workspaces/{workspace}/limits/{currency}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### workspace

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
}
```

### currency

Location: **path**. **Required.**

```json
{
  "type": "string",
  "pattern": "^[A-Z]{3}$"
}
```

## Request body

### application/json

**Required.**



```json
{
  "type": "object",
  "required": [
    "expected_revision"
  ],
  "properties": {
    "limit_nanos": {
      "type": "string",
      "pattern": "^[0-9]+$",
      "description": "Optional cumulative cap as an exact nonnegative decimal integer."
    },
    "monthly_limit_nanos": {
      "type": "string",
      "pattern": "^[0-9]+$",
      "description": "Optional monthly cap as an exact nonnegative decimal integer."
    },
    "monthly_timezone": {
      "type": "string",
      "description": "Optional IANA timezone for monthly reset boundaries."
    },
    "expected_revision": {
      "type": "string",
      "pattern": "^[0-9]+$",
      "description": "Exact nonnegative decimal integer, within signed 64-bit range."
    }
  },
  "additionalProperties": false
}
```

## Responses

### HTTP 200

Updated spending limit revision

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
        "revision"
      ],
      "properties": {
        "revision": {
          "type": "string",
          "pattern": "^[0-9]+$"
        }
      }
    }
  }
}
```

### HTTP 400

Invalid currency or decimal value

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Workspace not found

### HTTP 409

Limit is below existing workspace commitment, revision conflict, or unavailable currency account

## Behavior and supported scope

Platform administration only. Updates the spending limit for a customer workspace in the specified currency guarded by expected_revision, recording the real platform administrator in audit history without requiring workspace membership.

**Supported scope:** implemented
