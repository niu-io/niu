---
title: "Explicit installation oversight of the Provider dashboard"
description: "GET /api/v1/admin/providers/{provider}/administration"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/{provider}/administration`

Only an active Provider is readable. Soft-deleted and missing Providers return the existing unavailable-resource conflict; audit history is retained.

Operation: `getProviderAdministrationDashboard`.

## Authentication

Use the credential and permission scope described above. Each object below is an alternative; schemes within one object are required together.

```json
[
  {
    "operatorBearer": []
  }
]
```

## HTTP request

Set `NIU_ORIGIN` to your installation origin (without `/v1`). Replace path, query and header placeholders with the required values. Query examples use curl 7.87 or newer to encode values with `--url-query`. Use the credential scope described above; a bearer token must have the authority required by this operation.

```sh
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/{provider}/administration" \
  -H "Authorization: Bearer $NIU_MEMBER_TOKEN"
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

### days

Location: **query**. Optional.

```json
{
  "type": "integer",
  "enum": [
    7,
    30,
    90
  ],
  "default": 30
}
```

### usage_only

Location: **query**. Optional. Return only identity, period, all-time balances and settlements, and selected-period text and media consumption. Skip live offers, earnings, traffic and daily series.

```json
{
  "type": "boolean",
  "default": false
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Same dashboard snapshot as the Provider endpoint

### HTTP 403

Installation access required

### HTTP 409

Provider is missing or deleted

## Behavior and supported scope

Only an active Provider is readable. Soft-deleted and missing Providers return the existing unavailable-resource conflict; audit history is retained.
