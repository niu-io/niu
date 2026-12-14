---
title: "Create or update one distinct personal unsent Chat draft"
description: "PUT /api/v1/workspaces/{workspace}/chats/drafts/{draft}"
---

<!-- Generated from the checked-in source. Do not edit this reference by hand. -->

`PUT /api/v1/workspaces/{workspace}/chats/drafts/{draft}`

Persists a non-empty unsent composer draft scoped to the authenticated owner and workspace. Distinct draft IDs allow concurrent windows to coexist without destructive overwrites. Rejects empty payloads and stale expected revisions with 400/409. Never invokes a model or charges the workspace.

Operation: `saveChatUnsentDraft`.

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
curl --fail-with-body -X PUT "$NIU_ORIGIN/api/v1/workspaces/{workspace}/chats/drafts/{draft}" \
  -H "Authorization: Bearer $NIU_BEARER_TOKEN" \
  -H 'Content-Type: application/json' \
  --data @request.json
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

### draft

Location: **path**. **Required.**

```json
{
  "type": "string",
  "format": "uuid"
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
    "expected_revision",
    "payload"
  ],
  "properties": {
    "expected_revision": {
      "type": "integer",
      "format": "int64",
      "description": "Use 0 to create a new distinct draft, or the exact last confirmed revision to update it."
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
    }
  }
}
```

## Responses

### HTTP 200

Saved unsent draft and current owner draft count.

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
        "draft",
        "draft_count"
      ],
      "properties": {
        "draft": {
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
        },
        "draft_count": {
          "type": "integer",
          "format": "int64",
          "minimum": 1
        }
      }
    }
  }
}
```

### HTTP 400

Invalid or empty draft payload.

### HTTP 401

Missing or invalid authentication.

### HTTP 403

Insufficient permission, workspace scope, or Origin validation failure.

### HTTP 409

Stale expected revision or duplicate draft ID on creation.

### HTTP 500

Internal storage failure.

### HTTP 503

Storage unavailable.

## Behavior and supported scope

Persists a non-empty unsent composer draft scoped to the authenticated owner and workspace. Distinct draft IDs allow concurrent windows to coexist without destructive overwrites. Rejects empty payloads and stale expected revisions with 400/409. Never invokes a model or charges the workspace.

**Supported scope:** implemented
