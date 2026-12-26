---
title: "List built-in mode and consented external sidecars for a workspace"
description: "GET /api/v1/workspaces/{workspace}/filters"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/workspaces/{workspace}/filters`

Requires workspace read access. Returns the workspace's effective niu-guardrails-basic mode and enabled external sidecars with consent status and whether the stored configuration_fingerprint matches the current sidecar revision.

Operation: `listWorkspaceFilters`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/workspaces/{workspace}/filters" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### workspace

Location: **path**. **Required.** Workspace UUID or readable slug.

```json
{
  "type": "string"
}
```

## Request body

No request body is declared.

## Responses

### HTTP 200

Workspace basic mode and external sidecar bindings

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
      "additionalProperties": false,
      "required": [
        "basic_mode",
        "filters"
      ],
      "properties": {
        "basic_mode": {
          "type": "string",
          "enum": [
            "observe",
            "redact_restore",
            "redact",
            "block"
          ]
        },
        "filters": {
          "type": "array",
          "items": {
            "type": "object",
            "required": [
              "id",
              "display_name",
              "provider_kind",
              "default_mode",
              "configuration_fingerprint",
              "enabled",
              "mode",
              "consent_to_external_processing",
              "stale_fingerprint"
            ],
            "properties": {
              "id": {
                "type": "string"
              },
              "display_name": {
                "type": "string"
              },
              "provider_kind": {
                "type": "string",
                "enum": [
                  "openguardrails",
                  "http_evaluate"
                ]
              },
              "default_mode": {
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
              "enabled": {
                "type": "boolean"
              },
              "mode": {
                "type": "string",
                "enum": [
                  "shadow",
                  "filter"
                ]
              },
              "consent_to_external_processing": {
                "type": "boolean"
              },
              "stale_fingerprint": {
                "type": "boolean"
              }
            }
          }
        }
      }
    }
  }
}
```

### HTTP 401

Authentication required

### HTTP 403

Workspace read access required

### HTTP 404

Workspace not found

### HTTP 503

Storage temporarily unavailable

## Behavior and supported scope

Requires workspace read access. Returns the workspace's effective niu-guardrails-basic mode and enabled external sidecars with consent status and whether the stored configuration_fingerprint matches the current sidecar revision.

**Supported scope:** implemented
