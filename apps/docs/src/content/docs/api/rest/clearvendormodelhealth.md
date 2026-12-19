---
title: "Manual health-flag bypass rejected (verification evidence required)"
description: "DELETE /api/v1/admin/providers/connections/{id}/health"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /api/v1/admin/providers/connections/{id}/health`

Platform administration required. Manual clearing of per-model health isolation without new valid execution evidence is forbidden. Always returns HTTP 409 verification_evidence_required and leaves isolation state intact; run a budgeted verification probe via POST /api/v1/admin/providers/connections/{id}/health or wait for automatic bounded recovery.

Operation: `clearVendorModelHealth`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/health" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### id

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
}
```

### alias

Location: **query**. Optional.

```json
{
  "type": "string",
  "minLength": 1,
  "maxLength": 200
}
```

## Request body

No request body is declared.

## Responses

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

Provider connection does not exist.

### HTTP 409

Manual health-flag clearing without new valid execution evidence is rejected.

## Behavior and supported scope

Platform administration required. Manual clearing of per-model health isolation without new valid execution evidence is forbidden. Always returns HTTP 409 verification_evidence_required and leaves isolation state intact; run a budgeted verification probe via POST /api/v1/admin/providers/connections/{id}/health or wait for automatic bounded recovery.

**Supported scope:** implemented
