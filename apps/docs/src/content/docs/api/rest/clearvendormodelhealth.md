---
title: "Clear per-model upstream health exclusions for a Provider connection"
description: "DELETE /api/v1/admin/providers/connections/{id}/health"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /api/v1/admin/providers/connections/{id}/health`

Platform administration required. Removes recorded per-model health entries for this connection (all aliases, or one alias via query parameter) so recovered models immediately return to customer catalogs and routing pools.

Operation: `clearVendorModelHealth`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/health" \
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

### alias

Location: **query**. Optional.

```json
{
  "type": "string",
  "minLength": 1,
  "maxLength": 200
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Count of cleared per-model health entries wrapped in data.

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
        "cleared"
      ],
      "properties": {
        "cleared": {
          "type": "integer",
          "minimum": 0
        }
      }
    }
  }
}
```

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

Provider connection does not exist.

## Behavior and supported scope

Platform administration required. Removes recorded per-model health entries for this connection (all aliases, or one alias via query parameter) so recovered models immediately return to customer catalogs and routing pools.

**Supported scope:** implemented
