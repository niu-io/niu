---
title: "Parse and preview account-level procurement terms without writing"
description: "POST /api/v1/admin/providers/{provider}/terms/preview"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/{provider}/terms/preview`

Platform administration only. Parses natural-language clauses or structured rates locally on the Niu server without external parser calls. Saves valid discount agreements independently without requiring manual per-model conversion, preserves existing customer retail prices, never invents a default markup, and reports only specific missing or ambiguous clause facts.

Operation: `previewProviderProcurementTerms`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/{provider}/terms/preview" \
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

### HTTP 200

Read-only preview of parsed scope, basis, and missing facts.

## Behavior and supported scope

Platform administration only. Parses natural-language clauses or structured rates locally on the Niu server without external parser calls. Saves valid discount agreements independently without requiring manual per-model conversion, preserves existing customer retail prices, never invents a default markup, and reports only specific missing or ambiguous clause facts.

**Supported scope:** implemented
