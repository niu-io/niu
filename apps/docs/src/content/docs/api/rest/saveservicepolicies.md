---
title: "Save, publish or withdraw service policies"
description: "PUT /api/v1/admin/policies"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/admin/policies`

Platform administrator or installation credential only. Draft saves private settings. Publish confirms both operator names, address, contact and applicable documents for this edition. External replacements and support links must use HTTPS without credentials. Withdraw reverts public pages to the built-in example. Each change appends an audited revision.

Operation: `saveServicePolicies`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/admin/policies" \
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
  "properties": {
    "expected_revision": {
      "type": "string",
      "pattern": "^(0|[1-9][0-9]*)$"
    },
    "edition": {
      "type": "string"
    },
    "action": {
      "type": "string",
      "enum": [
        "draft",
        "publish",
        "withdraw"
      ]
    },
    "settings": {
      "type": "object",
      "properties": {
        "company_name_zh": {
          "type": "string",
          "maxLength": 160,
          "minLength": 1
        },
        "company_name_en": {
          "type": "string",
          "maxLength": 160,
          "minLength": 1
        },
        "address": {
          "type": "string",
          "maxLength": 320,
          "minLength": 0
        },
        "email": {
          "type": "string",
          "maxLength": 254,
          "minLength": 0
        },
        "privacy_url": {
          "type": "string",
          "maxLength": 2048,
          "minLength": 0
        },
        "terms_url": {
          "type": "string",
          "maxLength": 2048,
          "minLength": 0
        },
        "support_url": {
          "type": "string",
          "maxLength": 2048,
          "minLength": 0
        }
      },
      "required": [
        "company_name_zh",
        "company_name_en",
        "address",
        "email",
        "privacy_url",
        "terms_url",
        "support_url"
      ],
      "additionalProperties": false
    }
  },
  "required": [
    "expected_revision",
    "edition",
    "action",
    "settings"
  ],
  "additionalProperties": false
}
```

## Responses

### HTTP 200

Policy snapshot with the current payload capture mode.

Content type: `application/json`.

```json
{
  "type": "object",
  "properties": {
    "data": {
      "type": "object",
      "properties": {
        "revision": {
          "type": "string",
          "pattern": "^(0|[1-9][0-9]*)$"
        },
        "published_revision": {
          "type": [
            "string",
            "null"
          ]
        },
        "updated_at": {
          "type": [
            "string",
            "null"
          ],
          "format": "date-time"
        },
        "edition": {
          "type": "string"
        },
        "settings": {
          "type": "object",
          "properties": {
            "company_name_zh": {
              "type": "string",
              "maxLength": 160,
              "minLength": 1
            },
            "company_name_en": {
              "type": "string",
              "maxLength": 160,
              "minLength": 1
            },
            "address": {
              "type": "string",
              "maxLength": 320,
              "minLength": 0
            },
            "email": {
              "type": "string",
              "maxLength": 254,
              "minLength": 0
            },
            "privacy_url": {
              "type": "string",
              "maxLength": 2048,
              "minLength": 0
            },
            "terms_url": {
              "type": "string",
              "maxLength": 2048,
              "minLength": 0
            },
            "support_url": {
              "type": "string",
              "maxLength": 2048,
              "minLength": 0
            }
          },
          "required": [
            "company_name_zh",
            "company_name_en",
            "address",
            "email",
            "privacy_url",
            "terms_url",
            "support_url"
          ],
          "additionalProperties": false
        },
        "payload_capture": {
          "type": "string",
          "enum": [
            "default",
            "opt-in",
            "disabled"
          ]
        }
      },
      "required": [
        "revision",
        "published_revision",
        "updated_at",
        "edition",
        "settings",
        "payload_capture"
      ],
      "additionalProperties": false
    }
  },
  "required": [
    "data"
  ],
  "additionalProperties": false
}
```

### HTTP 400

Invalid settings or revision.

### HTTP 401

Authentication required.

### HTTP 403

Platform access required.

### HTTP 409

Reload the latest revision and edition before retrying.

### HTTP 413

Request exceeds 48 KiB.

### HTTP 415

JSON is required.

### HTTP 422

Invalid request shape.

### HTTP 503

Storage unavailable.

## Behavior and supported scope

Platform administrator or installation credential only. Draft saves private settings. Publish confirms both operator names, address, contact and applicable documents for this edition. External replacements and support links must use HTTPS without credentials. Withdraw reverts public pages to the built-in example. Each change appends an audited revision.

**Supported scope:** implemented
