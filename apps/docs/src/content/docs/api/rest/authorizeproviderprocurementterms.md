---
title: "Authorize account-level procurement terms and automatically reconcile covered models"
description: "POST /api/v1/admin/providers/{provider}/terms"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/{provider}/terms`

Platform administration only. Persists a versioned, server-account-scoped, time-bounded procurement agreement without prematurely invalidating non-overlapping future contracts, preserves existing customer retail prices without silently modifying them, and triggers automatic route materialization, bounded live verification, and routing registry publication.

Operation: `authorizeProviderProcurementTerms`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/{provider}/terms" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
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

### application/json

**Required.**



```json
{
  "type": "object"
}
```

## Responses

### HTTP 201

Terms authorized and automatic readiness reconciliation initiated.

### HTTP 400

Incomplete or ambiguous pricing terms.

### HTTP 409

Effective window overlaps an existing scheduled future contract.

## Behavior and supported scope

Platform administration only. Persists a versioned, server-account-scoped, time-bounded procurement agreement without prematurely invalidating non-overlapping future contracts, preserves existing customer retail prices without silently modifying them, and triggers automatic route materialization, bounded live verification, and routing registry publication.

**Supported scope:** implemented
