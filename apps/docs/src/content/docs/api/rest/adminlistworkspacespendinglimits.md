---
title: "List workspace spending limits as platform administrator"
description: "GET /api/v1/admin/workspaces/{workspace}/limits"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/workspaces/{workspace}/limits`

Platform administration only. Returns spending limit summaries per customer account currency for the specified workspace without requiring customer workspace membership.

Operation: `adminListWorkspaceSpendingLimits`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/workspaces/{workspace}/limits" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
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

### timezone

Location: **query**. Optional. Optional IANA timezone for previewing monthly reset boundaries when no monthly limit is saved yet.

```json
{
  "type": "string"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Workspace spending summaries

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "array",
      "items": {
        "type": "object",
        "required": [
          "currency",
          "limit_nanos",
          "monthly_limit_nanos",
          "monthly_timezone",
          "monthly_period_start",
          "monthly_resets_at",
          "revision",
          "committed_nanos",
          "monthly_committed_nanos"
        ],
        "properties": {
          "currency": {
            "type": "string",
            "pattern": "^[A-Z]{3}$"
          },
          "limit_nanos": {
            "type": [
              "string",
              "null"
            ],
            "pattern": "^[0-9]+$",
            "description": "Cumulative spending cap as an exact nonnegative decimal integer, or null."
          },
          "monthly_limit_nanos": {
            "type": [
              "string",
              "null"
            ],
            "pattern": "^[0-9]+$",
            "description": "Calendar-month spending cap as an exact nonnegative decimal integer, or null."
          },
          "monthly_timezone": {
            "type": "string",
            "description": "IANA timezone used for monthly reset boundaries (defaults to UTC)."
          },
          "monthly_period_start": {
            "type": "string",
            "format": "date-time"
          },
          "monthly_resets_at": {
            "type": "string",
            "format": "date-time"
          },
          "revision": {
            "type": [
              "string",
              "null"
            ],
            "pattern": "^[0-9]+$",
            "description": "Exact nonnegative decimal integer, within signed 64-bit range."
          },
          "committed_nanos": {
            "type": "string",
            "pattern": "^[0-9]+$",
            "description": "Cumulative committed usage as an exact nonnegative decimal integer."
          },
          "monthly_committed_nanos": {
            "type": "string",
            "pattern": "^[0-9]+$",
            "description": "Current calendar month committed usage as an exact nonnegative decimal integer."
          }
        }
      }
    }
  }
}
```

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Workspace not found

## Behavior and supported scope

Platform administration only. Returns spending limit summaries per customer account currency for the specified workspace without requiring customer workspace membership.

**Supported scope:** implemented
