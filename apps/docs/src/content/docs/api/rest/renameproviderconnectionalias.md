---
title: "Rename a Provider API key alias without rotating or invalidating its revision"
description: "PATCH /api/v1/admin/providers/connections/{id}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PATCH /api/v1/admin/providers/connections/{id}`

Platform administration only. Updates ONLY vendor_credential_metadata.key_alias (initializing metadata for legacy connections if needed) without modifying vendors.revision or invalidating bound contracts and verification evidence.

Operation: `renameProviderConnectionAlias`.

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
curl --fail-with-body -X PATCH "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}" \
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
    "key_alias"
  ],
  "properties": {
    "key_alias": {
      "type": "string",
      "minLength": 1,
      "maxLength": 100
    }
  }
}
```

## Responses

### HTTP 200

Updated credential metadata identity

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
        "short_label",
        "active_vendor_revision"
      ],
      "properties": {
        "vendor_id": {
          "type": "string",
          "format": "uuid"
        },
        "short_label": {
          "type": "string"
        },
        "key_alias": {
          "type": [
            "string",
            "null"
          ]
        },
        "active_vendor_revision": {
          "type": "integer"
        }
      },
      "additionalProperties": true
    }
  }
}
```

### HTTP 400

Invalid key alias

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Credential not found

## Behavior and supported scope

Platform administration only. Updates ONLY vendor_credential_metadata.key_alias (initializing metadata for legacy connections if needed) without modifying vendors.revision or invalidating bound contracts and verification evidence.

**Supported scope:** implemented
