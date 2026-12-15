---
title: "Preview model availability impact of pausing a Provider credential"
description: "GET /api/v1/admin/providers/connections/{id}/impact"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/connections/{id}/impact`

Platform administration only. Computes revision-pinned pause impact listing models currently served by this key and whether sibling fallback sources remain available.

Operation: `getProviderConnectionPauseImpact`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/impact" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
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

No request body is declared.

## Responses

### HTTP 200

Pause impact preview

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
        "vendor_id",
        "revision"
      ],
      "properties": {
        "vendor_id": {
          "type": "string",
          "format": "uuid"
        },
        "revision": {
          "type": "integer"
        },
        "affected_models": {
          "type": "array",
          "items": {
            "type": "object",
            "additionalProperties": true
          }
        }
      },
      "additionalProperties": true
    }
  }
}
```

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Credential not found

## Behavior and supported scope

Platform administration only. Computes revision-pinned pause impact listing models currently served by this key and whether sibling fallback sources remain available.

**Supported scope:** implemented
