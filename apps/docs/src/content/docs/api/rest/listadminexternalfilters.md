---
title: "List external guardrail sidecars, built-in mode, and runtime metrics"
description: "GET /api/v1/admin/filters"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/filters`

Requires installation-level administrator authority. Returns the active default mode for niu-guardrails-basic, bounded in-memory filter/shadow runtime metrics, and configured external sidecars with circuit-breaker snapshots. Never returns raw sidecar bearer tokens (only api_key_env variable names).

Operation: `listAdminExternalFilters`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/filters" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

No path, query, or header parameters are declared.

## Request body

No request body is declared.

## Responses

### HTTP 200

External sidecars, default basic mode, and runtime metrics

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
        "basic_default_mode",
        "metrics",
        "filters",
        "stored_revision",
        "applied_revision"
      ],
      "properties": {
        "stored_revision": {
          "type": "integer",
          "format": "int64",
          "minimum": 1
        },
        "applied_revision": {
          "type": "integer",
          "format": "int64",
          "minimum": 1
        },
        "basic_default_mode": {
          "type": "string",
          "enum": [
            "observe",
            "redact_restore",
            "redact",
            "block"
          ]
        },
        "metrics": {
          "type": "object",
          "required": [
            "observed_events",
            "shadow_dropped",
            "filter_denials",
            "filter_redactions",
            "active_sidecars",
            "basic_default_mode"
          ],
          "properties": {
            "revision": {
              "type": "integer",
              "format": "int64",
              "minimum": 1
            },
            "observed_events": {
              "type": "integer",
              "format": "int64",
              "minimum": 0
            },
            "shadow_dropped": {
              "type": "integer",
              "format": "int64",
              "minimum": 0
            },
            "filter_denials": {
              "type": "integer",
              "format": "int64",
              "minimum": 0
            },
            "filter_redactions": {
              "type": "integer",
              "format": "int64",
              "minimum": 0
            },
            "active_sidecars": {
              "type": "integer",
              "format": "int64",
              "minimum": 0
            },
            "basic_default_mode": {
              "type": "string",
              "enum": [
                "observe",
                "redact_restore",
                "redact",
                "block"
              ]
            }
          }
        },
        "filters": {
          "type": "array",
          "items": {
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
              "configuration_fingerprint",
              "circuit_status"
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
              },
              "circuit_status": {
                "type": [
                  "object",
                  "null"
                ],
                "properties": {
                  "id": {
                    "type": "string"
                  },
                  "state": {
                    "type": "string",
                    "enum": [
                      "closed",
                      "half_open",
                      "open"
                    ]
                  },
                  "requests": {
                    "type": "integer",
                    "format": "int64",
                    "minimum": 0
                  },
                  "errors": {
                    "type": "integer",
                    "format": "int64",
                    "minimum": 0
                  },
                  "circuit_open_skips": {
                    "type": "integer",
                    "format": "int64",
                    "minimum": 0
                  }
                }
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

Installation administrator authority required

### HTTP 503

Storage temporarily unavailable

## Behavior and supported scope

Requires installation-level administrator authority. Returns the active default mode for niu-guardrails-basic, bounded in-memory filter/shadow runtime metrics, and configured external sidecars with circuit-breaker snapshots. Never returns raw sidecar bearer tokens (only api_key_env variable names).

**Supported scope:** implemented
