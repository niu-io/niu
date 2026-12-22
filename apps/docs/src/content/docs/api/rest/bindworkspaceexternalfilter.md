---
title: "Opt a workspace into an external sidecar with explicit consent and SHA-256 fingerprint"
description: "PUT /api/v1/workspaces/{workspace}/filters/{filter}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/workspaces/{workspace}/filters/{filter}`

Requires workspace write access. Enforces explicit external processing consent (consent_to_external_processing must be true) and rejects disabled sidecars or stale/mismatched configuration_fingerprint values. Persists the binding and reloads the runtime coordinator. Body limit is 4 KiB.

Operation: `bindWorkspaceExternalFilter`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/workspaces/{workspace}/filters/{filter}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
```

## Parameters

### workspace

Location: **path**. **Required.** Workspace UUID or readable slug.

```json
{
  "type": "string"
}
```

### filter

Location: **path**. **Required.**

```json
{
  "type": "string",
  "pattern": "^[a-z0-9][a-z0-9_-]{0,63}$"
}
```

## Request body

### application/json

**Required.**



```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "mode",
    "configuration_fingerprint",
    "consent_to_external_processing"
  ],
  "properties": {
    "mode": {
      "type": "string",
      "enum": [
        "shadow",
        "filter"
      ]
    },
    "configuration_fingerprint": {
      "type": "string",
      "pattern": "^[0-9a-f]{64}$"
    },
    "consent_to_external_processing": {
      "type": "boolean"
    }
  }
}
```

## Responses

### HTTP 200

Workspace external sidecar binding saved

Content type: `application/json`.

```json
{
  "type": "object",
  "additionalProperties": false,
  "required": [
    "data"
  ],
  "properties": {
    "data": {
      "type": "object",
      "required": [
        "organization_id",
        "project_id",
        "filter_id",
        "mode",
        "configuration_fingerprint",
        "consent_to_external_processing",
        "consented_by"
      ],
      "properties": {
        "organization_id": {
          "type": "string",
          "format": "uuid"
        },
        "project_id": {
          "type": "string",
          "format": "uuid"
        },
        "filter_id": {
          "type": "string"
        },
        "mode": {
          "type": "string",
          "enum": [
            "shadow",
            "filter"
          ]
        },
        "configuration_fingerprint": {
          "type": "string",
          "pattern": "^[0-9a-f]{64}$"
        },
        "consent_to_external_processing": {
          "type": "boolean"
        },
        "consented_by": {
          "type": "string"
        }
      }
    }
  }
}
```

### HTTP 400

Missing explicit consent, disabled sidecar, or mismatched configuration fingerprint

### HTTP 401

Authentication required

### HTTP 403

Workspace write access required

### HTTP 404

Workspace or external sidecar not found

### HTTP 503

Storage temporarily unavailable

## Behavior and supported scope

Requires workspace write access. Enforces explicit external processing consent (consent_to_external_processing must be true) and rejects disabled sidecars or stale/mismatched configuration_fingerprint values. Persists the binding and reloads the runtime coordinator. Body limit is 4 KiB.

**Supported scope:** implemented
