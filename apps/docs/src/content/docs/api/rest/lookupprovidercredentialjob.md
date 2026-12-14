---
title: "Look up one provider credential job by idempotency key for read-only reconciliation"
description: "GET /api/v1/admin/providers/jobs"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/providers/jobs`

Platform administration required. Strictly read-only lookup scoped to the caller's authorized access scope and target preset or connection. Returns queued, running, transient_error, succeeded, failed, or canceled job metadata without mutating state or re-sending probes.

Operation: `lookupProviderCredentialJob`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/providers/jobs" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  --url-query 'operation=<OPERATION>' \
  --url-query 'idempotency_key=<IDEMPOTENCY_KEY>'
```

## Parameters

### operation

Location: **query**. **Required.**

```json
{
  "type": "string",
  "enum": [
    "connect",
    "replace",
    "resume"
  ]
}
```

### idempotency_key

Location: **query**. **Required.**

```json
{
  "type": "string",
  "minLength": 1,
  "maxLength": 128
}
```

### preset

Location: **query**. Optional.

```json
{
  "type": "string",
  "minLength": 1,
  "maxLength": 64
}
```

### connection_id

Location: **query**. Optional.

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

Matched job and associated connection snapshot (if created).

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "object"
    },
    "vendor": {
      "type": [
        "object",
        "null"
      ]
    }
  }
}
```

### HTTP 400

Invalid operation, target, or idempotency key.

### HTTP 401

Invalid or expired administrative credential.

### HTTP 403

Platform administration permission required.

### HTTP 404

No matching job recorded in this scope.

## Behavior and supported scope

Platform administration required. Strictly read-only lookup scoped to the caller's authorized access scope and target preset or connection. Returns queued, running, transient_error, succeeded, failed, or canceled job metadata without mutating state or re-sending probes.

**Supported scope:** implemented
