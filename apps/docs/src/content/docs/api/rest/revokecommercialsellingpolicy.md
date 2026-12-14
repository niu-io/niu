---
title: "Revoke an authorized selling policy without harming existing service"
description: "DELETE /api/v1/admin/pricing/policies/{policy}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /api/v1/admin/pricing/policies/{policy}`

Platform administration only. Marks the policy revoked for future models while keeping all already-published standard and workspace tariffs intact.

Operation: `revokeCommercialSellingPolicy`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/api/v1/admin/pricing/policies/{policy}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### policy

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

Policy revoked.

### HTTP 404

Active policy not found.

## Behavior and supported scope

Platform administration only. Marks the policy revoked for future models while keeping all already-published standard and workspace tariffs intact.

**Supported scope:** implemented
