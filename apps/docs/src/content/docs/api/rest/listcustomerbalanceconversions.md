---
title: "List cross-currency customer balance conversions"
description: "GET /api/v1/organizations/{organization}/billing/conversions"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/organizations/{organization}/billing/conversions`

Requires platform administration or scoped customer billing read authority. Lists immutable balance conversion receipts for the organization newest first.

Operation: `listCustomerBalanceConversions`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/organizations/{organization}/billing/conversions" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### organization

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
}
```

### limit

Location: **query**. Optional.

```json
{
  "type": "integer",
  "minimum": 1,
  "maximum": 100
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

List of balance conversion receipts

### HTTP 401

Authentication required

### HTTP 404

Organization missing or outside authorized scope

## Behavior and supported scope

Requires platform administration or scoped customer billing read authority. Lists immutable balance conversion receipts for the organization newest first.

**Supported scope:** implemented
