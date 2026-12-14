---
title: "List authorized commercial selling policies and genuine missing-authorization proposals"
description: "GET /api/v1/admin/pricing/policies"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/pricing/policies`

Platform administration only. Returns active platform-standard and workspace-scoped selling policies plus genuine proposals ONLY when verified models genuinely lack selling authorization. Never seeds default tariffs or exposes procurement costs to customers.

Operation: `listCommercialSellingPolicies`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/pricing/policies" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

No path, query, or header parameters are declared.

## Request body

No request body is declared.

## Responses

### HTTP 200

Active selling policies, genuine proposals, and selectable workspaces.

### HTTP 401

Unauthorized.

### HTTP 403

Platform administration required.

## Behavior and supported scope

Platform administration only. Returns active platform-standard and workspace-scoped selling policies plus genuine proposals ONLY when verified models genuinely lack selling authorization. Never seeds default tariffs or exposes procurement costs to customers.

**Supported scope:** implemented
