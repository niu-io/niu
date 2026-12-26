---
title: "Create or update an operator-configured external sidecar"
description: "POST /api/v1/admin/filters"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/filters`

Requires installation-level administrator authority. Validates the identifier, provider kind, SSRF-hardened endpoint (https or loopback http without userinfo, query, or fragment), bounds, and optional api_key_env variable name. Computes a deterministic SHA-256 configuration_fingerprint and reloads the runtime coordinator. Body limit is 16 KiB.

Operation: `upsertAdminExternalFilter`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/filters" \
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
  "type": "object",
  "additionalProperties": false,
  "required": [
    "id",
    "display_name",
    "provider_kind",
    "endpoint"
  ],
  "properties": {
    "id": {
      "type": "string",
      "pattern": "^[a-z0-9][a-z0-9_-]{0,63}$"
    },
    "display_name": {
      "type": "string",
      "minLength": 1,
      "maxLength": 120
    },
    "provider_kind": {
      "type": "string",
      "enum": [
        "openguardrails",
        "http_evaluate"
      ]
    },
    "endpoint": {
      "type": "string",
      "format": "uri"
    },
    "api_key_env": {
      "type": [
        "string",
        "null"
      ],
      "minLength": 1,
      "maxLength": 128,
      "pattern": "^[A-Za-z0-9_]+$"
    },
    "default_mode": {
      "type": "string",
      "enum": [
        "shadow",
        "filter"
      ],
      "default": "shadow"
    },
    "failure_mode": {
      "type": "string",
      "enum": [
        "fail_open",
        "fail_closed"
      ],
      "default": "fail_open"
    },
    "enabled": {
      "type": "boolean",
      "default": false
    },
    "timeout_ms": {
      "type": "integer",
      "minimum": 10,
      "maximum": 30000,
      "default": 250
    },
    "max_concurrency": {
      "type": "integer",
      "minimum": 1,
      "maximum": 128,
      "default": 16
    },
    "max_request_bytes": {
      "type": "integer",
      "minimum": 1024,
      "maximum": 4194304,
      "default": 262144
    },
    "max_response_bytes": {
      "type": "integer",
      "minimum": 1024,
      "maximum": 4194304,
      "default": 262144
    }
  }
}
```

## Responses

### HTTP 200

External sidecar saved and runtime reloaded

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
        "id",
        "display_name",
        "provider_kind",
        "endpoint",
        "api_key_env",
        "default_mode",
        "failure_mode",
        "enabled",
        "timeout_ms",
        "max_concurrency",
        "max_request_bytes",
        "max_response_bytes",
        "configuration_fingerprint"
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
        "endpoint": {
          "type": "string",
          "format": "uri"
        },
        "api_key_env": {
          "type": [
            "string",
            "null"
          ]
        },
        "default_mode": {
          "type": "string",
          "enum": [
            "shadow",
            "filter"
          ]
        },
        "failure_mode": {
          "type": "string",
          "enum": [
            "fail_open",
            "fail_closed"
          ]
        },
        "enabled": {
          "type": "boolean"
        },
        "timeout_ms": {
          "type": "integer",
          "minimum": 10,
          "maximum": 30000
        },
        "max_concurrency": {
          "type": "integer",
          "minimum": 1,
          "maximum": 128
        },
        "max_request_bytes": {
          "type": "integer",
          "minimum": 1024,
          "maximum": 4194304
        },
        "max_response_bytes": {
          "type": "integer",
          "minimum": 1024,
          "maximum": 4194304
        },
        "configuration_fingerprint": {
          "type": "string",
          "pattern": "^[0-9a-f]{64}$"
        }
      }
    }
  }
}
```

### HTTP 400

Invalid filter identifier, endpoint URL, provider kind, mode, limits, or api_key_env

### HTTP 401

Authentication required

### HTTP 403

Installation administrator authority required

### HTTP 503

Storage temporarily unavailable

## Behavior and supported scope

Requires installation-level administrator authority. Validates the identifier, provider kind, SSRF-hardened endpoint (https or loopback http without userinfo, query, or fragment), bounds, and optional api_key_env variable name. Computes a deterministic SHA-256 configuration_fingerprint and reloads the runtime coordinator. Body limit is 16 KiB.

**Supported scope:** implemented
