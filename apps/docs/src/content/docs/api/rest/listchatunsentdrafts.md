---
title: "List persistent personal unsent Chat drafts"
description: "GET /api/v1/workspaces/{workspace}/chats/drafts"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`GET /api/v1/workspaces/{workspace}/chats/drafts`

Returns all non-expired unsent composer drafts scoped to the authenticated owner and workspace, ordered most-recently-updated first. Read authorization and workspace scope are required. Viewing or recovering drafts never charges the workspace.

Operation: `listChatUnsentDrafts`.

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
curl --fail-with-body -X GET "$NIU_ORIGIN/api/v1/workspaces/{workspace}/chats/drafts" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN"
```

## Parameters

### workspace

Location: **path**. **Required.**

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

Owner-scoped non-expired unsent drafts ordered by recency.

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
        "drafts"
      ],
      "properties": {
        "drafts": {
          "type": "array",
          "items": {
            "type": "object",
            "required": [
              "id",
              "reference",
              "session_id",
              "payload",
              "revision",
              "created_at",
              "updated_at",
              "expires_at"
            ],
            "properties": {
              "id": {
                "type": "string",
                "format": "uuid"
              },
              "reference": {
                "type": "string",
                "pattern": "^draft-[1-9][0-9]{0,18}$",
                "description": "Durable readable user-scoped draft reference safe for product URLs."
              },
              "session_id": {
                "type": [
                  "string",
                  "null"
                ],
                "format": "uuid"
              },
              "payload": {
                "type": "object",
                "additionalProperties": false,
                "required": [
                  "prompt",
                  "models",
                  "attachments",
                  "settings"
                ],
                "properties": {
                  "keyId": {
                    "type": [
                      "string",
                      "null"
                    ],
                    "format": "uuid",
                    "description": "Selected API key in this workspace. Retained after revocation for explicit recovery; never grants invocation authority. Omitted on legacy drafts."
                  },
                  "sessionId": {
                    "oneOf": [
                      {
                        "type": "string",
                        "format": "uuid",
                        "description": "Optional saved conversation belonging to this owner and workspace."
                      },
                      {
                        "type": "null"
                      }
                    ]
                  },
                  "prompt": {
                    "type": "string",
                    "maxLength": 12000
                  },
                  "models": {
                    "type": "array",
                    "maxItems": 4,
                    "uniqueItems": true,
                    "items": {
                      "type": "string",
                      "minLength": 1,
                      "description": "Nonblank and at most 512 UTF-8 bytes; saving a draft does not invoke or grant access to this model."
                    }
                  },
                  "attachments": {
                    "type": "array",
                    "maxItems": 4,
                    "items": {
                      "type": "object",
                      "additionalProperties": false,
                      "required": [
                        "name",
                        "type",
                        "content"
                      ],
                      "properties": {
                        "name": {
                          "type": "string",
                          "minLength": 1,
                          "description": "At most 1024 UTF-8 bytes."
                        },
                        "type": {
                          "type": "string",
                          "enum": [
                            "image",
                            "text"
                          ]
                        },
                        "content": {
                          "type": "string",
                          "description": "At most 6291456 UTF-8 bytes; stored text, not a server-fetched URL."
                        }
                      }
                    }
                  },
                  "settings": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": [
                      "systemPrompt",
                      "maxTokens",
                      "temperature",
                      "logPayloads"
                    ],
                    "properties": {
                      "systemPrompt": {
                        "type": "string",
                        "maxLength": 12000
                      },
                      "maxTokens": {
                        "type": [
                          "integer",
                          "null"
                        ],
                        "minimum": 1,
                        "maximum": 9007199254740991
                      },
                      "temperature": {
                        "type": "number",
                        "minimum": 0,
                        "maximum": 2
                      },
                      "logPayloads": {
                        "type": "boolean"
                      }
                    }
                  }
                }
              },
              "revision": {
                "type": "integer",
                "format": "int64",
                "minimum": 1
              },
              "created_at": {
                "type": "string",
                "format": "date-time"
              },
              "updated_at": {
                "type": "string",
                "format": "date-time"
              },
              "expires_at": {
                "type": "string",
                "format": "date-time"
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

Missing or invalid authentication.

### HTTP 403

Insufficient permission or workspace scope.

### HTTP 500

Internal storage failure.

### HTTP 503

Storage unavailable.

## Behavior and supported scope

Returns all non-expired unsent composer drafts scoped to the authenticated owner and workspace, ordered most-recently-updated first. Read authorization and workspace scope are required. Viewing or recovering drafts never charges the workspace.

**Supported scope:** implemented
