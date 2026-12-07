---
title: "List platform and root administrators"
description: "GET /api/v1/admin/administrators"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/admin/administrators`

Platform administrators only. Returns active root and delegated platform administrators, recent grant/revoke audit events, and whether the current session may modify administrator assignments. Responses carry Cache-Control: no-store.

Operation: `listPlatformAdministrators`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/admin/administrators" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

No path, query, or header parameters are declared.

## Request body

No request body is declared.

## Responses

### HTTP 200

Current administrators and recent access changes.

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
        "can_manage",
        "requires_password_confirmation",
        "root_admin_count",
        "administrators",
        "events"
      ],
      "properties": {
        "can_manage": {
          "type": "boolean"
        },
        "requires_password_confirmation": {
          "type": "boolean"
        },
        "root_admin_count": {
          "type": "integer",
          "minimum": 0
        },
        "administrators": {
          "type": "array",
          "items": {
            "type": "object",
            "required": [
              "operator_id",
              "name",
              "level",
              "root_admin",
              "created_at"
            ],
            "properties": {
              "operator_id": {
                "type": "string",
                "format": "uuid"
              },
              "name": {
                "type": "string"
              },
              "email": {
                "type": [
                  "string",
                  "null"
                ]
              },
              "level": {
                "type": "string",
                "enum": [
                  "platform_admin",
                  "root_admin"
                ]
              },
              "root_admin": {
                "type": "boolean"
              },
              "organization_id": {
                "type": [
                  "string",
                  "null"
                ],
                "format": "uuid"
              },
              "organization_name": {
                "type": [
                  "string",
                  "null"
                ]
              },
              "created_at": {
                "type": "string"
              },
              "granted_at": {
                "type": [
                  "string",
                  "null"
                ]
              },
              "granted_by": {
                "type": [
                  "string",
                  "null"
                ]
              },
              "granted_reason": {
                "type": [
                  "string",
                  "null"
                ]
              }
            }
          }
        },
        "events": {
          "type": "array",
          "items": {
            "type": "object",
            "required": [
              "id",
              "operator_id",
              "operator_name",
              "granted",
              "role_level",
              "actor_kind",
              "actor_label",
              "created_at"
            ],
            "properties": {
              "id": {
                "type": "string",
                "format": "uuid"
              },
              "operator_id": {
                "type": "string",
                "format": "uuid"
              },
              "operator_name": {
                "type": "string"
              },
              "operator_email": {
                "type": [
                  "string",
                  "null"
                ]
              },
              "granted": {
                "type": "boolean"
              },
              "role_level": {
                "type": "string",
                "enum": [
                  "platform_admin",
                  "root_admin"
                ]
              },
              "actor_kind": {
                "type": "string"
              },
              "actor_operator_id": {
                "type": [
                  "string",
                  "null"
                ],
                "format": "uuid"
              },
              "actor_label": {
                "type": "string"
              },
              "reason": {
                "type": [
                  "string",
                  "null"
                ]
              },
              "created_at": {
                "type": "string"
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

Missing or invalid bearer credential.

### HTTP 403

Caller does not have active platform administrator authority.

## Behavior and supported scope

Platform administrators only. Returns active root and delegated platform administrators, recent grant/revoke audit events, and whether the current session may modify administrator assignments. Responses carry Cache-Control: no-store.

**Supported scope:** implemented
