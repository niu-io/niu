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
///     "x-niu-status": "Native Anthropic Messages with streaming, client tools, Extended Thinking, cache_control, unpriced image/PDF blocks, and safe anthropic-beta forwarding. output_config.format remains unsupported.",
///     "summary": "Create a native Message, optionally streamed",
///     "description": "**Route and version**\n\nRequires `supports_messages` on an OpenRouter or Anthropic route. Accepts `Authorization: Bearer`, `x-niu-api-key`, or Anthropic's native `x-api-key` header (for drop-in Anthropic SDK and Claude Code `ANTHROPIC_API_KEY` compatibility). The supported version is `2023-06-01`, which is also the default when the version is omitted.\n\n**Accepted anthropic-beta tokens**\n\n- `prompt-caching-2024-07-31`\n- `token-efficient-tools-2025-02-19`\n- `interleaved-thinking-2025-05-14`\n- `fine-grained-tool-streaming-2025-05-14`\n- `output-128k-2025-02-19`\n- `pdfs-2024-09-25`\n- `extended-cache-ttl-2025-04-11`\n\nThe gateway strips the host marker `claude-code-20250219`. Unknown or hosted-tool betas return HTTP 501.\n\n**Request content**\n\n- Extended Thinking accepts enabled, disabled and adaptive thinking, plus `output_config.effort`. History can include thinking and redacted_thinking blocks.\n- Sampling and metadata support `top_k` and `metadata.user_id`.\n- Client function tools support auto, any, none and tool choices. `tool_result.content` accepts a string or bounded array. Tools and tool blocks accept `cache_control`.\n- Unpriced routes accept user image and document blocks with an 8 MiB body limit. Priced routes reject these blocks with HTTP 400 and retain a 1 MiB limit.\n\n**Streaming**\n\nEach event is limited to 256 KiB. The gateway validates cumulative usage before completion.",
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
///           "enum": [
///             "2023-06-01"
///           ]
///         }
///       },
///       {
///         "name": "anthropic-beta",
///         "in": "header",
///         "required": false,
///         "description": "Optional comma-separated safe Anthropic beta flags. Unknown or hosted-tool betas are rejected with 501.",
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
///                 "additionalProperties": false,
///                 "properties": {
///                   "effort": {
///                     "type": "string",
///                     "enum": [
///                       "low",
///                       "medium",
///                       "high",
///                       "max"
///                     ]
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

async fn execute(
    state: &AppState,
    headers: &HeaderMap,
    mut body: Value,
) -> Result<Response, ApiError> {
    let _in_flight = state.track_inference();
    let principal = state
        .authorize_invocation_headers(headers, "messages")
        .await?;
    if headers.get_all("anthropic-version").iter().count() > 1
        || headers
            .get("anthropic-version")
            .is_some_and(|v| v != "2023-06-01")
    {
        return Err(ApiError::unsupported_message(
            "Only Messages version 2023-06-01 is supported",
        ));
    }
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
    let selection = crate::web::workspace_pools::select_for_request(
        state,
        &principal,
        &mut public_model,
        &mut body,
        Protocol::Messages,
        &requirements,
        headers,
    )
    .await?;
    let result = super::retry::execute_with_extra(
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
    )
    .await;
    if let Some(selection) = selection {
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
        extra,
    } = request;
    let interleaved_thinking = extra.messages_interleaved_thinking;
    let forward_betas = extra.messages_betas.as_deref();
    let mut validated = validate(&body, interleaved_thinking)?;
    let model = &resolved.model;
    if !model.supports_messages || !matches!(model.provider.as_str(), "openrouter" | "anthropic") {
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
    let snapshot = inspect_request_input(
        state,
        principal,
        public_model,
        model,
        Protocol::Messages,
        &mut body,
    )
    .await?;
    if snapshot.input_outcome.as_deref() == Some("redacted") {
        validated = validate(&body, interleaved_thinking)?;
    }
    let bound = validated.bound;
    if let Some(price) = &model.pricing {
        if validated.has_media {
            return Err(ApiError::invalid_request(
                "Image and document inputs are not supported on priced Messages routes; choose an unpriced route or send text only",
            ));
        }
        if bound > price.max_output_tokens
            || validated.serialized_len > price.max_input_tokens as usize
        {
            return Err(ApiError::invalid_request(
                "Messages request exceeds the priced route's conservative input or output bound",
            ));
        }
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
    body["model"] = json!(model.upstream_model);
    let mut request = client
        .post(endpoint)
        .header("anthropic-version", "2023-06-01")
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
    let tool_definitions = validated.tool_definitions;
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
                crate::native_messages_tools::StreamTools::from_definitions(
                    tool_definitions,
                    &body,
                ),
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
        let response = normalize(value, public_model, &body, tool_definitions.as_deref())?;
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

struct ValidatedMessagesRequest {
    bound: i64,
    serialized_len: usize,
    tools_requested: bool,
    tool_definitions: Option<std::sync::Arc<crate::native_messages_tools::ToolDefinitions>>,
    has_media: bool,
    has_image: bool,
    has_reasoning: bool,
}

fn parse_anthropic_betas(headers: &HeaderMap) -> Result<(Option<String>, bool), ApiError> {
    const ALLOWED_BETAS: &[&str] = &[
        "prompt-caching-2024-07-31",
        "token-efficient-tools-2025-02-19",
        "interleaved-thinking-2025-05-14",
        "fine-grained-tool-streaming-2025-05-14",
        "output-128k-2025-02-19",
        "pdfs-2024-09-25",
        "extended-cache-ttl-2025-04-11",
    ];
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
            if token == "claude-code-20250219" {
                continue;
            }
            if !ALLOWED_BETAS.contains(&token) {
                return Err(ApiError::unsupported_message(
                    "Unsupported anthropic-beta feature requested",
                ));
            }
            if token == "interleaved-thinking-2025-05-14" {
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
    let Some(object) = part.as_object() else {
        return false;
    };
    if !object.keys().all(|key| {
        [
            "type",
            "source",
            "title",
            "context",
            "citations",
            "cache_control",
        ]
        .contains(&key.as_str())
    }) || part.get("type").and_then(Value::as_str) != Some("document")
        || part
            .get("cache_control")
            .is_some_and(|v| !crate::guardrails::input::valid_message_cache_control(v))
        || part
            .get("title")
            .is_some_and(|v| v.as_str().is_none_or(|s| s.len() > 512))
        || part
            .get("context")
            .is_some_and(|v| v.as_str().is_none_or(|s| s.len() > 8192))
        || part.get("citations").is_some_and(|c| {
            !c.as_object()
                .is_some_and(|o| o.len() == 1 && o.get("enabled").is_some_and(Value::is_boolean))
        })
    {
        return false;
    }
    let Some(source) = part.get("source").and_then(Value::as_object) else {
        return false;
    };
    match source.get("type").and_then(Value::as_str) {
        Some("base64") => {
            source
                .keys()
                .all(|key| ["type", "media_type", "data"].contains(&key.as_str()))
                && source.get("media_type").and_then(Value::as_str) == Some("application/pdf")
                && source
                    .get("data")
                    .and_then(Value::as_str)
                    .is_some_and(|data| {
                        crate::native_messages_tools::valid_base64_payload(data, 8 * 1024 * 1024)
                    })
        }
        Some("text") => {
            source
                .keys()
                .all(|key| ["type", "media_type", "data"].contains(&key.as_str()))
                && source.get("media_type").and_then(Value::as_str) == Some("text/plain")
                && source
                    .get("data")
                    .and_then(Value::as_str)
                    .is_some_and(|data| !data.is_empty() && data.len() <= 1_048_576)
        }
        Some("url") => {
            source
                .keys()
                .all(|key| ["type", "url"].contains(&key.as_str()))
                && source
                    .get("url")
                    .and_then(Value::as_str)
                    .is_some_and(crate::native_messages_tools::valid_https_url)
        }
        _ => false,
    }
}

fn validate(
    body: &Value,
    interleaved_thinking: bool,
) -> Result<ValidatedMessagesRequest, ApiError> {
    let invalid = || ApiError::invalid_request("Unsupported or invalid Messages request");
    let object = body.as_object().ok_or_else(invalid)?;
    if object.keys().any(|key| {
        ![
            "model",
            "max_tokens",
            "messages",
            "system",
            "stream",
            "temperature",
            "top_p",
            "top_k",
            "stop_sequences",
            "tools",
            "tool_choice",
            "thinking",
            "output_config",
            "metadata",
        ]
        .contains(&key.as_str())
    }) {
        return Err(invalid());
    }
    if body.get("stream").is_some_and(|v| !v.is_boolean()) {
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
    if let Some(thinking) = body.get("thinking") {
        let thinking_obj = thinking.as_object().ok_or_else(invalid)?;
        match thinking_obj.get("type").and_then(Value::as_str) {
            Some("disabled") => {
                if thinking_obj.len() != 1 {
                    return Err(invalid());
                }
            }
            Some("adaptive") => {
                if thinking_obj.len() != 1 {
                    return Err(invalid());
                }
                has_reasoning = true;
            }
            Some("enabled") => {
                if thinking_obj
                    .keys()
                    .any(|key| !["type", "budget_tokens"].contains(&key.as_str()))
                {
                    return Err(invalid());
                }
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
            _ => return Err(invalid()),
        }
    }
    if let Some(output_config) = body.get("output_config") {
        let config_obj = output_config.as_object().ok_or_else(invalid)?;
        if config_obj.keys().any(|key| key != "effort") {
            return Err(invalid());
        }
        if let Some(effort) = config_obj.get("effort") {
            if !matches!(effort.as_str(), Some("low" | "medium" | "high" | "max")) {
                return Err(invalid());
            }
            has_reasoning = true;
        }
    }
    if body
        .get("top_k")
        .is_some_and(|v| v.as_i64().is_none_or(|k| !(0..=10_000).contains(&k)))
    {
        return Err(invalid());
    }
    if body.get("metadata").is_some_and(|metadata| {
        metadata.as_object().is_none_or(|meta| {
            meta.keys().any(|k| k != "user_id")
                || meta
                    .get("user_id")
                    .is_some_and(|u| u.as_str().is_none_or(|s| s.len() > 512))
        })
    }) {
        return Err(invalid());
    }
    fn text_part(p: &Value) -> bool {
        p.as_object().is_some_and(|p| {
            p.keys()
                .all(|key| ["type", "text", "cache_control"].contains(&key.as_str()))
        }) && p
            .get("cache_control")
            .is_none_or(crate::guardrails::input::valid_message_cache_control)
            && p["type"] == "text"
            && p["text"].is_string()
    }
    fn thinking_history_part(p: &Value) -> bool {
        p.as_object().is_some_and(|obj| match p["type"].as_str() {
            Some("thinking") => {
                obj.keys()
                    .all(|key| ["type", "thinking", "signature"].contains(&key.as_str()))
                    && obj.get("thinking").is_some_and(Value::is_string)
                    && obj.get("signature").is_some_and(Value::is_string)
            }
            Some("redacted_thinking") => {
                obj.keys()
                    .all(|key| ["type", "data"].contains(&key.as_str()))
                    && obj.get("data").is_some_and(Value::is_string)
            }
            _ => false,
        })
    }
    fn text(value: &Value) -> bool {
        value.is_string()
            || value.as_array().is_some_and(|parts| {
                !parts.is_empty() && parts.len() <= 128 && parts.iter().all(text_part)
            })
    }
    let messages = body
        .get("messages")
        .and_then(Value::as_array)
        .filter(|m| !m.is_empty() && m.len() <= 1024)
        .ok_or_else(invalid)?;
    let mut has_media = false;
    let mut has_image = false;
    for m in messages {
        if !m.as_object().is_some_and(|obj| obj.len() == 2)
            || !matches!(m["role"].as_str(), Some("user" | "assistant"))
        {
            return Err(invalid());
        }
        let role = m["role"].as_str().unwrap_or_default();
        if m["content"].is_string() {
            continue;
        }
        let Some(parts) = m["content"]
            .as_array()
            .filter(|p| !p.is_empty() && p.len() <= 128)
        else {
            return Err(invalid());
        };
        for part in parts {
            if text_part(part) {
                continue;
            }
            match part["type"].as_str() {
                Some("image")
                    if role == "user" && crate::native_messages_tools::valid_image_block(part) =>
                {
                    has_media = true;
                    has_image = true;
                }
                Some("document") if role == "user" && valid_document_block(part) => {
                    has_media = true;
                }
                Some("thinking" | "redacted_thinking")
                    if role == "assistant" && thinking_history_part(part) => {}
                Some("tool_use") if role == "assistant" => {}
                Some("tool_result") if role == "user" => {
                    if let Some(nested) = part.get("content").and_then(Value::as_array) {
                        for item in nested {
                            if item.get("type").and_then(Value::as_str) == Some("image") {
                                if !crate::native_messages_tools::valid_image_block(item) {
                                    return Err(invalid());
                                }
                                has_media = true;
                                has_image = true;
                            }
                        }
                    }
                }
                _ => return Err(invalid()),
            }
        }
    }
    if body.get("system").is_some_and(|v| !text(v)) {
        return Err(invalid());
    }
    for key in ["temperature", "top_p"] {
        if body
            .get(key)
            .is_some_and(|v| v.as_f64().is_none_or(|v| !(0.0..=1.0).contains(&v)))
        {
            return Err(invalid());
        }
    }
    if body.get("stop_sequences").is_some_and(|v| {
        v.as_array().is_none_or(|v| {
            v.len() > 4
                || v.iter()
                    .any(|v| v.as_str().is_none_or(|v| v.is_empty() || v.len() > 512))
        })
    }) {
        return Err(invalid());
    }
    let max_bytes = if has_media {
        8 * 1024 * 1024
    } else {
        1_048_576
    };
    let Ok(serialized_len) = crate::inference_schema::json_serialized_len_within(body, max_bytes)
    else {
        return Err(invalid());
    };
    let Ok((tools_requested, tool_definitions)) =
        crate::native_messages_tools::validate_and_compile(body)
    else {
        return Err(invalid());
    };
    Ok(ValidatedMessagesRequest {
        bound,
        serialized_len,
        tools_requested,
        tool_definitions,
        has_media,
        has_image,
        has_reasoning,
    })
}

fn normalize(
    value: Value,
    public_model: &str,
    request: &Value,
    tool_definitions: Option<&crate::native_messages_tools::ToolDefinitions>,
) -> Result<ProviderResponse, ApiError> {
    let invalid = ApiError::upstream_invalid_response;
    if value["type"] != "message"
        || value["role"] != "assistant"
        || value.get("error").is_some_and(|e| !e.is_null())
    {
        return Err(invalid());
    }
    let id = value["id"]
        .as_str()
        .filter(|v| !v.is_empty() && v.len() <= 200 && !v.chars().any(char::is_control))
        .ok_or_else(invalid)?;
    let stop = value["stop_reason"]
        .as_str()
        .filter(|v| ["end_turn", "max_tokens", "stop_sequence", "tool_use"].contains(v))
        .ok_or_else(invalid)?;
    // OpenRouter emits citations: null on ordinary native text blocks. Accept
    // only absent/empty citations; project text explicitly so no nested metadata
    // can cross the customer boundary or bypass output inspection.
    let content = value["content"].as_array().and_then(|parts| {
        if parts.is_empty() || parts.len() > 128 {
            return None;
        }
        parts
            .iter()
            .map(|part| {
                if part["type"] == "tool_use" {
                    return crate::native_messages_tools::project(part, tool_definitions?);
                }
                let object = part.as_object()?;
                match part["type"].as_str()? {
                    "text" => {
                        if object
                            .keys()
                            .any(|key| !["type", "text", "citations"].contains(&key.as_str()))
                        {
                            return None;
                        }
                        let citations = match part.get("citations") {
                            None => Vec::new(),
                            Some(raw) => crate::streaming::messages::sanitize_citations(raw)?,
                        };
                        let mut out = json!({"type":"text", "text":part["text"].as_str()?});
                        if !citations.is_empty() {
                            out["citations"] = Value::Array(citations);
                        }
                        Some(out)
                    }
                    "thinking" => {
                        if object
                            .keys()
                            .any(|key| !["type", "thinking", "signature"].contains(&key.as_str()))
                        {
                            return None;
                        }
                        let thinking = part["thinking"].as_str()?;
                        let mut out = json!({"type":"thinking", "thinking":thinking});
                        match part.get("signature") {
                            None | Some(Value::Null) => {}
                            Some(Value::String(sig)) => {
                                out["signature"] = json!(sig);
                            }
                            Some(_) => return None,
                        }
                        Some(out)
                    }
                    "redacted_thinking" => {
                        if object
                            .keys()
                            .any(|key| !["type", "data"].contains(&key.as_str()))
                        {
                            return None;
                        }
                        Some(json!({"type":"redacted_thinking", "data":part["data"].as_str()?}))
                    }
                    _ => None,
                }
            })
            .collect::<Option<Vec<_>>>()
    });
    let valid = content.as_ref().is_some_and(|parts| {
        let mut ids = std::collections::BTreeSet::new();
        let calls: Vec<_> = parts.iter().filter(|p| p["type"] == "tool_use").collect();
        let unique = calls
            .iter()
            .all(|p| ids.insert(p["id"].as_str().unwrap_or_default()));
        let names = calls
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect::<Vec<_>>();
        unique
            && crate::native_messages_tools::valid_selection(&request["tool_choice"], stop, &names)
    });
    let token = |key: &str| {
        value["usage"][key]
            .as_u64()
            .filter(|v| *v <= 9_007_199_254_740_991)
    };
    let optional_token = |key: &str| match value["usage"].get(key) {
        None | Some(Value::Null) => Some(0),
        Some(v) => v.as_u64().filter(|n| *n <= 9_007_199_254_740_991),
    };
    // Native input_tokens excludes cache reads and writes. When Anthropic omits
    // cache_creation_input_tokens or cache_read_input_tokens on non-cached responses,
    // treat omitted/null cache fields as 0 while rejecting malformed values.
    let usage = (|| {
        Some((
            token("input_tokens")?
                .checked_add(optional_token("cache_creation_input_tokens")?)?
                .checked_add(optional_token("cache_read_input_tokens")?)?,
            token("output_tokens")?,
        ))
    })();
    if !valid && usage.is_none() {
        return Err(invalid());
    }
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
    let finish = niu_storage::RequestChoiceFinish {
        index: 0,
        reason: if stop == "tool_use" {
            niu_storage::RequestFinishReason::ToolCalls
        } else if stop == "max_tokens" {
            niu_storage::RequestFinishReason::Length
        } else {
            niu_storage::RequestFinishReason::Stop
        },
    };
    let mut sanitized_usage = serde_json::Map::new();
    for key in [
        "input_tokens",
        "output_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
    ] {
        sanitized_usage.insert(key.into(), json!(token(key)));
    }
    let stop_sequence = value
        .get("stop_sequence")
        .and_then(Value::as_str)
        .filter(|s| s.len() <= 512);
    let response = if valid {
        buffered_json_response(
            json!({"id":id,"type":"message","role":"assistant","model":public_model,"content":content,"stop_reason":stop,"stop_sequence":stop_sequence,"usage":sanitized_usage}),
        )
    } else {
        invalid().into_response()
    };
    Ok(ProviderResponse {
        finish_reasons: Some(vec![finish]),
        token_categories,
        provider_model: provider_reported_model(&value),
        response,
        completed: true,
        usage,
    })
}
