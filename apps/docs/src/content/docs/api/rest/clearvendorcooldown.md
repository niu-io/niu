---
title: "Manual cooldown bypass rejected (verification evidence required)"
description: "DELETE /api/v1/admin/providers/connections/{vendor}/cooldown"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`DELETE /api/v1/admin/providers/connections/{vendor}/cooldown`

Platform administration only. Manual clearing of credential isolation without new valid execution evidence is forbidden. Always returns HTTP 409 verification_evidence_required and leaves isolation state intact; run a bounded verification probe with explicit budget authorization or wait for automatic bounded recovery.

Operation: `clearVendorCooldown`.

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
curl --fail-with-body -X DELETE "$NIU_ORIGIN/api/v1/admin/providers/connections/{vendor}/cooldown" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### vendor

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

### HTTP 401

Invalid administrative credential.

### HTTP 403

Platform permission required.

### HTTP 404

Credential not found.

### HTTP 409

Manual cooldown clearing without new valid execution evidence is rejected.

### HTTP 503

Storage unavailable.

## Behavior and supported scope

Platform administration only. Manual clearing of credential isolation without new valid execution evidence is forbidden. Always returns HTTP 409 verification_evidence_required and leaves isolation state intact; run a bounded verification probe with explicit budget authorization or wait for automatic bounded recovery.

**Supported scope:** implemented
