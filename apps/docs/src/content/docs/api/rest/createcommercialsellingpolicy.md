---
title: "Authorize a platform-standard or workspace-scoped selling policy"
description: "POST /api/v1/admin/pricing/policies"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/pricing/policies`

Platform administration only. Persists an explicit selling authorization atomically with Idempotency-Key deduplication, wakes covered models for automatic tariff materialization, bounded live verification, and routing publication, and returns 201 immediately. Workspace waivers are strictly scoped to one workspace and apply only to contractually verified zero-upstream-fee models; never creates a globally free price.

Operation: `createCommercialSellingPolicy`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/pricing/policies" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

No path, query, or header parameters are declared.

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

Selling policy authorized and reconciliation queued.

### HTTP 400

Invalid scope, rule kind, or missing workspace.

## Behavior and supported scope

Platform administration only. Persists an explicit selling authorization atomically with Idempotency-Key deduplication, wakes covered models for automatic tariff materialization, bounded live verification, and routing publication, and returns 201 immediately. Workspace waivers are strictly scoped to one workspace and apply only to contractually verified zero-upstream-fee models; never creates a globally free price.

**Supported scope:** implemented
