---
title: "Review: Delete a workspace event subscription"
description: "DELETE /api/v1/workspaces/{workspace}/events/{slug}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /api/v1/workspaces/{workspace}/events/{slug}`

Deletes an active workspace event subscription under a member session with Write permission (Owner or Admin) or installation administrator, cancelling pending deliveries and freeing its workspace quota slot.

Operation: `deleteWorkspaceReviewEventSubscription`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/api/v1/workspaces/{workspace}/events/{slug}" \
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

### slug

Location: **path**. **Required.**

```json
{
  "type": "string",
  "pattern": "^[a-z0-9]+(?:-[a-z0-9]+)*$",
  "maxLength": 80
}
```

### revision

Location: **query**. Optional.

```json
{
  "type": "integer",
  "minimum": 1
}
```

## Request body

No request body is declared.

## Responses

### HTTP 204

Subscription deleted

### HTTP 400

Invalid slug or revision

### HTTP 401

Authentication required

### HTTP 403

Write permission required

### HTTP 404

Scoped subscription not found

### HTTP 409

Expected revision conflict

## Behavior and supported scope

Deletes an active workspace event subscription under a member session with Write permission (Owner or Admin) or installation administrator, cancelling pending deliveries and freeing its workspace quota slot.

**Supported scope:** implemented
