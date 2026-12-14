use crate::inference_schema::validator as structured_schema_validator;
use std::{sync::atomic::Ordering, time::Duration};

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
};
use litellm_core::chat_completions::{
    chat_completions, chat_completions_decline_reason, types::ChatCompletionsRequest,
};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{error::ApiError, state::AppState};

use super::common::*;
use super::priced_chat::validate_priced_request;

#[derive(Default)]
struct ChatRouteRequirements {
    model: crate::config::ModelRequirements,
    schema_validator: Option<std::sync::Arc<jsonschema::Validator>>,
}

struct ChatExecution<'a> {
    output_policy: Option<crate::streaming::output_policy::BufferedOutputPolicy>,
    output_observation: Option<crate::streaming::output_policy::StreamOutputObservation>,
    public_model: &'a str,
    model: &'a crate::config::ModelConfig,
    api_key: String,
    body: Value,
    messages: Value,
    native_optional_params: Option<serde_json::Map<String, Value>>,
    route_requirements: ChatRouteRequirements,
    stream: bool,
    timeout: Duration,
    upstream_client: Option<reqwest::Client>,
    scope: niu_storage::TenantScope,
    attempt: Uuid,
    managed: bool,
}

struct CompatibleExecution<'a> {
    output_policy: Option<crate::streaming::output_policy::BufferedOutputPolicy>,
    output_observation: Option<crate::streaming::output_policy::StreamOutputObservation>,
    public_model: &'a str,
    model: &'a crate::config::ModelConfig,
    api_key: String,
    body: Value,
    route_requirements: ChatRouteRequirements,
    timeout: Duration,
    upstream_client: reqwest::Client,
    scope: niu_storage::TenantScope,
    attempt: Uuid,
    managed: bool,
}

/// ```openapi
/// {
///   "path": "/v1/chat/completions",
///   "method": "post",
///   "operation": {
///     "operationId": "createChatCompletion",
///     "summary": "Create an OpenAI-compatible chat completion",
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
///         "name": "x-niu-log-payloads",
///         "in": "header",
///         "required": false,
///         "description": "Request and sanitized customer response content is retained until 24 hours after the original request creation time by default. Send false (case-insensitive) to disable capture for this request; true or an omitted header retains content unless store is false. Invalid values or repeated headers are rejected before inference. Requests exceeding the 1 MB capture limit are rejected; response capture is truncated at 1 MB. Does not backfill earlier requests.",
///         "schema": {
///           "type": "string",
///           "enum": [
///             "true",
///             "false"
///           ],
///           "default": "true"
///         }
///       },
///       {
///         "name": "X-Niu-Task-ID",
///         "in": "header",
///         "required": false,
///         "description": "Optional opaque task correlation key. Requests with the same value can be grouped in workspace activity. Niu stores the value as metadata and does not forward it to the provider.",
///         "schema": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 200,
///           "pattern": "^[!-~]{1,200}$"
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
///             "$ref": "#/components/schemas/ChatCompletionRequest"
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "A normalized chat completion or compatible event stream.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ChatCompletionResponse"
///             }
///           },
///           "text/event-stream": {
///             "schema": {
///               "type": "string",
///               "description": "Chat completion SSE chunks. HTTP 200 starts the stream; preserve terminal evidence and optional usage rather than treating a disconnected stream as complete."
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
///         "description": "Invalid request, generation-parameter type or range, or unsupported operation; rejected before admission and Provider dispatch.",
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
///       "401": {
///         "description": "Missing or invalid gateway credentials.",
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
///       "409": {
///         "description": "Admission conflict before dispatch. Type route_configuration_changed identifies a changed managed credential/model configuration; that request was not sent upstream. Other conflicts retain their own error type.",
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
///       "501": {
///         "description": "Tool or structured-output capability is disabled, or the requested combination is unsupported. The unsupported_operation_error message identifies the feature and a supported request alternative; rejection occurs before admission or upstream dispatch.",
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
///       "502": {
///         "description": "Provider request failed.",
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
///       "402": {
///         "description": "Insufficient balance or spending limit exceeded.",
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
///       "403": {
///         "description": "Source IP or enforced policy denies the request. Recorded preparation-policy refusals use error.type guardrail_denied before model dispatch; post-dispatch output withholding uses guardrail_output_withheld and generation charges may apply. Do not classify every 403 as a Guardrail refusal.",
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
///       "422": {
///         "description": "Configured pricing requires an unavailable token category (unsupported_token_pricing), or a token admission bound is unavailable. Chat reads explicit prompt_tokens_details.cache_write_tokens as a subset of total input, alongside cache reads and reasoning output; missing categories remain unknown. Priced text content blocks accept bounded ephemeral cache_control metadata.",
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
///       "429": {
///         "description": "API key request, concurrency or token rate limit exceeded.",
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
///       "503": {
///         "description": "Durable storage or configured route unavailable. guardrail_output_busy identifies exhausted full-output collection capacity before admission or dispatch.",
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
///       "413": {
///         "description": "Request body exceeds 32 MiB; rejected before inference whether payload capture is enabled or disabled. Framework responses may use a plain-text body.",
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
///       }
///     },
///     "x-niu-status": "Basic chat is implemented for configured native provider routes. Local buffered_full output rules support single-choice plain text streaming: retain the real upstream stream until terminal evidence, inspect the complete bounded output, then emit compatible sanitized chunks. Required output withholding emits a guardrail_output_withheld SSE error without [DONE]; known executed usage remains billable. Text buffering is limited to 1 MiB and total stream bytes to 2 MiB, with four concurrent collectors per process. Output rules with tools or structured format remain unsupported. Observation-only plain-text streams preserve delivery and asynchronously record clear, matched or indeterminate without transforming output. Mandatory and observation rules compose across workspace/key scopes. Optional collection and inspection have separate bounded capacity; observation overload does not deny the request. Function tools, streaming tool deltas, and structured JSON are opt-in on OpenAI-compatible routes only. Niu validates tool-call shape and structured JSON against a valid self-contained schema; json_object output must be an object. Schema compilation is offline and limited to 64 KiB, 4096 JSON nodes and depth 32, with bounded regular expressions. Niu does not execute tools. Structured JSON streaming validates assembled output before releasing [DONE], with a 1 MiB total content/refusal bound and at most 128 choices. Partial deltas are provisional; invalid final output sends an upstream_invalid_response SSE error without [DONE], while reported terminal usage remains accounting evidence. Token-priced routes support function calls, text-only tool results and user image_url inputs on models declaring image input. Images use reported prompt-token accounting; no separately billed media operations are admitted. Image TPM admission reserves the configured route input-token ceiling plus the output bound instead of estimating image tokens from compressed bytes or URL length. Serialized messages, tool definitions, tool choices and response-format instructions count toward the configured input byte guard. Hosted tools, audio/video input and image output remain unsupported. Chat pools allow at most one different-credential successor after a canonical OpenRouter immediate HTTP 401 with durable nonexecution and released holds, preserving operation price and funding under one deadline. Other errors and streams already returned to the client are not retried.",
///     "x-niu-implementation": "implemented",
///     "description": "Uses the workspace API key and its model grants, source policy, rate/concurrency/token limits and configured billing. Streaming HTTP 200 starts delivery; completion and reported usage require the terminal stream evidence. Niu does not execute function tools. See the supported scope below for structured output and modality restrictions."
///   },
///   "schemas": {
///     "ChatCompletionRequest": {
///       "type": "object",
///       "required": [
///         "model",
///         "messages"
///       ],
///       "properties": {
///         "model": {
///           "type": "string"
///         },
///         "store": {
///           "type": "boolean",
///           "const": false,
///           "description": "When false, Niu does not retain request or response payloads, even when payload capture is enabled. Accounting metadata remains. Compatible upstream providers receive this flag; their retention policies apply independently. True is unsupported."
///         },
///         "messages": {
///           "type": "array",
///           "description": "Text messages and, on routes with function tools enabled, assistant tool calls and associated tool results. Priced text routes also accept string reasoning_content on assistant history for compatible providers that require it; it counts toward the input bound. Required input inspection can reject tool or reasoning history when it cannot inspect the full content.",
///           "items": {
///             "type": "object"
///           }
///         },
///         "tools": {
///           "type": "array",
///           "minItems": 1,
///           "maxItems": 128,
///           "items": {
///             "type": "object",
///             "required": [
///               "type",
///               "function"
///             ],
///             "properties": {
///               "type": {
///                 "type": "string",
///                 "const": "function"
///               },
///               "function": {
///                 "type": "object",
///                 "required": [
///                   "name"
///                 ],
///                 "properties": {
///                   "name": {
///                     "type": "string",
///                     "minLength": 1,
///                     "maxLength": 64,
///                     "pattern": "^[A-Za-z0-9_-]+$"
///                   },
///                   "description": {
///                     "type": "string"
///                   },
///                   "parameters": {
///                     "type": "object",
///                     "description": "JSON Schema object forwarded to the configured provider.",
///                     "additionalProperties": true
///                   },
///                   "strict": {
///                     "type": "boolean"
///                   }
///                 },
///                 "additionalProperties": true
///               }
///             },
///             "additionalProperties": true
///           }
///         },
///         "tool_choice": {
///           "oneOf": [
///             {
///               "type": "string",
///               "enum": [
///                 "none",
///                 "auto",
///                 "required"
///               ]
///             },
///             {
///               "type": "object",
///               "required": [
///                 "type",
///                 "function"
///               ],
///               "properties": {
///                 "type": {
///                   "type": "string",
///                   "const": "function"
///                 },
///                 "function": {
///                   "type": "object",
///                   "required": [
///                     "name"
///                   ],
///                   "properties": {
///                     "name": {
///                       "type": "string",
///                       "minLength": 1,
///                       "maxLength": 64
///                     }
///                   }
///                 }
///               },
///               "additionalProperties": true
///             }
///           ]
///         },
///         "parallel_tool_calls": {
///           "type": "boolean"
///         },
///         "response_format": {
///           "oneOf": [
///             {
///               "type": "object",
///               "required": [
///                 "type"
///               ],
///               "properties": {
///                 "type": {
///                   "type": "string",
///                   "const": "text"
///                 }
///               },
///               "additionalProperties": true
///             },
///             {
///               "type": "object",
///               "required": [
///                 "type"
///               ],
///               "properties": {
///                 "type": {
///                   "type": "string",
///                   "const": "json_object"
///                 }
///               },
///               "additionalProperties": true
///             },
///             {
///               "type": "object",
///               "required": [
///                 "type",
///                 "json_schema"
///               ],
///               "properties": {
///                 "type": {
///                   "type": "string",
///                   "const": "json_schema"
///                 },
///                 "json_schema": {
///                   "type": "object",
///                   "required": [
///                     "name",
///                     "schema"
///                   ],
///                   "properties": {
///                     "name": {
///                       "type": "string",
///                       "minLength": 1,
///                       "maxLength": 64
///                     },
///                     "description": {
///                       "type": "string"
///                     },
///                     "strict": {
///                       "type": "boolean"
///                     },
///                     "schema": {
///                       "type": "object",
///                       "additionalProperties": true
///                     }
///                   },
///                   "additionalProperties": true
///                 }
///               },
///               "additionalProperties": true
///             }
///           ],
///           "description": "Buffered and streamed structured JSON are supported on explicitly enabled priced text routes. Serialized response-format instructions count toward the route input byte guard alongside messages; this guard is not a provider tokenizer or a guarantee against reported overruns."
///         },
///         "temperature": {
///           "type": [
///             "number",
///             "null"
///           ],
///           "minimum": 0,
///           "maximum": 2
///         },
///         "top_p": {
///           "type": [
///             "number",
///             "null"
///           ],
///           "minimum": 0,
///           "maximum": 1
///         },
///         "frequency_penalty": {
///           "type": [
///             "number",
///             "null"
///           ],
///           "minimum": -2,
///           "maximum": 2
///         },
///         "presence_penalty": {
///           "type": [
///             "number",
///             "null"
///           ],
///           "minimum": -2,
///           "maximum": 2
///         },
///         "reasoning": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "description": "Priced Chat supports explicit reasoning controls on OpenAI-compatible and OpenRouter routes: enabled (boolean), effort (none/minimal/low/medium/high/xhigh), or non-negative max_tokens strictly below the total output limit (max_tokens: 0 normalizes to enabled: false), with optional boolean exclude. Benign disable hints are stripped automatically on routes that declare no reasoning support. Model support remains upstream-specific.",
///           "additionalProperties": false,
///           "properties": {
///             "enabled": {
///               "type": "boolean"
///             },
///             "effort": {
///               "type": "string",
///               "enum": [
///                 "none",
///                 "minimal",
///                 "low",
///                 "medium",
///                 "high",
///                 "xhigh"
///               ]
///             },
///             "max_tokens": {
///               "type": "integer",
///               "minimum": 0
///             },
///             "exclude": {
///               "type": "boolean"
///             }
///           }
///         },
///         "reasoning_effort": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "enum": [
///             "none",
///             "minimal",
///             "low",
///             "medium",
///             "high",
///             "xhigh",
///             null
///           ],
///           "description": "OpenAI-compatible top-level reasoning effort shortcut. Mutually exclusive with reasoning."
///         },
///         "include_reasoning": {
///           "type": [
///             "boolean",
///             "null"
///           ],
///           "description": "OpenRouter-compatible flag controlling whether reasoning tokens are included in the response."
///         },
///         "modalities": {
///           "type": [
///             "array",
///             "null"
///           ],
///           "minItems": 1,
///           "maxItems": 2,
///           "uniqueItems": true,
///           "items": {
///             "type": "string",
///             "enum": [
///               "text",
///               "image"
///             ]
///           },
///           "description": "Requested output modalities. Include 'image' (for example ['image', 'text']) on routes declaring image output capability to receive OpenRouter-compatible generated images in choices[].message.images."
///         },
///         "image_config": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "additionalProperties": false,
///           "properties": {
///             "aspect_ratio": {
///               "type": [
///                 "string",
///                 "null"
///               ],
///               "description": "Positive W:H aspect ratio such as '1:1', '16:9', or '9:16'."
///             },
///             "image_size": {
///               "type": [
///                 "string",
///                 "null"
///               ],
///               "description": "Resolution preset ('0.5K', '1K', '2K', '4K', 'auto') or WxH dimensions."
///             }
///           },
///           "description": "Optional OpenRouter-compatible image generation sizing hints when requesting image output."
///         },
///         "max_tokens": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 1,
///           "maximum": 9223372036854775807
///         },
///         "max_completion_tokens": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 1,
///           "maximum": 9223372036854775807
///         },
///         "n": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 1,
///           "maximum": 9223372036854775807
///         },
///         "seed": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": -9223372036854775808,
///           "maximum": 9223372036854775807
///         },
///         "stream": {
///           "type": "boolean"
///         },
///         "stream_options": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "properties": {
///             "include_usage": {
///               "type": "boolean"
///             }
///           },
///           "additionalProperties": true
///         }
///       },
///       "additionalProperties": true
///     },
///     "ChatCompletionResponse": {
///       "type": "object",
///       "properties": {
///         "id": {
///           "type": "string"
///         },
///         "object": {
///           "type": "string",
///           "const": "chat.completion"
///         },
///         "model": {
///           "type": "string",
///           "description": "Public model alias."
///         },
///         "created": {
///           "type": "integer"
///         },
///         "choices": {
///           "type": "array",
///           "items": {
///             "type": "object",
///             "properties": {
///               "index": {
///                 "type": "integer",
///                 "minimum": 0
///               },
///               "finish_reason": {
///                 "type": [
///                   "string",
///                   "null"
///                 ]
///               },
///               "message": {
///                 "type": "object",
///                 "properties": {
///                   "role": {
///                     "type": "string"
///                   },
///                   "content": {
///                     "description": "Usually text or null for a function call; extensions remain provider-specific."
///                   },
///                   "refusal": {
///                     "type": [
///                       "string",
///                       "null"
///                     ]
///                   },
///                   "tool_calls": {
///                     "type": [
///                       "array",
///                       "null"
///                     ],
///                     "items": {
///                       "type": "object",
///                       "properties": {
///                         "id": {
///                           "type": "string"
///                         },
///                         "type": {
///                           "type": "string",
///                           "const": "function"
///                         },
///                         "function": {
///                           "type": "object",
///                           "properties": {
///                             "name": {
///                               "type": "string"
///                             },
///                             "arguments": {
///                               "type": "string",
///                               "description": "JSON-encoded function arguments; Niu does not execute the function."
///                             }
///                           },
///                           "required": [
///                             "name",
///                             "arguments"
///                           ]
///                         }
///                       },
///                       "required": [
///                         "id",
///                         "type",
///                         "function"
///                       ]
///                     }
///                   }
///                 }
///               }
///             },
///             "required": [
///               "message"
///             ]
///           }
///         },
///         "usage": {
///           "description": "Optional provider token usage. Its presence alone does not guarantee complete valid accounting evidence. Customer charges must be read from billing APIs, never inferred from missing counters."
///         }
///       },
///       "description": "Nonstreaming completion envelope. Provider extension fields may be present. Missing usage is unknown, not zero.",
///       "required": [
///         "object",
///         "model",
///         "choices"
///       ]
///     }
///   }
/// }
/// ```
pub(in crate::web) async fn chat(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let _in_flight = state.track_inference();
    let principal = state.authorize_invocation_headers(&headers, "chat").await?;
    chat_as(state, headers, body, principal).await
}

async fn chat_as(
    state: AppState,
    headers: HeaderMap,
    mut body: Value,
    principal: niu_storage::Principal,
) -> Result<Response, ApiError> {
    if body
        .get("store")
        .is_some_and(|value| value != &Value::Bool(false))
    {
        return Err(ApiError::invalid_request(
            "store must be false; stored Chat completions are not supported",
        ));
    }
    let mut public_model = body
        .get("model")
        .and_then(Value::as_str)
        .filter(|model| !model.is_empty())
        .ok_or_else(|| ApiError::invalid_request("A model name is required"))?
        .to_owned();
    if !public_model.starts_with("pool/") && !principal.allows_model(&public_model) {
        return Err(ApiError::not_found());
    }
    if public_model.starts_with("codex/") {
        return super::codex::infer(
            state,
            headers,
            body,
            principal,
            super::codex::Protocol::Chat,
        )
        .await;
    }
    validate_generation_parameters(&body)?;
    let messages_shape = body
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| ApiError::invalid_request("messages must be an array"))?;
    if messages_shape.is_empty() {
        return Err(ApiError::invalid_request(
            "messages must contain at least one message",
        ));
    }
    let stream = match body.get("stream") {
        None => false,
        Some(Value::Bool(value)) => *value,
        _ => return Err(ApiError::invalid_request("stream must be a boolean")),
    };
    let mut requirements = chat_route_requirements(&body, stream)?;
    requirements.model.project_id = Some(principal.scope().project_id);
    let mut selection = crate::web::workspace_pools::select_for_request(
        &state,
        &principal,
        &mut public_model,
        &mut body,
        crate::guardrails::input::Protocol::Chat,
        &requirements.model,
        &headers,
    )
    .await?;
    let fallbacks = selection
        .as_ref()
        .map(|s| s.fallback_candidates.clone())
        .unwrap_or_default();
    let (final_model, result) = super::retry::execute_with_extra_and_fallbacks(
        state.clone(),
        principal,
        headers,
        body,
        public_model,
        crate::guardrails::input::Protocol::Chat,
        Some(requirements.model),
        true,
        super::retry::ProtocolExtra::default(),
        fallbacks,
    )
    .await;
    if let Some(ref mut selection) = selection {
        selection.selected_model = final_model;
    }
    if let Some(selection) = selection {
        crate::web::workspace_pools::finish_selection(&state, selection, result).await
    } else {
        result
    }
}

pub(super) async fn execute_chat_attempt(
    state: &AppState,
    principal: &niu_storage::Principal,
    request: super::retry::ProtocolAttempt<'_>,
) -> Result<(DispatchContext, Result<ProviderResponse, ApiError>), ApiError> {
    let super::retry::ProtocolAttempt {
        public_model,
        headers,
        mut body,
        stream,
        timeout,
        deadline,
        retry,
        resolved,
        prefetched_guardrails,
        ..
    } = request;
    let model = &resolved.model;

    let inspected_snapshot = inspect_request_input_with_prefetched(
        state,
        principal,
        public_model,
        model,
        crate::guardrails::input::Protocol::Chat,
        &mut body,
        prefetched_guardrails,
    )
    .await?;
    let messages = body
        .get("messages")
        .filter(|messages| messages.is_array())
        .cloned()
        .ok_or_else(|| ApiError::invalid_request("messages must be an array"))?;
    if messages.as_array().is_none_or(Vec::is_empty) {
        return Err(ApiError::invalid_request(
            "messages must contain at least one message",
        ));
    }
    let protocol = model.protocol();
    if stream && (!protocol.supports_streaming() || !protocol.is_openai_compatible()) {
        return Err(ApiError::unsupported());
    }
    if !protocol.supports_chat_completions() {
        return Err(ApiError::invalid_request(
            "Provider is not supported by this gateway",
        ));
    }
    if model.endpoint_base().is_some_and(crate::typesafe::matches) {
        crate::typesafe::request(&body, stream)?;
    }
    let route_requirements = validate_chat_capabilities_with_requirements(&body, model, stream)?;
    let caller_completion_bound = body
        .get("max_completion_tokens")
        .filter(|v| !v.is_null())
        .or_else(|| body.get("max_tokens").filter(|v| !v.is_null()))
        .and_then(Value::as_i64);
    if let Some(price) = &model.pricing {
        if (body.get("reasoning").is_some() || body.get("reasoning_effort").is_some())
            && !protocol.is_openai_compatible()
            && !matches!(model.provider.as_str(), "anthropic" | "bedrock")
        {
            return Err(ApiError::unsupported_message(
                "Explicit reasoning controls on priced Chat routes require an OpenAI-compatible, Anthropic, or Bedrock protocol",
            ));
        }
        validate_priced_request(&mut body, price, model.catalog.max_completion_tokens)?;
    }
    if protocol.is_openai_compatible() {
        super::priced_chat::normalize_openai_compatible_chat_request(&mut body, model);
    }
    let (native_optional_params, use_extended_native) = if protocol.is_openai_compatible() {
        (None, false)
    } else {
        let optional_params = map_native_chat_params(&body, &model.provider)?;
        let declined = chat_completions_decline_reason(
            &model.upstream_model,
            Some(&model.provider),
            messages.clone(),
            &optional_params,
        )
        .is_some();
        if declined && !matches!(model.provider.as_str(), "anthropic" | "bedrock") {
            return Err(ApiError::unsupported());
        }
        (Some(optional_params), declined)
    };
    let api_key = resolved.api_key;
    let task_id = request_task_id(headers)?;
    let client_timeout = Duration::from_secs(state.config.server.request_timeout_seconds);
    let upstream_client = if protocol.is_openai_compatible() {
        let base = model.endpoint_base().ok_or_else(ApiError::unavailable)?;
        let endpoint = crate::typesafe::chat_endpoint(base);
        let client_future = if stream {
            tokio::time::timeout(
                timeout,
                crate::upstream::configured_streaming_client_for_endpoint(state, &endpoint),
            )
            .await
        } else {
            tokio::time::timeout(
                timeout,
                crate::upstream::configured_client_for_endpoint(state, &endpoint, client_timeout),
            )
            .await
        };
        Some(
            client_future
                .map_err(|_| ApiError::upstream())?
                .map_err(ApiError::from_endpoint)?,
        )
    } else if use_extended_native {
        let endpoint = super::native_chat::native_endpoint_url(model)?;
        let client = tokio::time::timeout(
            timeout,
            crate::upstream::configured_client_for_endpoint(state, &endpoint, client_timeout),
        )
        .await
        .map_err(|_| ApiError::upstream())?
        .map_err(ApiError::from_endpoint)?;
        Some(client)
    } else {
        if let Some(base) = model.endpoint_base() {
            tokio::time::timeout(
                timeout,
                crate::upstream::configured_client_for_endpoint(state, base, client_timeout),
            )
            .await
            .map_err(|_| ApiError::upstream())?
            .map_err(ApiError::from_endpoint)?;
        }
        None
    };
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
            // Reserve only the caller's explicit output limit (if provided); when
            // omitted, begin_retry_attempt applies the bounded default completion cap.
            completion_bound: caller_completion_bound,
            task_id: task_id.as_deref(),
            snapshot: inspected_snapshot,
            request_body: &body,
            protocol: crate::guardrails::input::Protocol::Chat,
        },
        retry,
    )
    .await?;
    let timeout = deadline.saturating_duration_since(std::time::Instant::now());
    if timeout.is_zero() {
        return Ok((dispatch, Err(ApiError::upstream())));
    }
    let result = execute_chat(
        state,
        ChatExecution {
            output_policy: dispatch.buffered_stream_output.clone(),
            output_observation: dispatch.stream_output_observation.clone(),
            public_model,
            model,
            api_key,
            body,
            messages,
            native_optional_params,
            route_requirements,
            stream,
            timeout,
            upstream_client,
            scope: dispatch.scope,
            attempt: dispatch.attempt,
            managed: resolved.managed_route.is_some(),
        },
    )
    .await;
    Ok((dispatch, result))
}

async fn execute_chat(
    state: &AppState,
    execution: ChatExecution<'_>,
) -> Result<ProviderResponse, ApiError> {
    let ChatExecution {
        output_policy,
        output_observation,
        public_model,
        model,
        api_key,
        body,
        messages,
        native_optional_params,
        route_requirements,
        stream,
        timeout,
        upstream_client,
        scope,
        attempt,
        managed,
    } = execution;
    if stream {
        if !model.protocol().is_openai_compatible() {
            return Err(ApiError::unsupported());
        }
        return stream_openai_compatible(
            state,
            CompatibleExecution {
                output_policy,
                output_observation,
                public_model,
                model,
                api_key,
                body,
                route_requirements,
                timeout,
                upstream_client: upstream_client.ok_or_else(ApiError::unavailable)?,
                scope,
                attempt,
                managed,
            },
        )
        .await;
    }

    if model.protocol().is_openai_compatible() {
        return complete_openai_compatible(
            state,
            CompatibleExecution {
                output_policy,
                output_observation,
                public_model,
                model,
                api_key,
                body,
                route_requirements,
                timeout,
                upstream_client: upstream_client.ok_or_else(ApiError::unavailable)?,
                scope,
                attempt,
                managed,
            },
        )
        .await;
    }

    let optional_params = native_optional_params.ok_or_else(ApiError::unsupported)?;

    if chat_completions_decline_reason(
        &model.upstream_model,
        Some(&model.provider),
        messages.clone(),
        &optional_params,
    )
    .is_some()
    {
        return super::native_chat::execute_native_chat(
            state,
            public_model,
            model,
            &api_key,
            &messages,
            optional_params,
            timeout,
            upstream_client.ok_or_else(ApiError::unavailable)?,
        )
        .await;
    }

    // The native adapter normalizes absent usage fields to zero. Require a
    // positive total prompt token count whose text + cache breakdown sums to
    // prompt_tokens so a missing usage block (all zeros) is never treated as
    // billable zero while 100% cache hits and empty completions remain valid.
    let usage_attempt = state.usage.begin();
    let result = chat_completions(ChatCompletionsRequest {
        model: &model.upstream_model,
        messages,
        optional_params,
        api_key: Some(&api_key),
        api_base: model.endpoint_base(),
        custom_llm_provider: Some(&model.provider),
        extra_headers: None,
        timeout: Some(timeout),
    })
    .await;
    let response = match result {
        Ok(response) => response,
        Err(_error) => {
            state.failures.fetch_add(1, Ordering::Relaxed);
            return Err(ApiError::upstream());
        }
    };
    let mut value = serde_json::to_value(response).map_err(|_| ApiError::upstream())?;
    let provider_model = provider_reported_model(&value);
    let usage = validated_native_chat_usage(&value["usage"]);
    if let Some((prompt, completion)) = usage {
        usage_attempt.report(&json!({
            "prompt_tokens": prompt,
            "completion_tokens": completion
        }));
    }
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "id".to_owned(),
            json!(format!("chatcmpl-{}", Uuid::new_v4())),
        );
        object.insert("object".to_owned(), json!("chat.completion"));
        object.insert("model".to_owned(), json!(public_model));
    }
    crate::customer_response::sanitize(&mut value);
    Ok(ProviderResponse {
        finish_reasons: niu_storage::RequestChoiceFinish::from_chat_response(&value),
        token_categories: usage
            .and_then(|totals| native_chat_token_categories(&value["usage"], totals)),
        response: buffered_json_response(value),
        completed: true,
        usage,
        provider_model,
    })
}

fn validated_native_chat_usage(usage: &Value) -> Option<(u64, u64)> {
    let prompt = usage.get("prompt_tokens")?.as_u64()?;
    let completion = usage.get("completion_tokens")?.as_u64()?;
    let total = usage.get("total_tokens")?.as_u64()?;
    let input_text = usage
        .pointer("/prompt_tokens_details/text_tokens")?
        .as_u64()?;
    let cached = usage
        .pointer("/prompt_tokens_details/cached_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_creation = usage
        .pointer("/prompt_tokens_details/cache_creation_tokens")
        .or_else(|| usage.pointer("/prompt_tokens_details/cache_write_tokens"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if prompt == 0
        || input_text
            .checked_add(cached)?
            .checked_add(cache_creation)?
            != prompt
        || prompt.checked_add(completion)? != total
        || prompt > i64::MAX as u64
        || completion > i64::MAX as u64
    {
        return None;
    }
    Some((prompt, completion))
}

fn native_chat_token_categories(
    usage: &Value,
    totals: (u64, u64),
) -> Option<niu_storage::RequestTokenCategories> {
    if usage
        .pointer("/prompt_tokens_details/cache_write_tokens")
        .is_none()
        && let Some(creation) = usage.pointer("/prompt_tokens_details/cache_creation_tokens")
        && !creation.is_null()
    {
        let mut normalized = usage.clone();
        if let Some(details) = normalized
            .get_mut("prompt_tokens_details")
            .and_then(Value::as_object_mut)
        {
            details.insert("cache_write_tokens".to_owned(), creation.clone());
        }
        return niu_storage::RequestTokenCategories::from_openai_usage(&normalized, totals);
    }
    niu_storage::RequestTokenCategories::from_openai_usage(usage, totals)
}

async fn complete_openai_compatible(
    state: &AppState,
    execution: CompatibleExecution<'_>,
) -> Result<ProviderResponse, ApiError> {
    let CompatibleExecution {
        output_policy: _,
        output_observation: _,
        public_model,
        model,
        api_key,
        mut body,
        route_requirements,
        timeout,
        upstream_client,
        scope,
        attempt,
        managed,
    } = execution;
    let base = model.endpoint_base().ok_or_else(ApiError::unavailable)?;
    let endpoint = crate::typesafe::chat_endpoint(base);
    if crate::typesafe::matches(base) {
        body = crate::typesafe::request(&body, false)?;
    }
    let Some(object) = body.as_object_mut() else {
        return Err(ApiError::invalid_request(
            "The request body must be a JSON object",
        ));
    };
    object.insert("model".to_owned(), json!(model.upstream_model));
    strip_server_control_fields(object);

    let usage_attempt = state.usage.begin();
    let upstream = upstream_client
        .post(endpoint)
        .bearer_auth(api_key)
        .timeout(timeout)
        .json(&body)
        .send()
        .await
        .map_err(|error| {
            tracing::warn!(
                model = public_model,
                timeout = error.is_timeout(),
                connect = error.is_connect(),
                "OpenAI-compatible provider request failed"
            );
            state.failures.fetch_add(1, Ordering::Relaxed);
            ApiError::upstream_transport(&error)
        })?;
    retain_openrouter_reference(state, scope, attempt, model, managed, upstream.headers()).await;
    if !upstream.status().is_success() {
        tracing::warn!(
            model = public_model,
            status = %upstream.status(),
            "OpenAI-compatible provider returned a non-success response"
        );
        state.failures.fetch_add(1, Ordering::Relaxed);
        return Err(provider_rejection_for_base(upstream, model.endpoint_base()).await);
    }
    let mut value: Value = provider_json(upstream).await.map_err(|_| {
        state.failures.fetch_add(1, Ordering::Relaxed);
        ApiError::upstream_invalid_response()
    })?;
    if crate::typesafe::matches(base) {
        value = crate::typesafe::completion(value);
    }
    if !value
        .get("choices")
        .and_then(Value::as_array)
        .is_some_and(|choices| !choices.is_empty())
    {
        state.failures.fetch_add(1, Ordering::Relaxed);
        return Err(ApiError::upstream_invalid_response());
    }
    // Never confiscate a real billed upstream completion with HTTP 502 if a model
    // returned tool_calls with finish_reason="stop", markdown-fenced JSON, or a minor
    // schema mismatch. Return the completion faithfully and attach a diagnostic header.
    let output_format_mismatch = !valid_chat_completion_features_with_validator(
        &value,
        &body,
        route_requirements.schema_validator.as_ref(),
    );
    if output_format_mismatch {
        tracing::debug!(
            model = public_model,
            "Upstream Chat completion diverged from strict requested format/tool validator; returning completion faithfully to caller"
        );
    }
    let provider_model = provider_reported_model(&value);
    if let Some(object) = value.as_object_mut() {
        object
            .entry("id")
            .or_insert_with(|| json!(format!("chatcmpl-{}", Uuid::new_v4())));
        object.insert("object".to_owned(), json!("chat.completion"));
        object.insert("model".to_owned(), json!(public_model));
    }
    let usage = reported_chat_usage(&value);
    if usage.is_some() {
        usage_attempt.report(&value["usage"]);
    }
    crate::customer_response::sanitize(&mut value);
    let finish_reasons = niu_storage::RequestChoiceFinish::from_chat_response(&value);
    let token_categories = usage.and_then(|totals| {
        niu_storage::RequestTokenCategories::from_openai_usage(&value["usage"], totals)
    });
    let mut http_response = buffered_json_response(value);
    if output_format_mismatch {
        http_response.headers_mut().insert(
            "x-niu-output-warning",
            axum::http::HeaderValue::from_static("format_mismatch"),
        );
    }
    Ok(ProviderResponse {
        finish_reasons,
        token_categories,
        response: http_response,
        completed: true,
        usage,
        provider_model,
    })
}

pub(super) fn reported_chat_usage(value: &Value) -> Option<(u64, u64)> {
    let prompt = value.pointer("/usage/prompt_tokens")?.as_u64()?;
    let completion = value.pointer("/usage/completion_tokens")?.as_u64()?;
    prompt.checked_add(completion)?;
    if prompt > i64::MAX as u64 || completion > i64::MAX as u64 {
        return None;
    }
    Some((prompt, completion))
}

fn validate_generation_parameters(body: &Value) -> Result<(), ApiError> {
    if body.get("max_tokens").is_some_and(|value| !value.is_null())
        && body
            .get("max_completion_tokens")
            .is_some_and(|value| !value.is_null())
    {
        return Err(ApiError::invalid_request(
            "Specify only one output token limit",
        ));
    }
    if body.get("stream").is_some_and(|value| !value.is_boolean()) {
        return Err(ApiError::invalid_request("stream must be a boolean"));
    }
    if let Some(options) = body.get("stream_options").filter(|value| !value.is_null()) {
        let options = options
            .as_object()
            .ok_or_else(|| ApiError::invalid_request("stream_options must be an object"))?;
        if options
            .get("include_usage")
            .is_some_and(|value| !value.is_boolean())
        {
            return Err(ApiError::invalid_request(
                "stream_options.include_usage must be a boolean",
            ));
        }
    }
    for (field, minimum, maximum, message) in [
        (
            "temperature",
            0.0,
            2.0,
            "temperature must be a number between 0 and 2",
        ),
        ("top_p", 0.0, 1.0, "top_p must be a number between 0 and 1"),
        (
            "frequency_penalty",
            -2.0,
            2.0,
            "frequency_penalty must be a number between -2 and 2",
        ),
        (
            "presence_penalty",
            -2.0,
            2.0,
            "presence_penalty must be a number between -2 and 2",
        ),
    ] {
        if let Some(value) = body.get(field).filter(|value| !value.is_null())
            && value
                .as_f64()
                .is_none_or(|value| !value.is_finite() || !(minimum..=maximum).contains(&value))
        {
            return Err(ApiError::invalid_request(message));
        }
    }
    for (field, message) in [
        ("max_tokens", "max_tokens must be a positive integer"),
        (
            "max_completion_tokens",
            "max_completion_tokens must be a positive integer",
        ),
        ("n", "n must be a positive integer"),
    ] {
        if let Some(value) = body.get(field).filter(|value| !value.is_null())
            && value.as_i64().is_none_or(|value| value <= 0)
        {
            return Err(ApiError::invalid_request(message));
        }
    }
    if let Some(value) = body.get("seed").filter(|value| !value.is_null())
        && value.as_i64().is_none()
    {
        return Err(ApiError::invalid_request("seed must be an integer"));
    }
    Ok(())
}

#[cfg(test)]
fn terminal_chat_envelope(value: &Value) -> bool {
    value.get("error").is_none()
        && value
            .get("choices")
            .and_then(Value::as_array)
            .is_some_and(|choices| {
                !choices.is_empty()
                    && choices.iter().all(|choice| {
                        choice.get("message").is_some_and(Value::is_object)
                            && matches!(
                                choice.get("finish_reason").and_then(Value::as_str),
                                Some("stop" | "length" | "tool_calls" | "content_filter")
                            )
                    })
            })
}

async fn stream_openai_compatible(
    state: &AppState,
    execution: CompatibleExecution<'_>,
) -> Result<ProviderResponse, ApiError> {
    let CompatibleExecution {
        output_policy,
        output_observation,
        public_model,
        model,
        api_key,
        mut body,
        route_requirements,
        timeout: _,
        upstream_client,
        scope,
        attempt,
        managed,
    } = execution;
    let base = model.endpoint_base().ok_or_else(ApiError::unavailable)?;
    let endpoint = crate::typesafe::chat_endpoint(base);
    if let Some(object) = body.as_object_mut() {
        object.insert("model".to_owned(), json!(model.upstream_model));
        strip_server_control_fields(object);
        match object.get_mut("stream_options") {
            None | Some(Value::Null) => {
                object.insert("stream_options".to_owned(), json!({"include_usage": true}));
            }
            Some(Value::Object(options)) => {
                options
                    .entry("include_usage".to_owned())
                    .or_insert(Value::Bool(true));
            }
            Some(_) => {}
        }
    }
    let usage_attempt = state.usage.begin();
    let structured = match body
        .pointer("/response_format/type")
        .and_then(Value::as_str)
    {
        Some("json_object") => Some(crate::structured_stream::StructuredStream::new(None)),
        Some("json_schema") => Some(crate::structured_stream::StructuredStream::new(Some(
            match route_requirements.schema_validator {
                Some(validator) => validator,
                None => {
                    structured_schema_validator(&body["response_format"]["json_schema"]["schema"])
                        .map_err(|_| ApiError::invalid_request("Invalid structured output schema"))?
                }
            },
        ))),
        _ if route_requirements.model.tools => {
            Some(crate::structured_stream::StructuredStream::text())
        }
        _ => None,
    };
    let structured = structured.map(|output| output.with_tools(&body));
    // Active streams rely on the streaming client's connect + per-chunk idle
    // read timeout instead of a total wall-clock cap that would abort healthy
    // long-running generations mid-stream.
    let upstream = upstream_client
        .post(endpoint)
        .bearer_auth(api_key)
        .header(header::ACCEPT, "text/event-stream")
        .json(&body)
        .send()
        .await
        .map_err(|error| {
            tracing::warn!(
                model = public_model,
                timeout = error.is_timeout(),
                connect = error.is_connect(),
                "OpenAI-compatible provider stream connection failed"
            );
            state.failures.fetch_add(1, Ordering::Relaxed);
            ApiError::upstream_transport(&error)
        })?;
    retain_openrouter_reference(state, scope, attempt, model, managed, upstream.headers()).await;
    let status =
        StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    if !status.is_success() {
        state.failures.fetch_add(1, Ordering::Relaxed);
        return Err(provider_rejection_for_base(upstream, model.endpoint_base()).await);
    }
    let content_type = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .cloned()
        .ok_or_else(|| {
            state.failures.fetch_add(1, Ordering::Relaxed);
            ApiError::upstream_invalid_response()
        })?;
    if content_type
        .to_str()
        .ok()
        .and_then(|v| v.split(';').next())
        .is_none_or(|v| !v.trim().eq_ignore_ascii_case("text/event-stream"))
    {
        state.failures.fetch_add(1, Ordering::Relaxed);
        return Err(ApiError::upstream_invalid_response());
    }
    let mut response = Response::new(crate::streaming::tracked_body(
        upstream.bytes_stream(),
        crate::streaming::StreamAttempt {
            store: state.store.clone(),
            gateway_writes: state.gateway_writes.clone(),
            diagnostic_writes: state.diagnostic_writes.clone(),
            scope,
            id: attempt,
            priced: model.pricing.is_some(),
            usage: usage_attempt,
            failures: state.failures.clone(),
        },
        public_model.to_owned(),
        structured,
        output_policy,
        output_observation,
    ));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, content_type);
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response.headers_mut().insert(
        "x-niu-model",
        HeaderValue::from_str(public_model).unwrap_or(HeaderValue::from_static("unknown")),
    );
    Ok(ProviderResponse {
        finish_reasons: None,
        token_categories: None,
        response,
        completed: false,
        usage: None,
        provider_model: None,
    })
}

fn map_native_chat_params(
    body: &Value,
    provider: &str,
) -> Result<serde_json::Map<String, Value>, ApiError> {
    super::native_chat::map_native_chat_params(body, provider)
}

#[cfg(test)]
pub(in crate::web) fn validate_chat_capabilities(
    body: &Value,
    model: &crate::config::ModelConfig,
    stream: bool,
) -> Result<(), ApiError> {
    validate_chat_capabilities_with_requirements(body, model, stream).map(|_| ())
}

pub(super) fn model_supports_image_output(model: &crate::config::ModelConfig) -> bool {
    model_supports_image_output_for_alias("", model)
}

pub(in crate::web) fn model_supports_image_output_for_alias(
    alias: &str,
    model: &crate::config::ModelConfig,
) -> bool {
    if !model.protocol().is_openai_compatible() {
        return false;
    }
    if !model.catalog.output_modalities.is_empty() {
        return model
            .catalog
            .output_modalities
            .iter()
            .any(|mode| mode.eq_ignore_ascii_case("image"));
    }
    (!alias.is_empty() && niu_media::has_image_generation_modality_token(alias))
        || niu_media::has_image_generation_modality_token(&model.upstream_model)
}

fn validate_chat_capabilities_with_requirements(
    body: &Value,
    model: &crate::config::ModelConfig,
    stream: bool,
) -> Result<ChatRouteRequirements, ApiError> {
    let requirements = chat_route_requirements(body, stream)?;
    if let Some(object) = body.as_object() {
        super::priced_chat::validate_chat_image_output_options(object)?;
    }
    if super::priced_chat::requests_image_output(body) && !model_supports_image_output(model) {
        return Err(ApiError::unsupported_message(
            "Image output is not enabled for this model. Choose a model with image output capability.",
        ));
    }
    if requirements.model.vision
        && !model
            .catalog
            .input_modalities
            .iter()
            .any(|mode| mode == "image")
    {
        return Err(ApiError::unsupported_message(
            "Image input is not enabled for this model",
        ));
    }
    let has_tool_semantics = requirements.model.tools;
    if has_tool_semantics {
        if !model.supports_tool_calls {
            return Err(ApiError::unsupported_message(
                "Function tools are not enabled for this model. Choose a model with tool support or remove tool declarations and tool messages.",
            ));
        }
        if stream && !model.supports_streaming_tool_calls {
            return Err(ApiError::unsupported_message(
                "Streaming function tools are not enabled for this model. Use nonstreaming tool calls or choose a model with streaming tool support.",
            ));
        }
    }

    if requirements.model.structured_output && !model.supports_structured_output {
        return Err(ApiError::unsupported_message(
            "Structured JSON output is not enabled for this model. Choose a model with structured output support or use text output.",
        ));
    }
    Ok(requirements)
}

fn chat_route_requirements(body: &Value, stream: bool) -> Result<ChatRouteRequirements, ApiError> {
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::invalid_request("The request body must be a JSON object"))?;

    let tool_names = if let Some(tools) = object.get("tools").filter(|v| !v.is_null()) {
        let Some(tools) = tools.as_array().filter(|tools| tools.len() <= 128) else {
            return Err(ApiError::invalid_request(
                "Invalid field 'tools': must be an array of at most 128 function definitions",
            ));
        };
        if tools.is_empty() {
            None
        } else {
            let mut names = std::collections::HashSet::with_capacity(tools.len());
            for tool in tools {
                let function = tool
                    .get("function")
                    .filter(|_| tool.get("type").and_then(Value::as_str) == Some("function"))
                    .ok_or_else(|| {
                        ApiError::invalid_request("Each tool must be a function tool")
                    })?;
                let name = function
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|name| {
                        !name.is_empty()
                            && name.len() <= 128
                            && name
                                .bytes()
                                .all(|byte| byte.is_ascii_alphanumeric() || b"_-.:".contains(&byte))
                    })
                    .ok_or_else(|| {
                        ApiError::invalid_request("Each function tool needs a valid name")
                    })?;
                if !names.insert(name) {
                    return Err(ApiError::invalid_request(
                        "Function tool names must be unique",
                    ));
                }
                if let Some(parameters) = function.get("parameters")
                    && !parameters.is_object()
                {
                    return Err(ApiError::invalid_request(
                        "Function tool parameters must be a JSON Schema object",
                    ));
                }
                if function
                    .get("strict")
                    .is_some_and(|strict| !strict.is_boolean())
                {
                    return Err(ApiError::invalid_request("Tool strict must be a boolean"));
                }
            }
            Some(names)
        }
    } else {
        None
    };

    if let Some(choice) = object.get("tool_choice").filter(|v| !v.is_null()) {
        match choice {
            Value::String(choice) if matches!(choice.as_str(), "none" | "auto" | "required") => {
                if choice != "none" && tool_names.is_none() {
                    return Err(ApiError::invalid_request(
                        "tool_choice requires a tools array",
                    ));
                }
            }
            Value::Object(choice)
                if choice.get("type").and_then(Value::as_str) == Some("function") =>
            {
                let name = choice
                    .get("function")
                    .and_then(|function| function.get("name"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        ApiError::invalid_request("tool_choice needs a function name")
                    })?;
                if !tool_names
                    .as_ref()
                    .is_some_and(|names| names.contains(name))
                {
                    return Err(ApiError::invalid_request(
                        "tool_choice must name one of the declared tools",
                    ));
                }
            }
            _ => return Err(ApiError::invalid_request("Invalid tool_choice")),
        }
    }

    let has_tool_semantics = tool_names.is_some()
        || object
            .get("messages")
            .and_then(Value::as_array)
            .is_some_and(|messages| {
                messages.iter().any(|message| {
                    message.get("role").and_then(Value::as_str) == Some("tool")
                        || message.get("tool_calls").is_some()
                })
            });
    let mut schema_validator = None;
    if let Some(format) = object.get("response_format") {
        let format = format
            .as_object()
            .ok_or_else(|| ApiError::invalid_request("response_format must be an object"))?;
        match format.get("type").and_then(Value::as_str) {
            Some("text") => {}
            Some("json_object") => {}
            Some("json_schema") => {
                let schema = format
                    .get("json_schema")
                    .and_then(Value::as_object)
                    .ok_or_else(|| {
                        ApiError::invalid_request("json_schema response format is required")
                    })?;
                if schema
                    .get("name")
                    .and_then(Value::as_str)
                    .is_none_or(|name| name.is_empty() || name.len() > 64)
                    || !schema.get("schema").is_some_and(Value::is_object)
                    || schema
                        .get("strict")
                        .is_some_and(|strict| !strict.is_boolean())
                {
                    return Err(ApiError::invalid_request(
                        "json_schema requires a name and JSON Schema object",
                    ));
                }
                let validator = structured_schema_validator(&schema["schema"]).map_err(|_| {
                    ApiError::invalid_request(
                        "JSON Schema must be valid, self-contained, at most 64 KiB, and within the supported complexity limits. External references cannot be retrieved.",
                    )
                })?;
                schema_validator = Some(validator);
            }
            _ => {
                return Err(ApiError::invalid_request(
                    "Unsupported response_format type",
                ));
            }
        }
    }

    let mut traits = crate::routing_traits::extract(crate::guardrails::input::Protocol::Chat, body);
    // The caller has already validated the native `stream` shape; keep the same
    // normalized value used by dispatch rather than treating an invalid value as
    // a false requirement.
    traits.streaming = stream;
    traits.tools = has_tool_semantics;
    Ok(ChatRouteRequirements {
        model: traits.requirements(None, crate::guardrails::input::Protocol::Chat),
        schema_validator,
    })
}

#[cfg(test)]
pub(in crate::web) fn valid_chat_completion_features(response: &Value, request: &Value) -> bool {
    valid_chat_completion_features_with_validator(response, request, None)
}

fn valid_chat_completion_features_with_validator(
    response: &Value,
    request: &Value,
    precompiled_validator: Option<&std::sync::Arc<jsonschema::Validator>>,
) -> bool {
    let Some(choices) = response.get("choices").and_then(Value::as_array) else {
        return false;
    };
    let tool_names: std::collections::BTreeSet<String> = request
        .get("tools")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|tool| tool.pointer("/function/name").and_then(Value::as_str))
        .map(str::to_owned)
        .collect();
    let tool_selection = crate::structured_stream::ToolSelection::from_request(request);
    let json_mode = matches!(
        request
            .pointer("/response_format/type")
            .and_then(Value::as_str),
        Some("json_object" | "json_schema")
    );
    let schema_validator = if request
        .pointer("/response_format/type")
        .and_then(Value::as_str)
        == Some("json_schema")
    {
        if let Some(validator) = precompiled_validator {
            Some(validator.clone())
        } else {
            let Some(schema) = request.pointer("/response_format/json_schema/schema") else {
                return false;
            };
            let Ok(validator) = structured_schema_validator(schema) else {
                return false;
            };
            Some(validator)
        }
    } else {
        None
    };

    choices.iter().all(|choice| {
        let Some(message) = choice.get("message").filter(|value| value.is_object()) else {
            return false;
        };
        let calls = match message.get("tool_calls") {
            None | Some(Value::Null) => None,
            Some(Value::Array(calls)) if !calls.is_empty() => Some(calls),
            _ => return false,
        };
        if calls.is_some()
            && message
                .get("refusal")
                .and_then(Value::as_str)
                .is_some_and(|value| !value.is_empty())
        {
            return false;
        }
        if choice.get("finish_reason").and_then(Value::as_str) == Some("tool_calls")
            && calls.is_none()
        {
            return false;
        }
        if let Some(calls) = calls {
            if calls.len() > 128
                || choice.get("finish_reason").and_then(Value::as_str) != Some("tool_calls")
            {
                return false;
            }
            let mut ids = std::collections::BTreeSet::new();
            for call in calls {
                let (Some(id), Some(name), Some(arguments)) = (
                    call.get("id").and_then(Value::as_str),
                    call.pointer("/function/name").and_then(Value::as_str),
                    call.pointer("/function/arguments").and_then(Value::as_str),
                ) else {
                    return false;
                };
                if call.get("type").and_then(Value::as_str) != Some("function")
                    || !ids.insert(id)
                    || !crate::structured_stream::valid_tool_call(id, name, arguments, &tool_names)
                {
                    return false;
                }
            }
        }
        let names: Vec<&str> = calls
            .into_iter()
            .flatten()
            .filter_map(|call| call.pointer("/function/name").and_then(Value::as_str))
            .collect();
        if message
            .get("refusal")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
            && !tool_selection.valid(&names)
        {
            return false;
        }
        // A validated function turn precedes the final structured text answer.
        if json_mode
            && calls.is_none()
            && message
                .get("refusal")
                .and_then(Value::as_str)
                .is_none_or(str::is_empty)
        {
            let Some(content) = message.get("content").and_then(Value::as_str) else {
                return false;
            };
            let Ok(value) = serde_json::from_str::<Value>(content) else {
                return false;
            };
            if schema_validator
                .as_ref()
                .is_some_and(|schema| !schema.is_valid(&value))
                || (schema_validator.is_none() && !value.is_object())
            {
                return false;
            }
        }
        true
    })
}

#[cfg(test)]
mod native_effort_tests {
    use super::*;

    #[test]
    fn generation_parameters_reject_invalid_values_without_changing_defaults() {
        for invalid in [
            json!({"temperature":-1}),
            json!({"temperature":2.1}),
            json!({"temperature":"1"}),
            json!({"top_p":1.01}),
            json!({"top_p":false}),
            json!({"frequency_penalty":-2.01}),
            json!({"presence_penalty":2.01}),
            json!({"max_tokens":0}),
            json!({"max_completion_tokens":-1}),
            json!({"max_tokens":1.5}),
            json!({"n":0}),
            json!({"seed":0.5}),
            json!({"max_tokens":u64::MAX}),
            json!({"max_tokens":1,"max_completion_tokens":2}),
            json!({"stream":"true"}),
            json!({"stream_options":true}),
            json!({"stream_options":{"include_usage":"true"}}),
        ] {
            assert!(validate_generation_parameters(&invalid).is_err());
        }
        for valid in [
            json!({}),
            json!({"temperature":0,"top_p":0,"frequency_penalty":-2}),
            json!({"temperature":2,"top_p":1,"presence_penalty":2}),
            json!({"max_tokens":1,"n":1,"seed":-1}),
            json!({"temperature":null,"max_tokens":null}),
            json!({"max_tokens":null,"max_completion_tokens":1}),
            json!({"stream":true,"stream_options":{"include_usage":true}}),
            json!({"stream_options":null}),
        ] {
            let original = valid.clone();
            assert!(validate_generation_parameters(&valid).is_ok());
            assert_eq!(valid, original);
        }
    }

    #[test]
    fn rejected_completion_usage_requires_complete_consistent_terminal_evidence() {
        let mut response = json!({"choices":[{"message":{"content":"invalid JSON"},"finish_reason":"stop"}],
            "usage":{"prompt_tokens":11,"completion_tokens":3,"total_tokens":14}});
        assert!(terminal_chat_envelope(&response));
        assert_eq!(reported_chat_usage(&response), Some((11, 3)));
        // Non-matching total_tokens (e.g. providers counting reasoning/cache tokens differently)
        // still yields valid prompt/completion usage instead of breaking billing.
        response["usage"] = json!({"prompt_tokens":11,"completion_tokens":3,"total_tokens":99});
        assert_eq!(reported_chat_usage(&response), Some((11, 3)));
        for invalid in [
            json!({"prompt_tokens":11}),
            json!({"prompt_tokens":-1,"completion_tokens":3}),
            json!({"prompt_tokens":11,"completion_tokens":1.5}),
            json!({"prompt_tokens":u64::MAX,"completion_tokens":1}),
        ] {
            response["usage"] = invalid;
            assert!(reported_chat_usage(&response).is_none());
        }
        response["choices"][0]["finish_reason"] = Value::Null;
        assert!(!terminal_chat_envelope(&response));
        response["choices"] = json!([]);
        assert!(!terminal_chat_envelope(&response));
        response["choices"] = json!([{"message":{},"finish_reason":"stop"}]);
        response["error"] = json!({"message":"upstream failure"});
        assert!(!terminal_chat_envelope(&response));
    }

    #[test]
    fn structured_output_enforces_schema_and_object_semantics() {
        let request = json!({"response_format":{"type":"json_schema","json_schema":{
            "name":"status","strict":true,"schema":{
                "$defs":{"status":{"type":"string","enum":["ok"]}},
                "type":"object","properties":{"status":{"$ref":"#/$defs/status"}},
                "required":["status"],"additionalProperties":false
            }
        }}});
        let response = |content: &str| json!({"choices":[{"message":{"content":content}}]});
        assert!(valid_chat_completion_features(
            &response(r#"{"status":"ok"}"#),
            &request
        ));
        for invalid in [
            r#"{}"#,
            r#"{"status":"bad"}"#,
            r#"{"status":1}"#,
            r#"{"status":"ok","extra":true}"#,
            "null",
            "[]",
            "not JSON",
        ] {
            assert!(!valid_chat_completion_features(
                &response(invalid),
                &request
            ));
        }
        let object_request = json!({"response_format":{"type":"json_object"}});
        assert!(valid_chat_completion_features(
            &response("{}"),
            &object_request
        ));
        for invalid in ["[]", "null", "42", "true", r#""text""#] {
            assert!(!valid_chat_completion_features(
                &response(invalid),
                &object_request
            ));
        }
        let mut refusal = response("not JSON");
        refusal["choices"][0]["message"]["refusal"] = json!("Unable to comply");
        assert!(valid_chat_completion_features(&refusal, &request));
        refusal["choices"][0]["message"]["refusal"] = json!("");
        assert!(!valid_chat_completion_features(&refusal, &request));
    }

    #[test]
    fn schema_compilation_is_offline_and_bounded() {
        for schema in [
            json!({"type":"not-a-type"}),
            json!({"$ref":"http://127.0.0.1:9/private"}),
            json!({"$ref":"file:///private/schema.json"}),
            json!({"$ref":"missing.json"}),
            json!({"description":"x".repeat(65_536)}),
            json!({"enum":vec!["x"; 4096]}),
        ] {
            assert!(structured_schema_validator(&schema).is_err());
        }
        let mut deep = json!({"type":"string"});
        for _ in 0..33 {
            deep = json!({"properties":{"nested":deep}});
        }
        assert!(structured_schema_validator(&deep).is_err());
        let pattern =
            structured_schema_validator(&json!({"type":"string","pattern":"^ok$"})).unwrap();
        assert!(pattern.is_valid(&json!("ok")));
        assert!(!pattern.is_valid(&json!("wrong")));
    }

    #[test]
    fn native_routes_map_extended_parameters_and_reject_unknown_parameters() {
        for provider in ["anthropic", "bedrock"] {
            let rich = json!({
                "model": "explicit-model",
                "messages": [{"role": "user", "content": "test"}],
                "max_completion_tokens": 512,
                "reasoning": {"effort": "high"},
                "tools": [{
                    "type": "function",
                    "function": {
                        "name": "lookup",
                        "description": "Look up a fact",
                        "parameters": {"type": "object", "properties": {"q": {"type": "string"}}}
                    }
                }],
                "tool_choice": {"type": "function", "function": {"name": "lookup"}},
                "response_format": {
                    "type": "json_schema",
                    "json_schema": {
                        "name": "answer",
                        "schema": {"type": "object", "properties": {"ok": {"type": "boolean"}}}
                    }
                },
                "seed": 42,
                "user": "agent-user-1"
            });
            let mapped = map_native_chat_params(&rich, provider).expect("rich params must map");
            if provider == "anthropic" {
                assert_eq!(mapped["max_tokens"], 512);
                assert_eq!(
                    mapped["thinking"],
                    json!({"type": "enabled", "budget_tokens": 16384})
                );
                assert_eq!(mapped["tools"][0]["name"], "lookup");
                assert_eq!(
                    mapped["tool_choice"],
                    json!({"type": "tool", "name": "lookup"})
                );
                assert_eq!(mapped["output_config"]["format"]["type"], "json_schema");
                assert_eq!(mapped["metadata"]["user_id"], "agent-user-1");
            } else {
                assert_eq!(mapped["maxTokens"], 512);
                assert_eq!(
                    mapped["additionalModelRequestFields"]["thinking"],
                    json!({"type": "enabled", "budget_tokens": 16384})
                );
                assert_eq!(
                    mapped["toolConfig"]["tools"][0]["toolSpec"]["name"],
                    "lookup"
                );
                assert_eq!(
                    mapped["toolConfig"]["toolChoice"],
                    json!({"tool": {"name": "lookup"}})
                );
                assert_eq!(mapped["outputConfig"]["textFormat"]["type"], "json_schema");
            }
            assert!(!mapped.contains_key("seed"));

            let disabled = map_native_chat_params(
                &json!({
                    "model": "explicit-model",
                    "messages": [{"role": "user", "content": "test"}],
                    "reasoning": {"enabled": false}
                }),
                provider,
            )
            .expect("reasoning disable must map");
            if provider == "anthropic" {
                assert_eq!(disabled["thinking"], json!({"type": "disabled"}));
            } else {
                assert!(!disabled.contains_key("additionalModelRequestFields"));
            }

            // Unknown or unsupported parameters must still be rejected, never silently dropped.
            assert!(
                map_native_chat_params(
                    &json!({
                        "model": "explicit-model",
                        "messages": [{"role": "user", "content": "test"}],
                        "logit_bias": {"1": 10}
                    }),
                    provider
                )
                .is_err()
            );
            assert!(
                map_native_chat_params(
                    &json!({
                        "model": "explicit-model",
                        "messages": [{"role": "user", "content": "test"}],
                        "reasoning_effort": "bogus"
                    }),
                    provider
                )
                .is_err()
            );
        }
    }

    #[test]
    fn native_chat_usage_accepts_full_cache_hits_and_empty_completions_while_rejecting_missing_usage()
     {
        let missing = json!({
            "prompt_tokens": 0,
            "completion_tokens": 0,
            "total_tokens": 0,
            "prompt_tokens_details": {
                "text_tokens": 0,
                "cached_tokens": 0,
                "cache_creation_tokens": 0
            }
        });
        assert_eq!(validated_native_chat_usage(&missing), None);

        let full_cache_hit = json!({
            "prompt_tokens": 120,
            "completion_tokens": 0,
            "total_tokens": 120,
            "prompt_tokens_details": {
                "text_tokens": 0,
                "cached_tokens": 100,
                "cache_creation_tokens": 20
            }
        });
        let totals = validated_native_chat_usage(&full_cache_hit).expect("valid full cache hit");
        assert_eq!(totals, (120, 0));
        let categories =
            native_chat_token_categories(&full_cache_hit, totals).expect("token categories");
        assert_eq!(categories.cached_input_tokens, Some(100));
        assert_eq!(categories.cache_write_input_tokens, Some(20));
    }
}
