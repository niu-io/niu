---
title: "Onboard a Provider credential with durable discovery and optional bounded verification"
description: "POST /api/v1/admin/providers/connections/onboard"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`POST /api/v1/admin/providers/connections/onboard`

Platform administration only. Saves an encrypted Provider API key, deduplicates identical keys within the same security domain via keyed HMAC fingerprint without resurrecting paused keys, and launches a durable background onboarding job (catalog discovery, official pricing resolution, optional platform-borne bounded live probe, and opt-in standard retail price publication when explicit consent is recorded).

Operation: `onboardProviderConnection`.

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
curl --fail-with-body -X POST "$NIU_ORIGIN/api/v1/admin/providers/connections/onboard" \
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
    "api_key"
  ],
  "properties": {
    "preset_id": {
      "type": [
        "string",
        "null"
      ]
    },
    "provider_id": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid"
    },
    "name": {
      "type": [
        "string",
        "null"
      ]
    },
    "key_alias": {
      "type": [
        "string",
        "null"
      ]
    },
    "adapter": {
      "type": [
        "string",
        "null"
      ]
    },
    "api_base": {
      "type": [
        "string",
        "null"
      ]
    },
    "api_key": {
      "type": "string",
      "minLength": 1
    },
    "account_scope_key": {
      "type": [
        "string",
        "null"
      ]
    },
    "probe_budget_authorized": {
      "type": "boolean"
    },
    "probe_budget_currency": {
      "type": "string",
      "enum": [
        "USD",
        "CNY"
      ],
      "default": "USD"
    },
    "probe_budget_cap_nanos": {
      "type": [
        "integer",
        "null"
      ],
      "minimum": 0
    },
    "auto_publish_standard_price": {
      "type": "boolean"
    },
    "retail_publication_consent": {
      "type": "boolean"
    },
    "auto_publish_retail_margin_bps": {
      "type": [
        "integer",
        "null"
      ],
      "minimum": 0,
      "maximum": 9999
    },
    "idempotency_key": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid"
    },
    "personal_organization_id": {
      "type": [
        "string",
        "null"
      ],
      "format": "uuid",
      "deprecated": true,
      "description": "Omit for shared Providers. A non-null owner is rejected before discovery or storage."
    },
    "access_scope": {
      "type": [
        "string",
        "null"
      ],
      "enum": [
        "commercial",
        null
      ],
      "description": "Omit or set commercial for a shared Provider connection. Legacy direct account scopes are rejected."
    }
  }
}
```

## Responses

### HTTP 200

Existing identical credential located in the same security domain (deduplicated)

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
        "deduplicated",
        "vendor_id"
      ],
      "properties": {
        "deduplicated": {
          "type": "boolean"
        },
        "vendor_id": {
          "type": "string",
          "format": "uuid"
        },
        "provider_id": {
          "type": [
            "string",
            "null"
          ],
          "format": "uuid"
        },
        "job": {
          "type": [
            "object",
            "null"
          ],
          "additionalProperties": true
        }
      },
      "additionalProperties": true
    }
  }
}
```

### HTTP 202

Credential saved and durable onboarding job accepted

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
        "deduplicated",
        "vendor_id"
      ],
      "properties": {
        "deduplicated": {
          "type": "boolean"
        },
        "vendor_id": {
          "type": "string",
          "format": "uuid"
        },
        "provider_id": {
          "type": [
            "string",
            "null"
          ],
          "format": "uuid"
        },
        "job": {
          "type": [
            "object",
            "null"
          ],
          "additionalProperties": true
        }
      },
      "additionalProperties": true
    }
  }
}
```

### HTTP 400

Invalid ownership, preset, API key, consent or endpoint settings

### HTTP 401

Authentication required

### HTTP 403

Platform administration required

### HTTP 409

Conflicting provider or credential state

## Behavior and supported scope

Platform administration only. Saves an encrypted Provider API key, deduplicates identical keys within the same security domain via keyed HMAC fingerprint without resurrecting paused keys, and launches a durable background onboarding job (catalog discovery, official pricing resolution, optional platform-borne bounded live probe, and opt-in standard retail price publication when explicit consent is recorded).

**Supported scope:** implemented
