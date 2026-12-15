---
title: "Confirm atomic cutover for a staged Provider key rotation"
description: "POST /api/v1/admin/providers/connections/{id}/rotate/{job_id}/confirm"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/{id}/rotate/{job_id}/confirm`

Platform administration only. Explicitly authorizes cutting over a `waiting_confirmation` candidate key after verifying coverage reduction and procurement account scope changes inside a single transaction.

Operation: `confirmProviderConnectionRotation`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/{id}/rotate/{job_id}/confirm" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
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

### job_id

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
}
```

## Request body

### application/json

Optional.



```json
{
  "type": "object",
  "additionalProperties": false,
  "properties": {
    "approved_lost_models": {
      "type": [
        "array",
        "null"
      ],
      "items": {
        "type": "string"
      }
    },
    "allow_unproven_account_deactivation": {
      "type": "boolean"
    }
  }
}
```

## Responses

### HTTP 200

Candidate key atomically promoted to live credential

Content type: `application/json`.

```json
{
  "type": "object",
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "object",
      "required": [
        "vendor",
        "job",
        "reauthorized_offers"
      ],
      "properties": {
        "vendor": {
          "type": "object",
          "additionalProperties": true
        },
        "job": {
          "type": "object",
          "additionalProperties": true
        },
        "reauthorized_offers": {
          "type": "integer"
        }
      }
    }
  }
}
```

### HTTP 400

Invalid confirmation payload

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 404

Rotation job not found

### HTTP 409

Rotation job is not awaiting confirmation or state changed

## Behavior and supported scope

Platform administration only. Explicitly authorizes cutting over a `waiting_confirmation` candidate key after verifying coverage reduction and procurement account scope changes inside a single transaction.

**Supported scope:** implemented
