---
title: "Clear or discard one exact personal unsent Chat draft"
description: "DELETE /api/v1/workspaces/{workspace}/chats/drafts/{draft}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /api/v1/workspaces/{workspace}/chats/drafts/{draft}`

Deletes one owner-scoped unsent draft. When expected_revision is provided (such as clearing a draft consumed by a sent message), refuses deletion with 409 if a newer revision already exists so newer edits are never lost.

Operation: `deleteChatUnsentDraft`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/api/v1/workspaces/{workspace}/chats/drafts/{draft}" \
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

### draft

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
}
```

### expected_revision

Location: **query**. Optional.

```json
{
  "type": "integer",
  "format": "int64",
  "minimum": 1
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Draft removed (or already absent) and remaining draft count.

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
        "deleted",
        "draft_count"
      ],
      "properties": {
        "deleted": {
          "type": "boolean"
        },
        "draft_count": {
          "type": "integer",
          "format": "int64",
          "minimum": 0
        }
      }
    }
  }
}
```

### HTTP 401

Missing or invalid authentication.

### HTTP 403

Insufficient permission, workspace scope, or Origin validation failure.

### HTTP 409

A newer draft revision exists; deletion refused to protect unsent edits.

### HTTP 500

Internal storage failure.

### HTTP 503

Storage unavailable.

## Behavior and supported scope

Deletes one owner-scoped unsent draft. When expected_revision is provided (such as clearing a draft consumed by a sent message), refuses deletion with 409 if a newer revision already exists so newer edits are never lost.

**Supported scope:** implemented
