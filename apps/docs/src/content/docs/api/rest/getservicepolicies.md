---
title: "Read operator settings and publication state"
description: "GET /api/v1/admin/policies"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/policies`

Platform administrator or installation credential only. The latest private draft can differ from published_revision. A null published_revision means the built-in example is visible.

Operation: `getServicePolicies`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/policies" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

No path, query, or header parameters are declared.

## Request body

No request body is declared.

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

### HTTP 401

Authentication required.

### HTTP 403

Platform access required.

### HTTP 503

Storage unavailable.

## Behavior and supported scope

Platform administrator or installation credential only. The latest private draft can differ from published_revision. A null published_revision means the built-in example is visible.

**Supported scope:** implemented
