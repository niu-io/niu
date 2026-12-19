---
title: "Read routing, token, customer charge, and provider payable evidence for a request"
description: "GET /api/v1/admin/requests/{reference}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/requests/{reference}`

Platform administration only. Resolves a request by its public reference (e.g. run-1) and returns multi-attempt routing, token counts (including cached prompt tokens), customer charges, and provider payables without exposing message content or internal UUIDs.

Operation: `getAdminRequestEvidence`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/requests/{reference}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### reference

Location: **path**. **Required.**

```json
{
  "type": "string"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Request routing and billing evidence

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

Request reference not found

## Behavior and supported scope

Platform administration only. Resolves a request by its public reference (e.g. run-1) and returns multi-attempt routing, token counts (including cached prompt tokens), customer charges, and provider payables without exposing message content or internal UUIDs.

**Supported scope:** implemented
