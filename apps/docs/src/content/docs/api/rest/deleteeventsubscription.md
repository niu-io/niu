---
title: "Delete a workspace event subscription"
description: "DELETE /v1/events/{slug}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /v1/events/{slug}`

Requires a current workspace API key with events:write. Tombstones the subscription out of the active workspace quota (freeing one of the 32 subscription slots), cancels pending/sending deliveries, and records a deletion revision in subscription history.

Operation: `deleteEventSubscription`.

## Authentication

Use the credential and permission scope described above. Each object below is an alternative; schemes within one object are required together.

```json
[
  {
    "bearerAuth": []
  },
  {
    "niuApiKeyAuth": []
  }
]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

Authentication alternative: `bearerAuth`.

```sh
curl --fail-with-body -X DELETE "$NIU_ORIGIN/v1/events/{slug}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

Authentication alternative: `niuApiKeyAuth`.

```sh
curl --fail-with-body -X DELETE "$NIU_ORIGIN/v1/events/{slug}" \
  -H "X-Niu-API-Key: $NIU_API_KEY"
```

## Parameters

### slug

Location: **path**. **Required.**

```json
{
  "type": "string",
  "pattern": "^[a-z0-9]+(-[a-z0-9]+)*$",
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

Invalid, expired or revoked key

### HTTP 403

events:write capability required

### HTTP 404

Subscription not found

### HTTP 409

Expected revision conflict

## Behavior and supported scope

Requires a current workspace API key with events:write. Tombstones the subscription out of the active workspace quota (freeing one of the 32 subscription slots), cancels pending/sending deliveries, and records a deletion revision in subscription history.

**Supported scope:** implemented
