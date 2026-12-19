---
title: "Cancel a staged Provider key rotation without interrupting the active key"
description: "POST /api/v1/admin/providers/connections/{id}/rotate/{job_id}/cancel"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/rotate/{job_id}/cancel`

Platform administration only. Cancels an active or waiting candidate key rotation and erases the staged candidate ciphertext while keeping the current live key uninterrupted.

Operation: `cancelProviderConnectionRotation`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/rotate/{job_id}/cancel" \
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

### job_id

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

Cancelled rotation job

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

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Rotation job not found

## Behavior and supported scope

Platform administration only. Cancels an active or waiting candidate key rotation and erases the staged candidate ciphertext while keeping the current live key uninterrupted.

**Supported scope:** implemented
