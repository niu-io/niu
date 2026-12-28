//! Native Messages text operation. No conversion to an upstream Chat request.
use super::common::*;
use crate::guardrails::input::Protocol;
use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, HeaderValue},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::{sync::atomic::Ordering, time::Duration};

/// ```openapi
/// {
///   "path": "/v1/messages",
///   "method": "post",
///   "operation": {
///     "operationId": "createMessage",
///     "x-niu-implementation": "implemented",
///     "x-niu-status": "Native Anthropic Messages with streaming, client tools, Extended Thinking, cache_control, image/PDF blocks, and anthropic-beta forwarding.",
///     "summary": "Create a native Message, optionally streamed",
///     "description": "**Route and version**\n\nRequires `supports_messages` on an OpenRouter or Anthropic route. Accepts `Authorization: Bearer`, `x-niu-api-key`, or Anthropic's native `x-api-key` header (for drop-in Anthropic SDK and Claude Code `ANTHROPIC_API_KEY` compatibility). A single dated `anthropic-version` is forwarded unchanged. Omission defaults to `2023-06-01`. The Provider determines which versions it supports.\n\n**Example anthropic-beta tokens**\n\n- `prompt-caching-2024-07-31`\n- `token-efficient-tools-2025-02-19`\n- `interleaved-thinking-2025-05-14`\n- `fine-grained-tool-streaming-2025-05-14`\n- `output-128k-2025-02-19`\n- `pdfs-2024-09-25`\n- `extended-cache-ttl-2025-04-11`\n\nThe gateway strips the host marker `claude-code-20250219`. It rejects computer-use-* tokens with HTTP 501 and forwards other valid tokens once each.\n\n**Request content**\n\n- Extended Thinking accepts enabled, disabled and adaptive thinking, plus `output_config.effort`. History can include thinking and redacted_thinking blocks.\n- Sampling and metadata support `top_k` and `metadata.user_id`.\n- Client function tools support auto, any, none and tool choices. `tool_result.content` accepts a string or bounded array. Tools and tool blocks accept `cache_control`.\n- The request body limit is 32 MiB including image and document blocks. Images require a route declaring image input.\n\n**Streaming**\n\nEach event is limited to 16 MiB and the buffered stream to 32 MiB. The gateway validates cumulative usage before completion.",
///     "security": [
///       {
///         "bearerAuth": []
///       },
///       {
///         "niuApiKeyAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "anthropic-version",
///         "in": "header",
///         "schema": {
///           "type": "string",
///           "format": "date",
///           "default": "2023-06-01",
///           "examples": ["2023-06-01", "2026-10-21"]
///         }
///       },
///       {
///         "name": "anthropic-beta",
///         "in": "header",
///         "required": false,
///         "description": "Comma-separated Anthropic beta flags. The Claude Code host marker is stripped and computer-use-* flags return 501.",
///         "schema": {
///           "type": "string"
///         }
///       },
///       {
///         "name": "x-niu-evaluation",
///         "in": "header",
///         "required": false,
///         "description": "Opt-in evaluation-slug@revision/sample binding. Requires current evaluations:read delegation and the pinned protocol-bound effective request hash. A mismatch is rejected before dispatch. Not forwarded upstream. This is not idempotency or authority for a paid evaluation budget; discover admitted attempts after an uncertain response before considering replay. Untagged requests do not establish verified sample equivalence.",
///         "schema": {
///           "type": "string",
///           "maxLength": 200,
///           "pattern": "^[a-z0-9]+(-[a-z0-9]+)*@[1-9][0-9]*/[A-Za-z0-9_.-]+$"
///         }
///       },
///       {
///         "name": "x-niu-routing-context",
///         "in": "header",
///         "required": false,
///         "description": "Optional bounded JSON task context for an explicitly selected semantic Auto policy, for example {\"task\":\"coding\",\"stage\":\"implementation\"}. task and stage are lowercase tokens of at most 64 characters. Unknown fields, repeated headers and malformed values are rejected before selection. The value is not forwarded upstream; a configured decider receives only the validated context and declared path metadata, never conversation content. Present but invalid context is rejected even when the selected policy is not Auto.",
///         "schema": {
///           "type": "string",
///           "maxLength": 512
///         }
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "additionalProperties": false,
///             "required": [
///               "model",
///               "max_tokens",
///               "messages"
///             ],
///             "properties": {
///               "model": {
///                 "type": "string",
///                 "minLength": 1,
///                 "maxLength": 200
///               },
///               "max_tokens": {
///                 "type": "integer",
///                 "minimum": 1,
///                 "maximum": 1000000
///               },
///               "system": {
///                 "oneOf": [
///                   {
///                     "type": "string"
///                   },
///                   {
///                     "type": "array",
///                     "minItems": 1,
///                     "maxItems": 128,
///                     "items": {
///                       "type": "object",
///                       "additionalProperties": false,
///                       "required": [
///                         "type",
///                         "text"
///                       ],
///                       "properties": {
///                         "type": {
///                           "type": "string",
///                           "enum": [
///                             "text"
///                           ]
///                         },
///                         "text": {
///                           "type": "string"
///                         },
///                         "cache_control": {
///                           "type": "object",
///                           "additionalProperties": false,
///                           "required": [
///                             "type"
///                           ],
///                           "properties": {
///                             "type": {
///                               "type": "string",
///                               "enum": [
///                                 "ephemeral"
///                               ]
///                             },
///                             "ttl": {
///                               "type": "string",
///                               "enum": [
///                                 "5m",
///                                 "1h"
///                               ]
///                             }
///                           }
///                         }
///                       }
///                     }
///                   }
///                 ]
///               },
///               "stream": {
///                 "type": "boolean",
///                 "default": false
///               },
///               "temperature": {
///                 "type": "number",
///                 "minimum": 0,
///                 "maximum": 1
///               },
///               "top_p": {
///                 "type": "number",
///                 "minimum": 0,
///                 "maximum": 1
///               },
///               "top_k": {
///                 "type": "integer",
///                 "minimum": 0,
///                 "maximum": 10000
///               },
///               "thinking": {
///                 "oneOf": [
///                   {
///                     "type": "object",
///                     "additionalProperties": false,
///                     "required": [
///                       "type"
///                     ],
///                     "properties": {
///                       "type": {
///                         "type": "string",
///                         "enum": [
///                           "disabled",
///                           "adaptive"
///                         ]
///                       }
///                     }
///                   },
///                   {
///                     "type": "object",
///                     "additionalProperties": false,
///                     "required": [
///                       "type",
///                       "budget_tokens"
///                     ],
///                     "properties": {
///                       "type": {
///                         "type": "string",
///                         "const": "enabled"
///                       },
///                       "budget_tokens": {
///                         "type": "integer",
///                         "minimum": 1024,
///                         "maximum": 1000000
///                       }
///                     }
///                   }
///                 ]
///               },
///               "output_config": {
///                 "type": "object",
///                 "additionalProperties": true,
///                 "properties": {
///                   "effort": {
///                     "type": "string",
///                     "minLength": 1,
///                     "pattern": "\\S"
///                   }
///                 }
///               },
///               "metadata": {
///                 "type": "object",
///                 "additionalProperties": false,
///                 "properties": {
///                   "user_id": {
///                     "type": "string",
///                     "maxLength": 512
///                   }
///                 }
///               },
///               "stop_sequences": {
///                 "type": "array",
///                 "maxItems": 4,
///                 "items": {
///                   "type": "string",
///                   "minLength": 1,
///                   "maxLength": 512
///                 }
///               },
///               "messages": {
///                 "type": "array",
///                 "minItems": 1,
///                 "maxItems": 1024,
///                 "items": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": [
///                     "role",
///                     "content"
///                   ],
///                   "properties": {
///                     "role": {
///                       "type": "string",
///                       "enum": [
///                         "user",
///                         "assistant"
///                       ]
///                     },
///                     "content": {
///                       "oneOf": [
///                         {
///                           "type": "string"
///                         },
///                         {
///                           "type": "array",
///                           "minItems": 1,
///                           "maxItems": 128,
///                           "items": {
///                             "oneOf": [
///                               {
///                                 "type": "object",
///                                 "additionalProperties": false,
///                                 "required": [
///                                   "type",
///                                   "text"
///                                 ],
///                                 "properties": {
///                                   "type": {
///                                     "type": "string",
///                                     "enum": [
///                                       "text"
///                                     ]
///                                   },
///                                   "text": {
///                                     "type": "string"
///                                   },
///                                   "cache_control": {
///                                     "type": "object",
///                                     "additionalProperties": false,
///                                     "required": [
///                                       "type"
///                                     ],
///                                     "properties": {
///                                       "type": {
///                                         "type": "string",
///                                         "enum": [
///                                           "ephemeral"
///                                         ]
///                                       },
///                                       "ttl": {
///                                         "type": "string",
///                                         "enum": [
///                                           "5m",
///                                           "1h"
///                                         ]
///                                       }
///                                     }
///                                   }
///                                 }
///                               },
///                               {
///                                 "type": "object",
///                                 "additionalProperties": false,
///                                 "required": [
///                                   "type",
///                                   "id",
///                                   "name",
///                                   "input"
///                                 ],
///                                 "properties": {
///                                   "type": {
///                                     "const": "tool_use"
///                                   },
///                                   "id": {
///                                     "type": "string",
///                                     "minLength": 1,
///                                     "maxLength": 200
///                                   },
///                                   "name": {
///                                     "type": "string",
///                                     "minLength": 1,
///                                     "maxLength": 64,
///                                     "pattern": "^[A-Za-z0-9_-]+$"
///                                   },
///                                   "input": {
///                                     "type": "object"
///                                   },
///                                   "cache_control": {
///                                     "type": "object"
///                                   }
///                                 }
///                               },
///                               {
///                                 "type": "object",
///                                 "additionalProperties": false,
///                                 "required": [
///                                   "type",
///                                   "tool_use_id"
///                                 ],
///                                 "properties": {
///                                   "type": {
///                                     "const": "tool_result"
///                                   },
///                                   "tool_use_id": {
///                                     "type": "string",
///                                     "minLength": 1,
///                                     "maxLength": 200
///                                   },
///                                   "content": {
///                                     "oneOf": [
///                                       {
///                                         "type": "string"
///                                       },
///                                       {
///                                         "type": "array",
///                                         "items": {
///                                           "type": "object"
///                                         }
///                                       }
///                                     ]
///                                   },
///                                   "is_error": {
///                                     "type": "boolean"
///                                   },
///                                   "cache_control": {
///                                     "type": "object"
///                                   }
///                                 }
///                               },
///                               {
///                                 "type": "object",
///                                 "required": [
///                                   "type"
///                                 ],
///                                 "properties": {
///                                   "type": {
///                                     "type": "string",
///                                     "enum": [
///                                       "image",
///                                       "document",
///                                       "thinking",
///                                       "redacted_thinking"
///                                     ]
///                                   }
///                                 },
///                                 "additionalProperties": true
///                               }
///                             ]
///                           }
///                         }
///                       ]
///                     }
///                   }
///                 }
///               },
///               "tools": {
///                 "type": "array",
///                 "minItems": 1,
///                 "maxItems": 64,
///                 "items": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": [
///                     "name",
///                     "input_schema"
///                   ],
///                   "properties": {
///                     "name": {
///                       "type": "string",
///                       "minLength": 1,
///                       "maxLength": 64,
///                       "pattern": "^[A-Za-z0-9_-]+$"
///                     },
///                     "description": {
///                       "type": "string"
///                     },
///                     "input_schema": {
///                       "type": "object",
///                       "required": [
///                         "type"
///                       ],
///                       "properties": {
///                         "type": {
///                           "const": "object"
///                         }
///                       },
///                       "additionalProperties": true
///                     },
///                     "cache_control": {
///                       "type": "object"
///                     }
///                   }
///                 }
///               },
///               "tool_choice": {
///                 "type": "object",
///                 "additionalProperties": false,
///                 "required": [
///                   "type"
///                 ],
///                 "properties": {
///                   "type": {
///                     "enum": [
///                       "auto",
///                       "any",
///                       "none",
///                       "tool"
///                     ]
///                   },
///                   "name": {
///                     "type": "string",
///                     "minLength": 1,
///                     "maxLength": 64,
///                     "pattern": "^[A-Za-z0-9_-]+$"
///                   },
///                   "disable_parallel_tool_use": {
///                     "type": "boolean"
///                   }
///                 }
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Native sanitized Message or opted-in text SSE. Tool turns may require a client continuation. Inspect usage and billing diagnostics separately.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "id",
///                 "type",
///                 "role",
///                 "model",
///                 "content",
///                 "stop_reason",
///                 "stop_sequence",
///                 "usage"
///               ],
///               "properties": {
///                 "id": {
///                   "type": "string"
///                 },
///                 "type": {
///                   "type": "string",
///                   "enum": [
///                     "message"
///                   ]
///                 },
///                 "role": {
///                   "type": "string",
///                   "enum": [
///                     "assistant"
///                   ]
///                 },
///                 "model": {
///                   "type": "string"
///                 },
///                 "content": {
///                   "type": "array",
///                   "minItems": 1,
///                   "maxItems": 128,
///                   "items": {
///                     "oneOf": [
///                       {
///                         "type": "object",
///                         "additionalProperties": false,
///                         "required": [
///                           "type",
///                           "text"
///                         ],
///                         "properties": {
///                           "type": {
///                             "type": "string",
///                             "enum": [
///                               "text"
///                             ]
///                           },
///                           "text": {
///                             "type": "string"
///                           }
///                         }
///                       },
///                       {
///                         "type": "object",
///                         "additionalProperties": false,
///                         "required": [
///                           "type",
///                           "id",
///                           "name",
///                           "input"
///                         ],
///                         "properties": {
///                           "type": {
///                             "const": "tool_use"
///                           },
///                           "id": {
///                             "type": "string",
///                             "minLength": 1,
///                             "maxLength": 200
///                           },
///                           "name": {
///                             "type": "string",
///                             "minLength": 1,
///                             "maxLength": 64,
///                             "pattern": "^[A-Za-z0-9_-]+$"
///                           },
///                           "input": {
///                             "type": "object"
///                           }
///                         }
///                       }
///                     ]
///                   }
///                 },
///                 "stop_reason": {
///                   "type": "string",
///                   "enum": [
///                     "end_turn",
///                     "max_tokens",
///                     "stop_sequence",
///                     "tool_use"
///                   ]
///                 },
///                 "stop_sequence": {
///                   "type": [
///                     "string",
///                     "null"
///                   ]
///                 },
///                 "usage": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": [
///                     "input_tokens",
///                     "output_tokens",
///                     "cache_creation_input_tokens",
///                     "cache_read_input_tokens"
///                   ],
///                   "properties": {
///                     "input_tokens": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 0
///                     },
///                     "output_tokens": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 0
///                     },
///                     "cache_creation_input_tokens": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 0
///                     },
///                     "cache_read_input_tokens": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 0
///                     }
///                   }
///                 }
///               }
///             }
///           },
///           "text/event-stream": {
///             "schema": {
///               "type": "string",
///               "description": "Native message_start, text content block events, cumulative message_delta and message_stop. Sanitized error events terminate failed streams."
///             }
///           }
///         },
///         "headers": {
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid or unsupported input.",
///         "headers": {
///           "x-niu-error-code": {
///             "description": "Niu-specific machine-readable reason, such as key_spending_limit_exceeded or budget_exceeded. Native error.type remains the native category. Shared middleware errors may omit this header.",
///             "schema": {
///               "type": "string"
///             }
///           },
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Invalid Niu key.",
///         "headers": {
///           "x-niu-error-code": {
///             "description": "Niu-specific machine-readable reason, such as key_spending_limit_exceeded or budget_exceeded. Native error.type remains the native category. Shared middleware errors may omit this header.",
///             "schema": {
///               "type": "string"
///             }
///           },
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Input or output policy denial.",
///         "headers": {
///           "x-niu-error-code": {
///             "description": "Niu-specific machine-readable reason, such as key_spending_limit_exceeded or budget_exceeded. Native error.type remains the native category. Shared middleware errors may omit this header.",
///             "schema": {
///               "type": "string"
///             }
///           },
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "404": {
///         "description": "Model unavailable or outside key grants.",
///         "headers": {
///           "x-niu-error-code": {
///             "description": "Niu-specific machine-readable reason, such as key_spending_limit_exceeded or budget_exceeded. Native error.type remains the native category. Shared middleware errors may omit this header.",
///             "schema": {
///               "type": "string"
///             }
///           },
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "402": {
///         "description": "Insufficient spending capacity.",
///         "headers": {
///           "x-niu-error-code": {
///             "description": "Niu-specific machine-readable reason, such as key_spending_limit_exceeded or budget_exceeded. Native error.type remains the native category. Shared middleware errors may omit this header.",
///             "schema": {
///               "type": "string"
///             }
///           },
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "422": {
///         "description": "Bound pricing requires unsupported token usage categories. No upstream dispatch or balance reservation is committed.",
///         "headers": {
///           "x-niu-error-code": {
///             "schema": {
///               "type": "string",
///               "enum": [
///                 "unsupported_token_pricing"
///               ]
///             }
///           },
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "429": {
///         "description": "Key rate, concurrency or token limit.",
///         "headers": {
///           "x-niu-error-code": {
///             "description": "Niu-specific machine-readable reason, such as key_spending_limit_exceeded or budget_exceeded. Native error.type remains the native category. Shared middleware errors may omit this header.",
///             "schema": {
///               "type": "string"
///             }
///           },
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "501": {
///         "description": "Unsupported streaming, version or capability.",
///         "headers": {
///           "x-niu-error-code": {
///             "description": "Niu-specific machine-readable reason, such as key_spending_limit_exceeded or budget_exceeded. Native error.type remains the native category. Shared middleware errors may omit this header.",
///             "schema": {
///               "type": "string"
///             }
///           },
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "502": {
///         "description": "Upstream failure or invalid response; execution may be uncertain.",
///         "headers": {
///           "x-niu-error-code": {
///             "description": "Niu-specific machine-readable reason, such as key_spending_limit_exceeded or budget_exceeded. Native error.type remains the native category. Shared middleware errors may omit this header.",
///             "schema": {
///               "type": "string"
///             }
///           },
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Service unavailable.",
///         "headers": {
///           "x-niu-error-code": {
///             "description": "Niu-specific machine-readable reason, such as key_spending_limit_exceeded or budget_exceeded. Native error.type remains the native category. Shared middleware errors may omit this header.",
///             "schema": {
///               "type": "string"
///             }
///           },
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched. Use this reference with GET /v1/generations/{id}; it is distinct from an upstream response ID. May be absent on early rejection.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution. Distinct from the attempt UUID; may be absent before dispatch.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
async fn anthropic_error_response(response: Response) -> Response {
    if response.status().is_success() {
        return response;
    }
    // Use the native error envelope without forwarding arbitrary upstream errors.
    let (mut parts, body) = response.into_parts();
    parts.headers.remove(axum::http::header::CONTENT_LENGTH);
    parts.headers.insert(
        axum::http::header::CONTENT_TYPE,
        axum::http::HeaderValue::from_static("application/json"),
    );
    let bytes = axum::body::to_bytes(body, 16 * 1024)
        .await
        .unwrap_or_default();
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let message = value
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or("Messages request failed");
    let kind = match parts.status.as_u16() {
        400 | 402 | 413 | 422 | 501 => "invalid_request_error",
        401 => "authentication_error",
        403 => "permission_error",
        404 => "not_found_error",
        429 => "rate_limit_error",
        503 => "overloaded_error",
        _ => "api_error",
    };
    Response::from_parts(
        parts,
        axum::body::Body::from(
            json!({"type":"error","error":{"type":kind,"message":message}}).to_string(),
        ),
    )
}

pub(in crate::web) async fn messages(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let result = match input {
        Ok(Json(body)) => execute(&state, &headers, body).await,
        Err(rejection) if rejection.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE => {
            Err(ApiError::request_too_large())
        }
        Err(_) => Err(ApiError::invalid_request(
            "Expected a bounded Messages JSON request",
        )),
    };
    let response = result.unwrap_or_else(IntoResponse::into_response);
    anthropic_error_response(response).await
}

/// ```openapi
/// {
///   "path": "/v1/messages/count_tokens",
///   "method": "post",
///   "operation": {
///     "operationId": "countMessageTokens",
///     "summary": "Count input tokens for an Anthropic Messages payload",
///     "description": "Requires a workspace API key authorized for the messages protocol and target model. Accepts Authorization Bearer, x-api-key, or X-Niu-API-Key headers. Proxies to native Anthropic /v1/messages/count_tokens when supported by the upstream route, or returns a bounded local token estimate for OpenAI-compatible routes.",
///     "security": [
///       {
///         "bearerAuth": []
///       },
///       {
///         "niuApiKeyAuth": []
///       }
///     ],
///     "parameters": [
///       {
///         "name": "anthropic-version",
///         "in": "header",
///         "description": "One API version date, forwarded for native token counts.",
///         "schema": { "type": "string", "format": "date", "default": "2023-06-01" }
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "type": "object",
///             "required": [
///               "model",
///               "messages"
///             ],
///             "properties": {
///               "model": {
///                 "type": "string"
///               },
///               "messages": {
///                 "type": "array"
///               },
///               "system": {
///                 "description": "Optional system prompt string or Anthropic content block array."
///               },
///               "tools": {
///                 "type": "array"
///               }
///             }
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Input token count for the request payload.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "input_tokens"
///               ],
///               "properties": {
///                 "input_tokens": {
///                   "type": "integer",
///                   "minimum": 0
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid count_tokens request."
///       },
///       "401": {
///         "description": "Missing or invalid workspace API key."
///       },
///       "403": {
///         "description": "Key is not allowed to invoke this protocol or model."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(in crate::web) async fn count_tokens(
    State(state): State<AppState>,
    headers: HeaderMap,
    input: Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let result = match input {
        Ok(Json(body)) => execute_count_tokens(&state, &headers, body).await,
        Err(rejection) if rejection.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE => {
            Err(ApiError::request_too_large())
        }
        Err(_) => Err(ApiError::invalid_request(
            "Expected a bounded Messages count_tokens JSON request",
        )),
    };
    let response = result.unwrap_or_else(IntoResponse::into_response);
    anthropic_error_response(response).await
}

/// Keep the caller's wire version on every native dispatch. Never send
/// a comma-joined value or silently downgrade a newer SDK.
fn messages_version(headers: &HeaderMap) -> Result<&str, ApiError> {
    let mut values = headers.get_all("anthropic-version").iter();
    let Some(value) = values.next() else {
        return Ok("2023-06-01");
    };
    let invalid = || ApiError::invalid_request("Expected one anthropic-version date (YYYY-MM-DD)");
    let date = value.to_str().map_err(|_| invalid())?;
    if values.next().is_some()
        || date.len() != 10
        || !date.bytes().enumerate().all(|(i, byte)| match i {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
        || crate::vendors::onboarding::parse_iso_utc_date_to_epoch(date).is_none()
    {
        return Err(invalid());
    }
    Ok(date)
}

async fn execute_count_tokens(
    state: &AppState,
    headers: &HeaderMap,
    mut body: Value,
) -> Result<Response, ApiError> {
    let _in_flight = state.track_inference();
    let principal = state
        .authorize_invocation_headers(headers, "messages")
        .await?;
    let version = messages_version(headers)?;
    let (forward_betas, _) = parse_anthropic_betas(headers)?;
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::invalid_request("The request body must be a JSON object"))?;
    let mut public_model = object
        .get("model")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty() && v.len() <= 200 && !v.chars().any(char::is_control))
        .ok_or_else(|| ApiError::invalid_request("A model is required"))?
        .to_owned();
    if object
        .get("messages")
        .and_then(Value::as_array)
        .is_none_or(|m| m.is_empty() || m.len() > 8192)
    {
        return Err(ApiError::invalid_request(
            "messages must be a non-empty array",
        ));
    }
    if crate::inference_schema::json_serialized_len_within(&body, MAX_MESSAGES_BODY_BYTES).is_err()
    {
        return Err(ApiError::request_too_large());
    }
    if !public_model.starts_with("pool/") && !principal.allows_model(&public_model) {
        return Err(ApiError::not_found());
    }
    let requirements = crate::routing_traits::extract(Protocol::Messages, &body)
        .requirements(Some(principal.scope().project_id), Protocol::Messages);
    let _selection = crate::web::workspace_pools::select_for_request(
        state,
        &principal,
        &mut public_model,
        &mut body,
        Protocol::Messages,
        &requirements,
        headers,
    )
    .await?;
    let resolved = crate::vendors::resolve_scoped_model(
        state,
        principal.scope().organization_id,
        &public_model,
        Protocol::Messages,
        None,
    )
    .await?;
    let model = &resolved.model;
    if model.provider == "anthropic"
        && model.supports_messages
        && let Some(base) = model.endpoint_base()
    {
        let endpoint = format!("{}/messages/count_tokens", base.trim_end_matches('/'));
        let timeout = Duration::from_secs(state.config.server.request_timeout_seconds);
        let client = crate::upstream::configured_client_for_endpoint(state, &endpoint, timeout)
            .await
            .map_err(ApiError::from_endpoint)?;
        let mut upstream_body = body.clone();
        if let Some(obj) = upstream_body.as_object_mut() {
            obj.insert("model".into(), json!(model.upstream_model));
            strip_server_control_fields(obj);
        }
        let mut req = client
            .post(endpoint)
            .timeout(timeout)
            .header("anthropic-version", version)
            .header("accept", "application/json")
            .header("x-api-key", &resolved.api_key);
        if let Some(betas) = forward_betas.as_deref() {
            req = req.header("anthropic-beta", betas);
        }
        let upstream = req
            .json(&upstream_body)
            .send()
            .await
            .map_err(|e| ApiError::upstream_transport(&e))?;
        let status = upstream.status();
        if status.is_success() {
            let value = provider_json(upstream)
                .await
                .map_err(|_| ApiError::upstream_invalid_response())?;
            if let Some(input_tokens) = value.get("input_tokens").and_then(Value::as_u64) {
                return Ok(Json(json!({ "input_tokens": input_tokens })).into_response());
            }
        } else if !matches!(
            status,
            reqwest::StatusCode::NOT_FOUND
                | reqwest::StatusCode::METHOD_NOT_ALLOWED
                | reqwest::StatusCode::NOT_IMPLEMENTED
        ) {
            return Err(provider_rejection(upstream).await);
        }
    }
    let estimated = estimate_local_input_tokens(&body);
    Ok(Json(json!({ "input_tokens": estimated })).into_response())
}

fn estimate_local_input_tokens(body: &Value) -> u64 {
    const MEDIA_TOKEN_ESTIMATE: u64 = 1024;
    fn walk(value: &Value, chars: &mut u64, media: &mut u64) {
        match value {
            Value::String(text) => {
                if text.starts_with("data:") && text.contains(";base64,") {
                    *media = media.saturating_add(1);
                } else {
                    *chars = chars.saturating_add(text.chars().count() as u64);
                }
            }
            Value::Array(items) => {
                for item in items {
                    walk(item, chars, media);
                }
            }
            Value::Object(map) => {
                let kind = map.get("type").and_then(Value::as_str);
                if matches!(kind, Some("image" | "document")) {
                    if let Some(source) = map.get("source").and_then(Value::as_object)
                        && source.get("type").and_then(Value::as_str) == Some("text")
                        && let Some(text) = source.get("data").and_then(Value::as_str)
                    {
                        *chars = chars.saturating_add(text.chars().count() as u64);
                    } else {
                        *media = media.saturating_add(1);
                    }
                    return;
                }
                for (k, v) in map {
                    if k == "cache_control" || k == "signature" {
                        continue;
                    }
                    walk(v, chars, media);
                }
            }
            _ => {}
        }
    }
    let mut chars = 0u64;
    let mut media = 0u64;
    for field in ["system", "messages", "tools", "tool_choice"] {
        if let Some(value) = body.get(field) {
            walk(value, &mut chars, &mut media);
        }
    }
    let text_tokens = chars.saturating_add(3) / 4;
    text_tokens
        .saturating_add(media.saturating_mul(MEDIA_TOKEN_ESTIMATE))
        .max(1)
}

async fn execute(
    state: &AppState,
    headers: &HeaderMap,
    mut body: Value,
) -> Result<Response, ApiError> {
    let _in_flight = state.track_inference();
    let principal = state
        .authorize_invocation_headers(headers, "messages")
        .await?;
    messages_version(headers)?;
    let (forward_betas, interleaved_thinking) = parse_anthropic_betas(headers)?;
    let traits = crate::routing_traits::extract(Protocol::Messages, &body);
    crate::routing_traits::require_supported(Protocol::Messages, &traits)?;
    let _validated = validate(&body, interleaved_thinking)?;
    let mut public_model = body["model"]
        .as_str()
        .ok_or_else(|| ApiError::invalid_request("A model is required"))?
        .to_owned();
    if !public_model.starts_with("pool/") && !principal.allows_model(&public_model) {
        return Err(ApiError::not_found());
    }
    // Native streaming is an independent capability, including on Anthropic
    // routes. Filter pool candidates before applying their priority/weight.
    let requirements = traits.requirements(Some(principal.scope().project_id), Protocol::Messages);
    let mut selection = crate::web::workspace_pools::select_for_request(
        state,
        &principal,
        &mut public_model,
        &mut body,
        Protocol::Messages,
        &requirements,
        headers,
    )
    .await?;
    let fallbacks = selection
        .as_ref()
        .map(|sel| sel.fallback_candidates.clone())
        .unwrap_or_default();
    let (selected_final, result) = super::retry::execute_with_extra_and_fallbacks(
        state.clone(),
        principal,
        headers.clone(),
        body,
        public_model,
        Protocol::Messages,
        Some(requirements),
        true,
        super::retry::ProtocolExtra {
            messages_betas: forward_betas,
            messages_interleaved_thinking: interleaved_thinking,
            ..Default::default()
        },
        fallbacks,
    )
    .await;
    if let Some(mut selection) = selection.take() {
        selection.selected_model = selected_final;
        crate::web::workspace_pools::finish_selection(state, selection, result).await
    } else {
        result
    }
}

pub(super) async fn execute_messages_attempt(
    state: &AppState,
    principal: &niu_storage::Principal,
    request: super::retry::ProtocolAttempt<'_>,
) -> Result<(DispatchContext, Result<ProviderResponse, ApiError>), ApiError> {
    let super::retry::ProtocolAttempt {
        public_model,
        headers,
        mut body,
        stream: streaming,
        timeout,
        deadline,
        retry,
        resolved,
        prefetched_guardrails,
        extra,
    } = request;
    let version = messages_version(headers)?;
    let interleaved_thinking = extra.messages_interleaved_thinking;
    let forward_betas = extra.messages_betas.as_deref();
    let mut validated = validate(&body, interleaved_thinking)?;
    let model = &resolved.model;
    if !model.supports_messages
        || !matches!(
            model.provider.as_str(),
            "openrouter" | "anthropic" | "openai"
        )
    {
        return Err(ApiError::unsupported_message(
            "This route does not declare native Messages support",
        ));
    }
    if validated.tools_requested && !model.supports_messages_tools {
        return Err(ApiError::unsupported_message(
            "This route does not declare native Messages tools support",
        ));
    }
    if streaming && validated.tools_requested && !model.supports_messages_streaming_tools {
        return Err(ApiError::unsupported_message(
            "This route does not declare streaming Messages tools support",
        ));
    }
    if streaming && !model.supports_messages_streaming {
        return Err(ApiError::unsupported_message(
            "This route does not declare streaming Messages support",
        ));
    }
    if validated.has_image
        && !model.catalog.input_modalities.is_empty()
        && !model
            .catalog
            .input_modalities
            .iter()
            .any(|mode| mode == "image")
    {
        return Err(ApiError::unsupported_message(
            "This route does not declare image input support",
        ));
    }
    if validated.has_reasoning
        && !model.catalog.supported_parameters.is_empty()
        && !model
            .catalog
            .supported_parameters
            .iter()
            .any(|parameter| parameter == "reasoning" || parameter == "include_reasoning")
    {
        return Err(ApiError::unsupported_message(
            "This route does not declare reasoning support",
        ));
    }
    let snapshot = inspect_request_input_with_prefetched(
        state,
        principal,
        public_model,
        model,
        Protocol::Messages,
        &mut body,
        prefetched_guardrails,
    )
    .await?;
    if snapshot.input_outcome.as_deref() == Some("redacted") {
        validated = validate(&body, interleaved_thinking)?;
    }
    let bound = validated.bound;
    if let Some(price) = &model.pricing
        && (bound > model.effective_max_output_tokens()
            || validated.estimated_input_bound > price.max_input_tokens as usize)
    {
        return Err(ApiError::invalid_request(
            "Messages request exceeds the priced route's conservative input or output bound",
        ));
    }
    let client_timeout = Duration::from_secs(state.config.server.request_timeout_seconds);
    let endpoint = format!(
        "{}/messages",
        model
            .endpoint_base()
            .ok_or_else(ApiError::unavailable)?
            .trim_end_matches('/')
    );
    let client = if streaming {
        crate::upstream::configured_streaming_client_for_endpoint(state, &endpoint).await
    } else {
        crate::upstream::configured_client_for_endpoint(state, &endpoint, client_timeout).await
    }
    .map_err(ApiError::from_endpoint)?;
    let task_id = request_task_id(headers)?;
    let dispatch = begin_retry_attempt(
        state,
        principal,
        AttemptRequest {
            headers,
            route_generation: resolved.route_generation,
            managed_route: resolved.managed_route.as_ref(),
            personal_route: resolved.personal_route.as_ref(),
            public_model,
            model,
            completion_bound: Some(bound),
            task_id: task_id.as_deref(),
            snapshot,
            request_body: &body,
            protocol: Protocol::Messages,
        },
        retry,
    )
    .await?;
    let timeout = deadline
        .saturating_duration_since(std::time::Instant::now())
        .min(timeout);
    if let Some(obj) = body.as_object_mut() {
        obj.insert("model".into(), json!(model.upstream_model));
        strip_server_control_fields(obj);
    }
    let mut request = client
        .post(endpoint)
        .header("anthropic-version", version)
        .header(
            "accept",
            if streaming {
                "text/event-stream"
            } else {
                "application/json"
            },
        );
    if !streaming {
        request = request.timeout(timeout);
    }
    let request = if let Some(betas) = forward_betas {
        request.header("anthropic-beta", betas)
    } else {
        request
    };
    let request = if model.provider == "anthropic" {
        request.header("x-api-key", &resolved.api_key)
    } else {
        request.bearer_auth(&resolved.api_key)
    };
    let usage_attempt = state.usage.begin();
    let result = async {
        let response = request
            .json(&body)
            .send()
            .await
            .map_err(|e| ApiError::upstream_transport(&e))?;
        retain_openrouter_reference(
            state,
            dispatch.scope,
            dispatch.attempt,
            model,
            resolved.managed_route.is_some(),
            response.headers(),
        )
        .await;
        if !response.status().is_success() {
            return Err(provider_rejection(response).await);
        }
        if streaming {
            if response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.split(';').next())
                .is_none_or(|v| !v.trim().eq_ignore_ascii_case("text/event-stream"))
            {
                return Err(ApiError::upstream_invalid_response());
            }
            let mut response = Response::new(crate::streaming::tracked_messages_body(
                response.bytes_stream(),
                crate::streaming::StreamAttempt {
                    store: state.store.clone(),
                    gateway_writes: state.gateway_writes.clone(),
                    diagnostic_writes: state.diagnostic_writes.clone(),
                    scope: dispatch.scope,
                    id: dispatch.attempt,
                    priced: dispatch.priced,
                    usage: usage_attempt,
                    failures: state.failures.clone(),
                },
                public_model.to_owned(),
                dispatch.buffered_stream_output.clone(),
            ));
            response.headers_mut().insert(
                "content-type",
                HeaderValue::from_static("text/event-stream"),
            );
            response
                .headers_mut()
                .insert("cache-control", HeaderValue::from_static("no-store"));
            return Ok(ProviderResponse {
                response,
                completed: false,
                usage: None,
                token_categories: None,
                provider_model: None,
                finish_reasons: None,
            });
        }
        let value = provider_json(response)
            .await
            .map_err(|_| ApiError::upstream_invalid_response())?;
        let response = normalize(value, public_model)?;
        if let Some((prompt, completion)) = response.usage {
            usage_attempt.report(&json!({"prompt_tokens":prompt,"completion_tokens":completion}));
        }
        Ok(response)
    }
    .await;
    if result.is_err() {
        state.failures.fetch_add(1, Ordering::Relaxed);
    }
    Ok((dispatch, result))
}

const MAX_MESSAGES_BODY_BYTES: usize = 32 * 1024 * 1024;
const MAX_MESSAGES_PARTS: usize = 2048;
const MAX_MESSAGES_STOP_SEQUENCES: usize = 64;
const BOUNDED_MEDIA_TOKEN_ESTIMATE: usize = 1024;

struct ValidatedMessagesRequest {
    bound: i64,
    estimated_input_bound: usize,
    tools_requested: bool,
    has_image: bool,
    has_reasoning: bool,
}

fn parse_anthropic_betas(headers: &HeaderMap) -> Result<(Option<String>, bool), ApiError> {
    let mut forwarded = Vec::new();
    let mut interleaved_thinking = false;
    for header in headers.get_all("anthropic-beta") {
        let Ok(raw) = header.to_str() else {
            return Err(ApiError::unsupported_message(
                "Unsupported anthropic-beta header encoding",
            ));
        };
        for token in raw
            .split(',')
            .map(str::trim)
            .filter(|token| !token.is_empty())
        {
            if token.len() > 128
                || !token
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            {
                return Err(ApiError::invalid_request(
                    "Invalid anthropic-beta feature token",
                ));
            }
            if token == "claude-code-20250219" {
                continue;
            }
            if token.starts_with("computer-use-") {
                return Err(ApiError::unsupported_message(
                    "Unsupported hosted computer-use anthropic-beta feature requested",
                ));
            }
            if token.starts_with("interleaved-thinking-") {
                interleaved_thinking = true;
            }
            if !forwarded.iter().any(|existing| existing == token) {
                forwarded.push(token.to_owned());
            }
        }
    }
    let joined = (!forwarded.is_empty()).then(|| forwarded.join(","));
    Ok((joined, interleaved_thinking))
}

fn valid_document_block(part: &Value) -> bool {
    if part.get("type").and_then(Value::as_str) != Some("document") {
        return false;
    }
    let Some(source) = part.get("source").and_then(Value::as_object) else {
        return false;
    };
    match source.get("type").and_then(Value::as_str) {
        Some("base64") => {
            source
                .get("media_type")
                .and_then(Value::as_str)
                .is_some_and(|mime| !mime.is_empty())
                && source
                    .get("data")
                    .and_then(Value::as_str)
                    .is_some_and(|data| {
                        crate::native_messages_tools::valid_base64_payload(
                            data,
                            MAX_MESSAGES_BODY_BYTES,
                        )
                    })
        }
        Some("text") => source
            .get("data")
            .and_then(Value::as_str)
            .is_some_and(|data| !data.is_empty() && data.len() <= MAX_MESSAGES_BODY_BYTES),
        Some("url") => source
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(crate::native_messages_tools::valid_https_url),
        Some("content" | "file") => true,
        _ => false,
    }
}

fn estimate_messages_input_bound(body: &Value) -> usize {
    fn walk(value: &Value) -> usize {
        match value {
            Value::String(s) => {
                if s.starts_with("data:") && s.contains(";base64,") {
                    BOUNDED_MEDIA_TOKEN_ESTIMATE
                } else {
                    s.len()
                }
            }
            Value::Array(items) => items
                .iter()
                .fold(0usize, |acc, item| acc.saturating_add(walk(item))),
            Value::Object(map) => {
                let kind = map.get("type").and_then(Value::as_str);
                if matches!(kind, Some("image" | "document")) {
                    if let Some(source) = map.get("source").and_then(Value::as_object)
                        && source.get("type").and_then(Value::as_str) == Some("text")
                        && let Some(data) = source.get("data").and_then(Value::as_str)
                    {
                        return data.len();
                    }
                    return BOUNDED_MEDIA_TOKEN_ESTIMATE;
                }
                map.values()
                    .fold(0usize, |acc, v| acc.saturating_add(walk(v)))
            }
            _ => 0,
        }
    }
    let mut total = 0usize;
    for key in ["system", "messages", "tools", "tool_choice"] {
        if let Some(v) = body.get(key) {
            total = total.saturating_add(walk(v));
        }
    }
    total
}

fn validate(
    body: &Value,
    interleaved_thinking: bool,
) -> Result<ValidatedMessagesRequest, ApiError> {
    let invalid = || ApiError::invalid_request("Unsupported or invalid Messages request");
    let _object = body.as_object().ok_or_else(invalid)?;
    if body
        .get("stream")
        .is_some_and(|v| !v.is_null() && !v.is_boolean())
    {
        return Err(invalid());
    }
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty() && v.len() <= 200)
        .ok_or_else(invalid)?;
    if model.chars().any(char::is_control) {
        return Err(invalid());
    }
    let bound = body
        .get("max_tokens")
        .and_then(Value::as_i64)
        .filter(|v| (1..=1_000_000).contains(v))
        .ok_or_else(invalid)?;
    let mut has_reasoning = false;
    if let Some(thinking) = body.get("thinking").filter(|v| !v.is_null()) {
        let thinking_obj = thinking.as_object().ok_or_else(invalid)?;
        match thinking_obj.get("type").and_then(Value::as_str) {
            Some("disabled") => {}
            Some("adaptive") => {
                has_reasoning = true;
            }
            Some("enabled") => {
                let budget = thinking_obj
                    .get("budget_tokens")
                    .and_then(Value::as_i64)
                    .filter(|v| (1024..=1_000_000).contains(v))
                    .ok_or_else(invalid)?;
                if !interleaved_thinking && budget >= bound {
                    return Err(ApiError::invalid_request(
                        "thinking.budget_tokens must be less than max_tokens unless interleaved-thinking-2025-05-14 beta is enabled",
                    ));
                }
                has_reasoning = true;
            }
            Some(other) if !other.is_empty() => {
                has_reasoning = true;
            }
            _ => return Err(invalid()),
        }
    }
    if let Some(output_config) = body.get("output_config").filter(|v| !v.is_null()) {
        let config_obj = output_config.as_object().ok_or_else(invalid)?;
        if let Some(effort) = config_obj.get("effort").filter(|v| !v.is_null()) {
            if effort.as_str().is_none_or(|s| s.trim().is_empty()) {
                return Err(invalid());
            }
            has_reasoning = true;
        }
    }
    if body
        .get("top_k")
        .filter(|v| !v.is_null())
        .is_some_and(|v| v.as_i64().is_none_or(|k| !(0..=10_000).contains(&k)))
    {
        return Err(invalid());
    }
    if body
        .get("metadata")
        .filter(|v| !v.is_null())
        .is_some_and(|metadata| !metadata.is_object())
    {
        return Err(invalid());
    }
    fn text_part(p: &Value) -> bool {
        p.as_object().is_some() && p["type"] == "text" && p["text"].is_string()
    }
    fn system_valid(value: &Value) -> bool {
        value.is_string()
            || value.as_array().is_some_and(|parts| {
                !parts.is_empty()
                    && parts.len() <= MAX_MESSAGES_PARTS
                    && parts.iter().all(|part| part.is_object())
            })
    }
    let messages = body
        .get("messages")
        .and_then(Value::as_array)
        .filter(|m| !m.is_empty() && m.len() <= 8192)
        .ok_or_else(invalid)?;
    let mut has_media = false;
    let mut has_image = false;
    for m in messages {
        if !m.is_object() || !matches!(m["role"].as_str(), Some("user" | "assistant")) {
            return Err(invalid());
        }
        let role = m["role"].as_str().unwrap_or_default();
        if m["content"].is_string() {
            continue;
        }
        let Some(parts) = m["content"]
            .as_array()
            .filter(|p| !p.is_empty() && p.len() <= MAX_MESSAGES_PARTS)
        else {
            return Err(invalid());
        };
        for part in parts {
            let Some(part_obj) = part.as_object() else {
                return Err(invalid());
            };
            if text_part(part) {
                continue;
            }
            match part_obj.get("type").and_then(Value::as_str) {
                Some("image") => {
                    if !crate::native_messages_tools::valid_image_block(part) {
                        return Err(invalid());
                    }
                    has_media = true;
                    has_image = true;
                }
                Some("document") => {
                    if !valid_document_block(part) {
                        return Err(invalid());
                    }
                    has_media = true;
                }
                Some("thinking") => {
                    if !part_obj.get("thinking").is_some_and(Value::is_string) {
                        return Err(invalid());
                    }
                }
                Some("redacted_thinking") => {
                    if !part_obj.get("data").is_some_and(Value::is_string) {
                        return Err(invalid());
                    }
                }
                Some("tool_use") if role == "assistant" => {}
                Some("tool_result") if role == "user" => {
                    if let Some(nested) = part.get("content").and_then(Value::as_array) {
                        for item in nested {
                            match item.get("type").and_then(Value::as_str) {
                                Some("image") => {
                                    if !crate::native_messages_tools::valid_image_block(item) {
                                        return Err(invalid());
                                    }
                                    has_media = true;
                                    has_image = true;
                                }
                                Some("document") => {
                                    if !valid_document_block(item) {
                                        return Err(invalid());
                                    }
                                    has_media = true;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                // Pass through echoed/newer block types (e.g., compaction, server_tool_use).
                Some(other) if !other.is_empty() => {}
                _ => return Err(invalid()),
            }
        }
    }
    if body
        .get("system")
        .filter(|v| !v.is_null())
        .is_some_and(|v| !system_valid(v))
    {
        return Err(invalid());
    }
    for key in ["temperature", "top_p"] {
        if body.get(key).filter(|v| !v.is_null()).is_some_and(|v| {
            v.as_f64()
                .is_none_or(|v| !v.is_finite() || !(0.0..=1.0).contains(&v))
        }) {
            return Err(invalid());
        }
    }
    if body
        .get("stop_sequences")
        .filter(|v| !v.is_null())
        .is_some_and(|v| {
            v.as_array().is_none_or(|v| {
                v.len() > MAX_MESSAGES_STOP_SEQUENCES
                    || v.iter()
                        .any(|v| v.as_str().is_none_or(|v| v.is_empty() || v.len() > 4096))
            })
        })
    {
        return Err(invalid());
    }
    let Ok(serialized_len) =
        crate::inference_schema::json_serialized_len_within(body, MAX_MESSAGES_BODY_BYTES)
    else {
        return Err(ApiError::request_too_large());
    };
    let Ok(tools_requested) = crate::native_messages_tools::validate_tools(body) else {
        return Err(invalid());
    };
    let estimated_input_bound = if has_media {
        estimate_messages_input_bound(body)
    } else {
        serialized_len
    };
    Ok(ValidatedMessagesRequest {
        bound,
        estimated_input_bound,
        tools_requested,
        has_image,
        has_reasoning,
    })
}

fn normalize(mut value: Value, public_model: &str) -> Result<ProviderResponse, ApiError> {
    let invalid = ApiError::upstream_invalid_response;
    if value["type"] != "message"
        || value["role"] != "assistant"
        || value.get("error").is_some_and(|e| !e.is_null())
    {
        return Err(invalid());
    }
    let _id = value["id"]
        .as_str()
        .filter(|v| !v.is_empty() && v.len() <= 200 && !v.chars().any(char::is_control))
        .ok_or_else(invalid)?;
    let stop = value
        .get("stop_reason")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty() && v.len() <= 128 && !v.chars().any(char::is_control))
        .unwrap_or("end_turn")
        .to_owned();
    if !value.get("content").is_some_and(Value::is_array) {
        return Err(invalid());
    }
    let (usage, token_categories) = messages_usage(&value);
    let provider_model = provider_reported_model(&value);
    let finish = niu_storage::RequestChoiceFinish {
        index: 0,
        reason: crate::streaming::messages::map_messages_finish_reason(&stop),
    };
    if let Some(obj) = value.as_object_mut() {
        obj.insert("model".into(), json!(public_model));
    }
    crate::customer_response::sanitize(&mut value);
    Ok(ProviderResponse {
        finish_reasons: Some(vec![finish]),
        token_categories,
        provider_model,
        response: buffered_json_response(value),
        completed: true,
        usage,
    })
}

/// Both Messages passthrough and translated Chat requests require complete
/// input/output evidence. Cache reads and writes are additional input tokens.
pub(super) fn messages_usage(
    value: &Value,
) -> (
    Option<(u64, u64)>,
    Option<niu_storage::RequestTokenCategories>,
) {
    let token = |key: &str| {
        value["usage"][key]
            .as_u64()
            .filter(|v| *v <= 9_007_199_254_740_991)
    };
    let optional_token = |key: &str| match value["usage"].get(key) {
        None | Some(Value::Null) => Some(0),
        Some(v) => v.as_u64().filter(|n| *n <= 9_007_199_254_740_991),
    };
    let usage = (|| {
        Some((
            token("input_tokens")?
                .checked_add(optional_token("cache_creation_input_tokens")?)?
                .checked_add(optional_token("cache_read_input_tokens")?)?,
            token("output_tokens")?,
        ))
    })();
    let token_categories = usage.and_then(|_| {
        let cache_write = token("cache_creation_input_tokens").and_then(|v| i64::try_from(v).ok());
        let cache_read = token("cache_read_input_tokens").and_then(|v| i64::try_from(v).ok());
        if cache_write.is_none() && cache_read.is_none() {
            None
        } else {
            Some(niu_storage::RequestTokenCategories {
                cache_write_input_tokens: cache_write,
                cached_input_tokens: cache_read,
                reasoning_output_tokens: None,
            })
        }
    });
    (usage, token_categories)
}

#[cfg(test)]
mod wire_contract {
    use super::{HeaderMap, HeaderValue, messages_usage, messages_version};
    use serde_json::json;

    #[test]
    fn preserves_one_valid_version_including_the_sdk_default() {
        let mut headers = HeaderMap::new();
        assert!(matches!(messages_version(&headers), Ok("2023-06-01")));
        let name = "anthropic-version";
        for invalid in ["2025-02-29", "2026-10-21,2023-06-01", "2026-1-01"] {
            headers.insert(name, HeaderValue::from_static(invalid));
            assert!(messages_version(&headers).is_err());
        }
        headers.insert(name, HeaderValue::from_static("2026-10-21"));
        assert!(matches!(messages_version(&headers), Ok("2026-10-21")));
        headers.append(name, HeaderValue::from_static("2026-10-21"));
        assert!(messages_version(&headers).is_err());
    }

    #[test]
    fn missing_generation_evidence_does_not_turn_into_a_free_response() {
        let mut receipt = json!({"usage": {"input_tokens": 12, "cache_read_input_tokens": 26}});
        assert!(messages_usage(&receipt).0.is_none());
        receipt["usage"]["output_tokens"] = json!(0);
        assert_eq!(messages_usage(&receipt).0, Some((38, 0)));
        receipt["usage"]["input_tokens"] = json!(null);
        assert!(messages_usage(&receipt).0.is_none());
    }
}
