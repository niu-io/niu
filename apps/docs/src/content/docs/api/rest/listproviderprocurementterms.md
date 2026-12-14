---
title: "List versioned account procurement terms and awaiting-pricing models"
description: "GET /api/v1/admin/providers/{provider}/terms"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/{provider}/terms`

Platform administration only. Read-only view of account-scoped, effective-window versioned procurement terms (active, scheduled future, and historical), persisted key identities (`key_ordinal`, `created_at`, `enabled`), and models currently awaiting procurement basis. Never exposes procurement details to customer APIs.

Operation: `listProviderProcurementTerms`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/{provider}/terms" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### provider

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

Account procurement terms and discovered model status.

### HTTP 401

Unauthorized.

### HTTP 403

Platform administration required.

## Behavior and supported scope

Platform administration only. Read-only view of account-scoped, effective-window versioned procurement terms (active, scheduled future, and historical), persisted key identities (`key_ordinal`, `created_at`, `enabled`), and models currently awaiting procurement basis. Never exposes procurement details to customer APIs.

**Supported scope:** implemented
