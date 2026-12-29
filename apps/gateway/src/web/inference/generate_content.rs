//! Native buffered GenerateContent. Transport, admission and accounting stay shared.
use super::common::*;
use crate::{error::ApiError, guardrails::input::Protocol, state::AppState};
use axum::{
    Json,
    extract::{Path, RawQuery, State},
    http::{HeaderMap, HeaderValue, header},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::atomic::Ordering, time::Duration};

/// ```openapi
/// {
///   "path": "/v1beta/models/{model_action}",
///   "method": "post",
///   "operation": {
///     "operationId": "generateContent",
///     "summary": "Generate native Gemini content or streamGenerateContent",
///     "x-niu-implementation": "implemented",
///     "x-niu-status": "Static or managed gemini routes supporting buffered :generateContent and streaming :streamGenerateContent (?alt=sse SSE or JSON array stream), client functionDeclarations/toolConfig, thinkingConfig, responseMimeType/responseSchema, and inlineData.",
///     "description": "Requires provider gemini with supports_generate_content enabled; streaming additionally requires supports_generate_content_streaming. model_action accepts {model}:generateContent or {model}:streamGenerateContent (both unencoded slash aliases such as google/gemini-2.5-pro:generateContent and URL-encoded slashes are supported). Streaming returns JSON array chunks by default or SSE when ?alt=sse is supplied; query ?key= is rejected (use Authorization: Bearer, x-niu-api-key, or x-goog-api-key). Supports client functionDeclarations (normalized offline schema checks) and toolConfig.functionCallingConfig (AUTO/ANY/NONE), thought and thoughtSignature pass-through, generationConfig.thinkingConfig, responseMimeType (application/json) with responseSchema/responseJsonSchema, and user inlineData (image/* or application/pdf) within the 32 MiB request limit. Total input accounting combines promptTokenCount and toolUsePromptTokenCount; total output equals totalTokenCount minus total input. Missing terminal evidence or mid-stream interruptions retain holds and uncertainty.",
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
///         "name": "model_action",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "example": "fast:generateContent"
///         }
///       },
///       {
///         "name": "alt",
///         "in": "query",
///         "required": false,
///         "description": "Use alt=sse with :streamGenerateContent to receive text/event-stream instead of a JSON array stream. Unsupported on :generateContent.",
///         "schema": {
///           "type": "string",
///           "enum": [
///             "sse"
///           ]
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
///               "contents"
///             ],
///             "properties": {
///               "contents": {
///                 "type": "array",
///                 "minItems": 1,
///                 "maxItems": 256,
///                 "items": {
///                   "type": "object",
///                   "additionalProperties": false,
///                   "required": [
///                     "parts"
///                   ],
///                   "properties": {
///                     "role": {
///                       "type": "string",
///                       "enum": [
///                         "user",
///                         "model"
///                       ]
///                     },
///                     "parts": {
///                       "type": "array",
///                       "minItems": 1,
///                       "maxItems": 128,
///                       "items": {
///                         "type": "object"
///                       }
///                     }
///                   }
///                 }
///               },
///               "systemInstruction": {
///                 "type": "object",
///                 "additionalProperties": false,
///                 "required": [
///                   "parts"
///                 ],
///                 "properties": {
///                   "role": {
///                     "type": "string",
///                     "enum": [
///                       "user",
///                       "system"
///                     ]
///                   },
///                   "parts": {
///                     "type": "array",
///                     "minItems": 1,
///                     "maxItems": 128,
///                     "items": {
///                       "type": "object",
///                       "additionalProperties": false,
///                       "required": [
///                         "text"
///                       ],
///                       "properties": {
///                         "text": {
///                           "type": "string"
///                         }
///                       }
///                     }
///                   }
///                 }
///               },
///               "tools": {
///                 "type": "array",
///                 "minItems": 1,
///                 "maxItems": 16,
///                 "items": {
///                   "type": "object"
///                 }
///               },
///               "toolConfig": {
///                 "type": "object"
///               },
///               "generationConfig": {
///                 "type": "object",
///                 "additionalProperties": false,
///                 "properties": {
///                   "maxOutputTokens": {
///                     "type": "integer",
///                     "minimum": 1,
///                     "maximum": 1000000
///                   },
///                   "candidateCount": {
///                     "type": "integer",
///                     "enum": [
///                       1
///                     ]
///                   },
///                   "temperature": {
///                     "type": "number",
///                     "minimum": 0,
///                     "maximum": 2
///                   },
///                   "topP": {
///                     "type": "number",
///                     "minimum": 0,
///                     "maximum": 1
///                   },
///                   "topK": {
///                     "type": "integer",
///                     "minimum": 1,
///                     "maximum": 10000
///                   },
///                   "seed": {
///                     "type": "integer"
///                   },
///                   "presencePenalty": {
///                     "type": "number",
///                     "minimum": -2,
///                     "maximum": 2
///                   },
///                   "frequencyPenalty": {
///                     "type": "number",
///                     "minimum": -2,
///                     "maximum": 2
///                   },
///                   "stopSequences": {
///                     "type": "array",
///                     "maxItems": 5,
///                     "items": {
///                       "type": "string",
///                       "minLength": 1,
///                       "maxLength": 512
///                     }
///                   },
///                   "thinkingConfig": {
///                     "type": "object"
///                   },
///                   "responseMimeType": {
///                     "type": "string",
///                     "enum": [
///                       "text/plain",
///                       "application/json"
///                     ]
///                   },
///                   "responseSchema": {
///                     "type": "object"
///                   },
///                   "responseJsonSchema": {
///                     "type": "object"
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
///         "description": "Projected native text result. Reported usage does not prove a settled charge.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "candidates",
///                 "usageMetadata",
///                 "modelVersion"
///               ],
///               "properties": {
///                 "modelVersion": {
///                   "type": "string",
///                   "description": "Niu public model alias, not an upstream version guarantee."
///                 },
///                 "responseId": {
///                   "type": "string"
///                 },
///                 "candidates": {
///                   "type": "array",
///                   "minItems": 1,
///                   "maxItems": 1,
///                   "items": {
///                     "type": "object",
///                     "required": [
///                       "index",
///                       "content",
///                       "finishReason"
///                     ],
///                     "properties": {
///                       "index": {
///                         "type": "integer",
///                         "enum": [
///                           0
///                         ]
///                       },
///                       "content": {
///                         "type": "object",
///                         "required": [
///                           "role",
///                           "parts"
///                         ],
///                         "properties": {
///                           "role": {
///                             "type": "string",
///                             "enum": [
///                               "model"
///                             ]
///                           },
///                           "parts": {
///                             "type": "array",
///                             "items": {
///                               "type": "object",
///                               "additionalProperties": true
///                             }
///                           }
///                         }
///                       },
///                       "finishReason": {
///                         "type": "string",
///                         "enum": [
///                           "STOP",
///                           "MAX_TOKENS",
///                           "SAFETY",
///                           "RECITATION",
///                           "BLOCKLIST",
///                           "PROHIBITED_CONTENT",
///                           "SPII"
///                         ]
///                       }
///                     }
///                   }
///                 },
///                 "usageMetadata": {
///                   "type": "object",
///                   "properties": {
///                     "promptTokenCount": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 0
///                     },
///                     "toolUsePromptTokenCount": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 0
///                     },
///                     "candidatesTokenCount": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 0
///                     },
///                     "totalTokenCount": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 0
///                     },
///                     "cachedContentTokenCount": {
///                       "type": [
///                         "integer",
///                         "null"
///                       ],
///                       "minimum": 0
///                     },
///                     "thoughtsTokenCount": {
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
///               "type": "string"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid or unsupported text document",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Niu authentication required",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "402": {
///         "description": "Insufficient capacity",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "403": {
///         "description": "Scope or policy denial",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "404": {
///         "description": "Unavailable model",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "413": {
///         "description": "Body exceeds 32 MiB",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "422": {
///         "description": "Unsupported configured token category pricing",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "429": {
///         "description": "Key or workspace limit",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "501": {
///         "description": "Unsupported action or undeclared native route",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "502": {
///         "description": "Sanitized upstream or output failure",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "503": {
///         "description": "Unavailable service",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "error"
///               ],
///               "properties": {
///                 "error": {
///                   "type": "object",
///                   "required": [
///                     "code",
///                     "status",
///                     "message"
///                   ],
///                   "properties": {
///                     "code": {
///                       "type": "integer"
///                     },
///                     "status": {
///                       "type": "string"
///                     },
///                     "message": {
///                       "type": "string"
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       }
///     }
///   }
/// }
/// ```
pub(in crate::web) async fn generate_content(
    State(state): State<AppState>,
    Path(action): Path<String>,
    RawQuery(raw_query): RawQuery,
    headers: HeaderMap,
    input: Result<Json<Value>, axum::extract::rejection::JsonRejection>,
) -> Response {
    let result = match input {
        Ok(Json(body)) => execute(&state, &headers, &action, raw_query.as_deref(), body).await,
        Err(rejection) if rejection.status() == axum::http::StatusCode::PAYLOAD_TOO_LARGE => {
            Err(ApiError::request_too_large())
        }
        Err(_) => Err(ApiError::invalid_request(
            "Expected a bounded GenerateContent JSON request",
        )),
    };
    let response = result.unwrap_or_else(IntoResponse::into_response);
    if response.status().is_success() {
        return response;
    }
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
        .unwrap_or("GenerateContent request failed");
    let status = match parts.status.as_u16() {
        400 | 413 | 422 => "INVALID_ARGUMENT",
        401 => "UNAUTHENTICATED",
        403 => "PERMISSION_DENIED",
        404 => "NOT_FOUND",
        402 | 429 => "RESOURCE_EXHAUSTED",
        501 => "UNIMPLEMENTED",
        503 => "UNAVAILABLE",
        _ => "INTERNAL",
    };
    let body = json!({"error":{"code":parts.status.as_u16(),"status":status,"message":message}});
    Response::from_parts(parts, axum::body::Body::from(body.to_string()))
}

struct ValidatedGenerateContentRequest {
    bound: Option<i64>,
    has_tools: bool,
    has_tool_history: bool,
    has_structured_output: bool,
    has_reasoning: bool,
    has_image: bool,
    validator: crate::streaming::GenerateContentOutputValidator,
}

async fn execute(
    state: &AppState,
    headers: &HeaderMap,
    action: &str,
    raw_query: Option<&str>,
    mut body: Value,
) -> Result<Response, ApiError> {
    let _in_flight = state.track_inference();
    let principal = state
        .authorize_invocation_headers(headers, "content")
        .await?;
    let action = action.strip_prefix('/').unwrap_or(action);
    let (selected_raw, streaming) = if let Some(model) = action.strip_suffix(":generateContent") {
        (model, false)
    } else if let Some(model) = action.strip_suffix(":streamGenerateContent") {
        (model, true)
    } else {
        return Err(ApiError::unsupported_message(
            "Only generateContent and streamGenerateContent actions are supported",
        ));
    };
    if selected_raw.is_empty()
        || selected_raw.len() > 200
        || selected_raw.starts_with('/')
        || selected_raw.ends_with('/')
        || selected_raw.contains("//")
        || selected_raw.split('/').any(|seg| seg == "." || seg == "..")
        || selected_raw.contains(':')
        || selected_raw.chars().any(char::is_control)
    {
        return Err(ApiError::invalid_request(
            "Invalid GenerateContent model name",
        ));
    }
    let sse = match raw_query {
        None | Some("") => false,
        Some("alt=sse") if streaming => true,
        _ => {
            return Err(ApiError::invalid_request(
                "Unsupported query parameter; pass API keys in headers and use ?alt=sse only with :streamGenerateContent",
            ));
        }
    };
    let mut selected_model = selected_raw.to_owned();
    let mut traits = crate::routing_traits::extract(Protocol::GenerateContent, &body);
    traits.streaming = streaming;
    crate::routing_traits::require_supported(Protocol::GenerateContent, &traits)?;
    let _validated = validate(&body)?;
    if !selected_model.starts_with("pool/") && !principal.allows_model(&selected_model) {
        return Err(ApiError::not_found());
    }
    let requirements = traits.requirements(
        Some(principal.scope().project_id),
        Protocol::GenerateContent,
    );
    let mut selection = crate::web::workspace_pools::select_for_request(
        state,
        &principal,
        &mut selected_model,
        &mut body,
        Protocol::GenerateContent,
        &requirements,
        headers,
    )
    .await?;
    let fallbacks = selection
        .as_ref()
        .map(|s| s.fallback_candidates.clone())
        .unwrap_or_default();
    let (final_model, result) = super::retry::execute_with_extra_and_fallbacks(
        state.clone(),
        principal,
        headers.clone(),
        body,
        selected_model,
        Protocol::GenerateContent,
        Some(requirements),
        true,
        super::retry::ProtocolExtra {
            generate_content_streaming: streaming,
            generate_content_sse: sse,
            ..Default::default()
        },
        fallbacks,
    )
    .await;
    if let Some(ref mut selection) = selection {
        selection.selected_model = final_model;
    }
    if let Some(selection) = selection {
        crate::web::workspace_pools::finish_selection(state, selection, result).await
    } else {
        result
    }
}

pub(super) async fn execute_generate_content_attempt(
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
    let sse = extra.generate_content_sse;
    let mut validated = validate(&body)?;
    let model = &resolved.model;
    if model.provider != "gemini" || !model.supports_generate_content {
        return Err(ApiError::unsupported_message(
            "This route does not declare native GenerateContent support",
        ));
    }
    if streaming && !model.supports_generate_content_streaming {
        return Err(ApiError::unsupported_message(
            "This route does not declare streaming GenerateContent support",
        ));
    }
    if (validated.has_tools || validated.has_tool_history) && !model.supports_tool_calls {
        return Err(ApiError::unsupported_message(
            "This route does not declare function tool support",
        ));
    }
    if streaming && validated.has_tools && !model.supports_streaming_tool_calls {
        return Err(ApiError::unsupported_message(
            "This route does not declare streaming tool support",
        ));
    }
    if validated.has_structured_output && !model.supports_structured_output {
        return Err(ApiError::unsupported_message(
            "This route does not declare structured JSON output support",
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
    // A native model ID is one path segment, never an endpoint supplied by a client.
    if model.upstream_model.is_empty()
        || !model
            .upstream_model
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    {
        return Err(ApiError::unsupported_message(
            "This route has an unsupported native Gemini model ID",
        ));
    }
    let snapshot = inspect_request_input_with_prefetched(
        state,
        principal,
        public_model,
        model,
        Protocol::GenerateContent,
        &mut body,
        prefetched_guardrails,
    )
    .await?;
    if snapshot.input_outcome.as_deref() == Some("redacted") {
        validated = validate(&body)?;
    }
    let caller_completion_bound = validated.bound;
    if let Some(price) = &model.pricing {
        apply_priced_bounds(
            &mut body,
            &mut validated,
            price,
            model.effective_max_output_tokens(),
        )?;
    }
    let client_timeout = Duration::from_secs(state.config.server.request_timeout_seconds);
    let base = model
        .endpoint_base()
        .ok_or_else(ApiError::unavailable)?
        .trim_end_matches('/');
    let endpoint = if !streaming {
        format!("{base}/models/{}:generateContent", model.upstream_model)
    } else {
        format!(
            "{base}/models/{}:streamGenerateContent",
            model.upstream_model
        )
    };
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
            completion_bound: caller_completion_bound,
            task_id: task_id.as_deref(),
            snapshot,
            request_body: &body,
            protocol: Protocol::GenerateContent,
        },
        retry,
    )
    .await?;
    let stream_output_policy = if streaming {
        dispatch.buffered_stream_policy(state)?
    } else {
        None
    };
    let timeout = deadline
        .saturating_duration_since(std::time::Instant::now())
        .min(timeout);
    let mut validator = validated.validator;
    validator.google_proto_usage = matches!(
        base,
        "https://generativelanguage.googleapis.com/v1beta"
            | "https://generativelanguage.googleapis.com/v1"
    ) && body.get("cachedContent").is_none()
        && body.get("cached_content").is_none();
    let usage_attempt = state.usage.begin();
    let result = async {
        let mut request = client
            .post(endpoint)
            .header("x-goog-api-key", &resolved.api_key)
            .header(
                header::ACCEPT,
                if sse {
                    "text/event-stream"
                } else {
                    "application/json"
                },
            );
        if !streaming {
            request = request.timeout(timeout);
        }
        if sse {
            request = request.query(&[("alt", "sse")]);
        }
        let response = request
            .json(&body)
            .send()
            .await
            .map_err(|error| ApiError::upstream_transport(&error))?;
        if !response.status().is_success() {
            return Err(provider_rejection(response).await);
        }
        if streaming {
            let ct_ok = response
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.split(';').next())
                .is_some_and(|v| {
                    let mime = v.trim();
                    if sse {
                        mime.eq_ignore_ascii_case("text/event-stream")
                    } else {
                        mime.eq_ignore_ascii_case("application/json")
                    }
                });
            if !ct_ok {
                return Err(ApiError::upstream_invalid_response());
            }
            let mut stream_response =
                Response::new(crate::streaming::tracked_generate_content_body(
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
                    validator,
                    sse,
                    stream_output_policy,
                ));
            stream_response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(if sse {
                    "text/event-stream"
                } else {
                    "application/json; charset=utf-8"
                }),
            );
            stream_response.headers_mut().insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-cache, no-transform"),
            );
            stream_response.headers_mut().insert(
                "x-niu-model",
                HeaderValue::from_str(public_model)
                    .map_err(|_| ApiError::invalid_request("Invalid model alias"))?,
            );
            return Ok(ProviderResponse {
                response: stream_response,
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
        let (mut response, modality_details) = normalize(value, public_model, &validator)?;
        if !modality_details.is_empty() {
            response.response.extensions_mut().insert(modality_details);
        }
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

fn validate(body: &Value) -> Result<ValidatedGenerateContentRequest, ApiError> {
    let invalid = || ApiError::invalid_request("Unsupported or invalid GenerateContent request");
    let object = body.as_object().ok_or_else(invalid)?;
    for (forbidden, msg) in [
        (
            "api_base",
            "GenerateContent field 'api_base' is not allowed",
        ),
        ("api_key", "GenerateContent field 'api_key' is not allowed"),
        (
            "upstream_url",
            "GenerateContent field 'upstream_url' is not allowed",
        ),
        (
            "endpoint",
            "GenerateContent field 'endpoint' is not allowed",
        ),
        (
            "provider_url",
            "GenerateContent field 'provider_url' is not allowed",
        ),
    ] {
        if object.contains_key(forbidden) {
            return Err(ApiError::invalid_request(msg));
        }
    }

    let mut validator = crate::streaming::GenerateContentOutputValidator::default();
    let has_tools = if let Some(tools_val) = object.get("tools") {
        let groups = tools_val
            .as_array()
            .filter(|g| g.len() <= 64)
            .ok_or_else(invalid)?;
        if groups.is_empty() {
            false
        } else {
            let mut total_decls = 0usize;
            for group in groups {
                let group_obj = group.as_object().ok_or_else(invalid)?;
                if let Some(decls_val) = group_obj.get("functionDeclarations") {
                    let decls = decls_val.as_array().ok_or_else(invalid)?;
                    total_decls = total_decls.saturating_add(decls.len());
                    if total_decls > 512 {
                        return Err(invalid());
                    }
                    for decl in decls {
                        let decl_obj = decl.as_object().ok_or_else(invalid)?;
                        let name = decl_obj
                            .get("name")
                            .and_then(Value::as_str)
                            .filter(|n| !n.is_empty() && n.len() <= 256)
                            .ok_or_else(invalid)?;
                        if decl_obj
                            .get("description")
                            .is_some_and(|v| !v.is_null() && !v.is_string())
                        {
                            return Err(invalid());
                        }
                        if decl_obj
                            .get("parameters")
                            .is_some_and(|v| !v.is_null() && !v.is_object())
                            || decl_obj
                                .get("parametersJsonSchema")
                                .is_some_and(|v| !v.is_null() && !v.is_object())
                        {
                            return Err(invalid());
                        }
                        validator.tools.insert(name.to_owned(), None);
                    }
                }
            }
            true
        }
    } else {
        false
    };

    if let Some(tool_config) = object.get("toolConfig").filter(|v| !v.is_null()) {
        let tc_obj = tool_config.as_object().ok_or_else(invalid)?;
        if let Some(fc_val) = tc_obj.get("functionCallingConfig").filter(|v| !v.is_null()) {
            let fc_obj = fc_val.as_object().ok_or_else(invalid)?;
            let mode = fc_obj.get("mode").and_then(Value::as_str);
            match mode {
                None | Some("AUTO") | Some("VALIDATED") => {}
                Some("ANY") => validator.require_tool_call = true,
                Some("NONE") => validator.forbid_tool_call = true,
                Some(other) if !other.is_empty() && other.len() <= 64 => {}
                _ => return Err(invalid()),
            }
            if let Some(allowed) = fc_obj.get("allowedFunctionNames").filter(|v| !v.is_null()) {
                let names = allowed
                    .as_array()
                    .filter(|v| v.len() <= 512)
                    .ok_or_else(invalid)?;
                let mut set = BTreeSet::new();
                for item in names {
                    let n = item
                        .as_str()
                        .filter(|n| !n.is_empty() && n.len() <= 256)
                        .ok_or_else(invalid)?;
                    set.insert(n.to_owned());
                }
                validator.allowed_tools = Some(set);
            }
        }
    }

    if let Some(sys) = object.get("systemInstruction").filter(|v| !v.is_null()) {
        let sys_obj = sys.as_object().ok_or_else(invalid)?;
        if sys_obj
            .get("role")
            .is_some_and(|r| !r.is_null() && !r.is_string())
        {
            return Err(invalid());
        }
        let parts = sys_obj
            .get("parts")
            .and_then(Value::as_array)
            .filter(|v| !v.is_empty() && v.len() <= 2048)
            .ok_or_else(invalid)?;
        for part in parts {
            if !part.is_object() {
                return Err(invalid());
            }
        }
    }

    let contents = object
        .get("contents")
        .and_then(Value::as_array)
        .filter(|v| !v.is_empty() && v.len() <= 8192)
        .ok_or_else(invalid)?;
    let mut has_image = false;
    let mut has_tool_history = false;
    for content in contents {
        let cobj = content.as_object().ok_or_else(invalid)?;
        if let Some(role_val) = cobj.get("role").filter(|v| !v.is_null())
            && role_val.as_str().is_none_or(str::is_empty)
        {
            return Err(invalid());
        }
        let parts = cobj
            .get("parts")
            .and_then(Value::as_array)
            .filter(|v| !v.is_empty() && v.len() <= 2048)
            .ok_or_else(invalid)?;
        for part in parts {
            let pobj = part.as_object().ok_or_else(invalid)?;
            if let Some(call) = pobj.get("functionCall").filter(|v| !v.is_null()) {
                let call_obj = call.as_object().ok_or_else(invalid)?;
                if call_obj
                    .get("name")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    return Err(invalid());
                }
                has_tool_history = true;
            } else if let Some(resp) = pobj.get("functionResponse").filter(|v| !v.is_null()) {
                let resp_obj = resp.as_object().ok_or_else(invalid)?;
                if resp_obj
                    .get("name")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    return Err(invalid());
                }
                has_tool_history = true;
            } else if let Some(inline) = pobj
                .get("inlineData")
                .or_else(|| pobj.get("inline_data"))
                .filter(|v| !v.is_null())
            {
                let inline_obj = inline.as_object().ok_or_else(invalid)?;
                let mime = inline_obj
                    .get("mimeType")
                    .or_else(|| inline_obj.get("mime_type"))
                    .and_then(Value::as_str)
                    .filter(|m| !m.is_empty() && m.len() <= 128)
                    .ok_or_else(invalid)?;
                if !inline_obj
                    .get("data")
                    .and_then(Value::as_str)
                    .is_some_and(|d| {
                        crate::native_messages_tools::valid_base64_payload(d, 32 * 1024 * 1024)
                    })
                {
                    return Err(invalid());
                }
                if mime.starts_with("image/") {
                    has_image = true;
                }
            } else if let Some(file_data) = pobj
                .get("fileData")
                .or_else(|| pobj.get("file_data"))
                .filter(|v| !v.is_null())
            {
                let file_obj = file_data.as_object().ok_or_else(invalid)?;
                if let Some(mime) = file_obj
                    .get("mimeType")
                    .or_else(|| file_obj.get("mime_type"))
                    .and_then(Value::as_str)
                    && mime.starts_with("image/")
                {
                    has_image = true;
                }
            }
        }
    }

    let mut bound = None;
    let mut has_structured_output = false;
    let mut has_reasoning = false;
    if let Some(config_val) = object.get("generationConfig").filter(|v| !v.is_null()) {
        let config = config_val.as_object().ok_or_else(invalid)?;
        if let Some(max_out) = config.get("maxOutputTokens").filter(|v| !v.is_null()) {
            let b = max_out
                .as_i64()
                .filter(|v| (1..=1_000_000).contains(v))
                .ok_or_else(invalid)?;
            bound = Some(b);
        }
        if config
            .get("candidateCount")
            .filter(|v| !v.is_null())
            .is_some_and(|v| v.as_u64().is_none_or(|n| !(1..=8).contains(&n)))
        {
            return Err(invalid());
        }
        for (field, maximum) in [("temperature", 2.0), ("topP", 1.0)] {
            if config.get(field).filter(|v| !v.is_null()).is_some_and(|v| {
                !v.as_f64()
                    .is_some_and(|n| n.is_finite() && (0.0..=maximum).contains(&n))
            }) {
                return Err(invalid());
            }
        }
        for penalty in ["presencePenalty", "frequencyPenalty"] {
            if config
                .get(penalty)
                .filter(|v| !v.is_null())
                .is_some_and(|v| {
                    !v.as_f64()
                        .is_some_and(|n| n.is_finite() && (-2.0..=2.0).contains(&n))
                })
            {
                return Err(invalid());
            }
        }
        if config
            .get("seed")
            .filter(|v| !v.is_null())
            .is_some_and(|v| v.as_i64().is_none())
            || config
                .get("topK")
                .filter(|v| !v.is_null())
                .is_some_and(|v| !v.as_u64().is_some_and(|n| (1..=100_000).contains(&n)))
            || config
                .get("stopSequences")
                .filter(|v| !v.is_null())
                .is_some_and(|v| {
                    !v.as_array().is_some_and(|items| {
                        items.len() <= 64
                            && items.iter().all(|s| {
                                s.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 4096)
                            })
                    })
                })
        {
            return Err(invalid());
        }
        if let Some(thinking) = config.get("thinkingConfig").filter(|v| !v.is_null()) {
            let tc = thinking.as_object().ok_or_else(invalid)?;
            if tc
                .get("includeThoughts")
                .filter(|v| !v.is_null())
                .is_some_and(|v| !v.is_boolean())
                || tc
                    .get("thinkingBudget")
                    .filter(|v| !v.is_null())
                    .is_some_and(|v| v.as_i64().is_none_or(|b| !(-1..=10_000_000).contains(&b)))
                || tc
                    .get("thinkingLevel")
                    .filter(|v| !v.is_null())
                    .is_some_and(|v| v.as_str().is_none_or(|s| s.is_empty() || s.len() > 64))
            {
                return Err(invalid());
            }
            let disabled = tc.get("thinkingBudget").and_then(Value::as_i64) == Some(0)
                || tc
                    .get("thinkingLevel")
                    .and_then(Value::as_str)
                    .is_some_and(|lvl| lvl.eq_ignore_ascii_case("NONE"));
            if !disabled || tc.get("includeThoughts").and_then(Value::as_bool) == Some(true) {
                has_reasoning = true;
            }
        }
        if let Some(mime_val) = config.get("responseMimeType").filter(|v| !v.is_null()) {
            let mime = mime_val
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 128)
                .ok_or_else(invalid)?;
            if mime == "application/json" {
                validator.json_mode = true;
                has_structured_output = true;
            }
        }
        if config
            .get("responseSchema")
            .filter(|v| !v.is_null())
            .is_some_and(|v| !v.is_object())
            || config
                .get("responseJsonSchema")
                .filter(|v| !v.is_null())
                .is_some_and(|v| !v.is_object())
        {
            return Err(invalid());
        }
        if config.get("responseSchema").is_some_and(|v| !v.is_null())
            || config
                .get("responseJsonSchema")
                .is_some_and(|v| !v.is_null())
        {
            has_structured_output = true;
        }
    }

    const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
    if crate::inference_schema::json_serialized_len_within(body, MAX_BODY_BYTES).is_err() {
        return Err(ApiError::request_too_large());
    }

    Ok(ValidatedGenerateContentRequest {
        bound,
        has_tools,
        has_tool_history,
        has_structured_output,
        has_reasoning,
        has_image,
        validator,
    })
}

fn normalize(
    value: Value,
    public_model: &str,
    validator: &crate::streaming::GenerateContentOutputValidator,
) -> Result<(ProviderResponse, Vec<niu_storage::ModalityTokenDetail>), ApiError> {
    let invalid = ApiError::upstream_invalid_response;
    let projected = crate::streaming::sanitize_buffered_response(&value, public_model, validator);
    if !projected.valid {
        return Err(invalid());
    }
    Ok((
        ProviderResponse {
            response: buffered_json_response(projected.sanitized),
            completed: true,
            usage: projected.usage,
            token_categories: projected.token_categories,
            provider_model: projected.provider_model,
            finish_reasons: projected.finish_reasons,
        },
        projected.modality_details,
    ))
}

fn apply_priced_bounds(
    body: &mut Value,
    validated: &mut ValidatedGenerateContentRequest,
    price: &crate::config::RoutePricing,
    effective_max_output: i64,
) -> Result<(), ApiError> {
    let object = body
        .as_object()
        .ok_or_else(|| ApiError::invalid_request("Expected a JSON object"))?;
    let estimated_input = crate::prompt_size::PromptSize::measure(
        object,
        crate::guardrails::input::Protocol::GenerateContent,
    )
    .input_tokens();
    if price.max_input_tokens <= 0 || estimated_input > price.max_input_tokens as usize {
        return Err(ApiError::invalid_request(
            "GenerateContent exceeds the route's estimated input or configured output limit",
        ));
    }
    if validated.bound.is_none() {
        let remaining_context = price
            .max_input_tokens
            .saturating_sub(i64::try_from(estimated_input).unwrap_or(i64::MAX))
            .max(1);
        let default_output = effective_max_output.min(remaining_context);
        if let Some(object) = body.as_object_mut() {
            if !object.get("generationConfig").is_some_and(Value::is_object) {
                object.insert("generationConfig".into(), json!({}));
            }
            if let Some(cfg_obj) = object
                .get_mut("generationConfig")
                .and_then(Value::as_object_mut)
            {
                cfg_obj.insert("maxOutputTokens".into(), json!(default_output));
            }
        }
        validated.bound = Some(default_output);
    }
    let bound = validated.bound.unwrap_or(effective_max_output);
    if bound > effective_max_output {
        return Err(ApiError::invalid_request(
            "GenerateContent exceeds the route's estimated input or configured output limit",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_price(max_input_tokens: i64, max_output_tokens: i64) -> crate::config::RoutePricing {
        crate::config::RoutePricing {
            currency: "USD".into(),
            api_prompt_rate: 1_000_000,
            api_completion_rate: 2_000_000,
            cash_prompt_rate: 1_000_000,
            cash_completion_rate: 2_000_000,
            max_input_tokens,
            max_output_tokens: Some(max_output_tokens),
        }
    }

    #[test]
    fn priced_bounds_use_prompt_size_for_admission_and_default_output() {
        let price = test_price(31_744, 8_192);
        let mut body = json!({
            "contents": [{"role": "user", "parts": [{"text": "Reply 42."}]}],
            "tools": [{
                "functionDeclarations": [{
                    "name": "render_deck",
                    "description": "x".repeat(90_000),
                    "parameters": {"type": "OBJECT"}
                }]
            }]
        });
        let mut validated = validate(&body).unwrap();
        apply_priced_bounds(&mut body, &mut validated, &price, 8_192).unwrap();
        let injected = body["generationConfig"]["maxOutputTokens"]
            .as_i64()
            .unwrap();
        assert!(
            (1_500..8_192).contains(&injected),
            "default maxOutputTokens should be bounded by remaining context, got {injected}"
        );
        assert_eq!(validated.bound, Some(injected));

        // Inline binary payload (>1 MiB) stays within token admission limit.
        let large_png = "A".repeat(1_500_000);
        let mut media_body = json!({
            "contents": [{"role": "user", "parts": [
                {"text": "Describe"},
                {"inlineData": {"mimeType": "image/png", "data": large_png}}
            ]}],
            "generationConfig": null
        });
        let mut media_validated = validate(&media_body).unwrap();
        let small_price = test_price(4_096, 1_024);
        apply_priced_bounds(&mut media_body, &mut media_validated, &small_price, 1_024).unwrap();
        assert_eq!(media_body["generationConfig"]["maxOutputTokens"], 1_024);

        // Genuine over-limit text is refused before mutating generationConfig.
        let mut over = json!({
            "contents": [{"role": "user", "parts": [{"text": "a".repeat(120_000)}]}]
        });
        let mut over_validated = validate(&over).unwrap();
        assert!(apply_priced_bounds(&mut over, &mut over_validated, &price, 8_192).is_err());
        assert!(over.get("generationConfig").is_none());

        // Non-positive max_input_tokens refuses admission.
        let mut zero_body = json!({
            "contents": [{"role": "user", "parts": [{"text": "hi"}]}]
        });
        let mut zero_validated = validate(&zero_body).unwrap();
        assert!(
            apply_priced_bounds(
                &mut zero_body,
                &mut zero_validated,
                &test_price(0, 128),
                128
            )
            .is_err()
        );
    }
}
