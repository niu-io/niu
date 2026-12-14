---
title: "Authorize account-level procurement terms and automatically reconcile covered models"
description: "POST /api/v1/admin/providers/{provider}/terms"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/{provider}/terms`

Platform administration only. Re-validates the clause with exact preview semantics, verifies optional credential revision, prior agreement version, and SHA-256 preview digest guards against stale writes, persists a versioned, server-account-scoped, time-bounded procurement agreement without prematurely invalidating non-overlapping future contracts, preserves existing customer retail prices, and queues background readiness reconciliation.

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

Incomplete, ambiguous, or unsupported pricing terms.

### HTTP 409

Stale preview digest, rotated/paused credential, concurrent agreement update, or overlapping effective window.

## Behavior and supported scope

Platform administration only. Re-validates the clause with exact preview semantics, verifies optional credential revision, prior agreement version, and SHA-256 preview digest guards against stale writes, persists a versioned, server-account-scoped, time-bounded procurement agreement without prematurely invalidating non-overlapping future contracts, preserves existing customer retail prices, and queues background readiness reconciliation.

**Supported scope:** implemented
