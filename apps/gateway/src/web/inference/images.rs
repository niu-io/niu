//! OpenAI-compatible image generation endpoint (`POST /v1/images/generations`).
//!
//! Supported upstream transports:
//! - Chat-image models declaring both text and image outputs
//!   by bridging onto upstream `/chat/completions` with `modalities: ["image", "text"]`
//!   and translating returned `choices[0].message.images` into canonical OpenAI Images output.
//! - Native Gemini image-capable models (`adapter = "gemini"`)
//!   by bridging onto upstream `/models/{model}:generateContent` with `responseModalities: ["IMAGE", "TEXT"]`
//!   and translating returned `inlineData` parts into canonical OpenAI Images output.
//! - Image-only OpenRouter models via its native `/images` endpoint.
//! - Dedicated OpenAI-compatible `/images/generations` routes on non-OpenRouter Providers.
use std::{
    sync::atomic::Ordering,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::State,
    http::HeaderMap,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};

use super::{
    chat::model_supports_image_output_for_alias,
    common::*,
    priced_chat::{validate_aspect_ratio, validate_image_size},
};

/// ```openapi
/// {
///   "path": "/v1/images/generations",
///   "method": "post",
///   "operation": {
///     "operationId": "createImageGeneration",
///     "summary": "Generate images with an OpenAI-compatible, OpenRouter, or native Gemini image model",
///     "description": "Authorized under the chat invocation protocol so existing workspace API keys can invoke both Chat Completions image output and /v1/images/generations without key re-issuance. Image-only OpenRouter routes use /images. Multimodal chat-image routes are bridged transparently onto /chat/completions with modalities:['image','text'] and translated into the canonical OpenAI Images response shape; native Gemini image routes are bridged onto /models/{model}:generateContent with responseModalities:['IMAGE','TEXT']; dedicated OpenAI-compatible image routes forward directly to upstream /images/generations. Workspace model grants, IP policy, Guardrails input inspection, rate/concurrency/token limits, commercial response sanitization, and configured billing apply before dispatch.",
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
///         "description": "Request and sanitized customer response content is retained until 24 hours after the original request creation time by default. Send false (case-insensitive) to disable capture for this request; true or an omitted header retains content. Invalid values or repeated headers are rejected before inference.",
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
///       }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": {
///         "application/json": {
///           "schema": {
///             "$ref": "#/components/schemas/ImageGenerationRequest"
///           }
///         }
///       }
///     },
///     "responses": {
///       "200": {
///         "description": "Generated image payload(s) sanitized of upstream commercial metadata, with public model alias and optional reported usage.",
///         "headers": {
///           "x-niu-attempt-id": {
///             "description": "Niu attempt UUID, available once an attempt has been dispatched.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           },
///           "x-niu-operation-id": {
///             "description": "Niu operation UUID grouping the request execution.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         },
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/ImageGenerationResponse"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid request body, unsupported field, or out-of-range parameter."
///       },
///       "401": {
///         "description": "Missing or invalid gateway credentials."
///       },
///       "402": {
///         "description": "Insufficient balance or configured spending limit exceeded."
///       },
///       "403": {
///         "description": "Source IP, credential scope, or enforced Guardrails policy denies the request."
///       },
///       "404": {
///         "description": "Model alias does not exist or is unavailable to this key."
///       },
///       "409": {
///         "description": "Admission conflict before dispatch."
///       },
///       "413": {
///         "description": "Request body exceeds 32 MiB."
///       },
///       "422": {
///         "description": "Invalid JSON or unsupported token admission/pricing requirements."
///       },
///       "429": {
///         "description": "API key request, concurrency, or token rate limit exceeded."
///       },
///       "501": {
///         "description": "The selected model route does not declare image generation capability or uses an unsupported protocol."
///       },
///       "502": {
///         "description": "Provider request failed or returned an invalid image payload."
///       },
///       "503": {
///         "description": "Durable storage or configured route unavailable."
///       }
///     },
///     "x-niu-status": "Supports OpenRouter image-only routes via /images, chat-image routes via /chat/completions, native Gemini image routes via :generateContent, and dedicated OpenAI-compatible /images/generations routes. Direct routes forward provider extensions. Translated routes reject unknown fields before dispatch.",
///     "x-niu-implementation": "implemented"
///   },
///   "schemas": {
///     "ImageGenerationRequest": {
///       "type": "object",
///       "additionalProperties": true,
///       "required": [
///         "model",
///         "prompt"
///       ],
///       "properties": {
///         "model": {
///           "type": "string",
///           "minLength": 1
///         },
///         "prompt": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 32000
///         },
///         "n": {
///           "type": [
///             "integer",
///             "null"
///           ],
///           "minimum": 1,
///           "maximum": 4
///         },
///         "size": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "description": "Resolution preset ('0.5K', '1K', '2K', '4K', 'auto') or WxH dimensions (for example '1024x1024' or '1536x1024')."
///         },
///         "aspect_ratio": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "description": "Optional positive W:H aspect ratio such as '1:1', '16:9', or '9:16'."
///         },
///         "quality": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "style": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "response_format": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "output_format": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "background": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "user": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "maxLength": 512
///         },
///         "store": {
///           "type": [
///             "boolean",
///             "null"
///           ],
///           "const": false
///         }
///       }
///     },
///     "ImageGenerationResponse": {
///       "type": "object",
///       "required": [
///         "created",
///         "data"
///       ],
///       "properties": {
///         "created": {
///           "type": "integer"
///         },
///         "model": {
///           "type": "string"
///         },
///         "data": {
///           "type": "array",
///           "items": {
///             "type": "object",
///             "properties": {
///               "b64_json": {
///                 "type": "string"
///               },
///               "url": {
///                 "type": "string"
///               },
///               "revised_prompt": {
///                 "type": "string"
///               }
///             },
///             "additionalProperties": true
///           }
///         },
///         "usage": {
///           "type": "object",
///           "properties": {
///             "input_tokens": {
///               "type": "integer",
///               "minimum": 0
///             },
///             "output_tokens": {
///               "type": "integer",
///               "minimum": 0
///             },
///             "total_tokens": {
///               "type": "integer",
///               "minimum": 0
///             }
///           },
///           "additionalProperties": true
///         }
///       },
///       "additionalProperties": true
///     }
///   }
/// }
/// ```
pub(in crate::web) async fn images(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Response, ApiError> {
    let deadline = std::time::Instant::now()
        + Duration::from_secs(state.config.server.request_timeout_seconds);
    crate::filter_coordinator::run_to_end_non_stream(
        state.diagnostic_writes.clone(),
        deadline,
        execute_images(state, headers, body),
    )
    .await
}

async fn execute_images(
    state: AppState,
    headers: HeaderMap,
    mut body: Value,
) -> Result<Response, ApiError> {
    let _in_flight = state.track_inference();
    let principal = state.authorize_invocation_headers(&headers, "chat").await?;
    let validated = validate_image_generation_request(&mut body)?;
    let mut public_model = validated.model.clone();
    if !public_model.starts_with("pool/") && !principal.allows_model(&public_model) {
        return Err(ApiError::not_found());
    }
    let requirements = crate::config::ModelRequirements {
        project_id: Some(principal.scope().project_id),
        image_output: true,
        ..Default::default()
    };
    let mut synthetic_chat = json!({
        "model": public_model,
        "messages": [{ "role": "user", "content": validated.prompt }],
        "max_completion_tokens": 4096
    });
    let selection = crate::web::workspace_pools::select_for_request(
        &state,
        &principal,
        &mut public_model,
        &mut synthetic_chat,
        crate::guardrails::input::Protocol::Chat,
        &requirements,
        &headers,
    )
    .await?;

    let result = async {
        let resolved = match crate::vendors::resolve_scoped_model(
            &state,
            principal.scope().organization_id,
            &public_model,
            crate::guardrails::input::Protocol::Chat,
            Some(&requirements),
        )
        .await
        {
            Ok(resolved) => resolved,
            Err(chat_err) => match crate::vendors::resolve_scoped_model(
                &state,
                principal.scope().organization_id,
                &public_model,
                crate::guardrails::input::Protocol::GenerateContent,
                Some(&requirements),
            )
            .await
            {
                Ok(resolved) => resolved,
                Err(_) => return Err(chat_err),
            },
        };
        let model = &resolved.model;

        // Apply the same workspace input policy as the equivalent chat call.
        crate::admin::filters::reload_runtime(&state).await?;
        let filtered=state.filter_coordinator.pre_dispatch(
            principal.scope(),principal.key_id(),uuid::Uuid::new_v4(),
            crate::guardrails::input::Protocol::Chat,&public_model,
            synthetic_chat,state.enterprise.as_deref().map(|e|e.hooks.as_ref()),
        ).await;
        if filtered.deny.is_some(){return Err(ApiError::guardrail_denied());}
        let mut synthetic_chat=filtered.body;
        // Inspect prompt through Niu's shared Guardrails input pipeline; propagate any redaction.
        let inspected_snapshot = inspect_request_input(
            &state,
            &principal,
            &public_model,
            model,
            crate::guardrails::input::Protocol::Chat,
            &mut synthetic_chat,
        )
        .await?;
        let effective_prompt = synthetic_chat
            .pointer("/messages/0/content")
            .and_then(Value::as_str)
            .unwrap_or(&validated.prompt)
            .to_owned();
        if let Some(obj) = body.as_object_mut() {
            obj.insert("prompt".to_owned(), Value::String(effective_prompt.clone()));
            obj.insert("model".to_owned(), Value::String(public_model.clone()));
        }

        let is_gemini_native = model.provider == "gemini" && model.supports_generate_content;
        if (!model.protocol().is_openai_compatible() && !is_gemini_native)
            || !model_supports_image_output_for_alias(&public_model, model)
        {
            return Err(ApiError::unsupported_message(
                "Image generation is not enabled for this model. Choose a model with image output capability.",
            ));
        }
        if let Some(price) = &model.pricing {
            if validated.n != 1 {
                return Err(ApiError::invalid_request(
                    "Priced image generation routes currently support n = 1",
                ));
            }
            if price.max_input_tokens <= 0
                || effective_prompt.len() as u128 > price.max_input_tokens as u128
            {
                return Err(ApiError::invalid_request(
                    "Prompt exceeds the priced route's serialized UTF-8 byte bound",
                ));
            }
            if let Some(obj) = synthetic_chat.as_object_mut() {
                obj.insert(
                    "max_completion_tokens".to_owned(),
                    json!(model.effective_max_output_tokens().max(1)),
                );
            }
        }

        let use_chat_bridge = !is_gemini_native && uses_chat_image_bridge(model);
        if is_gemini_native || use_chat_bridge {
            const BRIDGE_FIELDS: &[&str] = &["model","prompt","n","size","aspect_ratio","response_format","store"];
            if validated.n!=1 || body.as_object().is_some_and(|o|o.keys().any(|key|!BRIDGE_FIELDS.contains(&key.as_str())))
                || body.get("response_format").is_some_and(|format|format!="b64_json")
                || validated.size.as_deref().is_some_and(|size|size!="auto" && size_to_image_config(Some(size),None).is_none()) {
                return Err(ApiError::invalid_request("This image bridge cannot translate the requested options. Use the model's native endpoint."));
            }
        }
        let base = model.endpoint_base().ok_or_else(ApiError::unavailable)?;
        let endpoint = if is_gemini_native {
            format!(
                "{}/models/{}:generateContent",
                base.trim_end_matches('/'),
                model.upstream_model
            )
        } else if use_chat_bridge {
            format!("{}/chat/completions", base.trim_end_matches('/'))
        } else if model.provider.eq_ignore_ascii_case("openrouter") {
            format!("{}/images", base.trim_end_matches('/'))
        } else {
            format!("{}/images/generations", base.trim_end_matches('/'))
        };
        let timeout = Duration::from_secs(state.config.server.request_timeout_seconds);
        let client = crate::upstream::configured_client_for_endpoint(&state, &endpoint, timeout)
            .await
            .map_err(ApiError::from_endpoint)?;
        let task_id = request_task_id(&headers)?;
        state.requests.fetch_add(1, Ordering::Relaxed);

        let completion_bound = None;
        let dispatch = match begin_attempt(
            &state,
            &principal,
            AttemptRequest {
                headers: &headers,
                route_generation: resolved.route_generation,
                managed_route: resolved.managed_route.as_ref(),
                personal_route: resolved.personal_route.as_ref(),
                public_model: &public_model,
                model,
                completion_bound,
                task_id: task_id.as_deref(),
                snapshot: inspected_snapshot,
                request_body: &synthetic_chat,
                protocol: crate::guardrails::input::Protocol::Chat,
            },
        )
        .await
        {
            Ok(dispatch) => dispatch,
            Err(error) if error.is_key_rate_limited() => {
                let mut response = axum::response::IntoResponse::into_response(error);
                super::common::apply_key_rate_limit_headers(
                    &state,
                    principal.scope(),
                    principal.key_id(),
                    response.headers_mut(),
                )
                .await;
                return Ok(response);
            }
            Err(error) => return Err(error),
        };

        let managed_health_target = resolved
            .managed_route
            .as_ref()
            .map(|route| (route.vendor_id, route.vendor_revision, route.model_alias.clone()));
        let execution = ImageExecution {
            public_model: &public_model,
            model,
            api_key: resolved.api_key,
            body,
            effective_prompt,
            size: validated.size,
            aspect_ratio: validated.aspect_ratio,
            endpoint,
            timeout,
            client,
            scope: dispatch.scope,
            attempt: dispatch.attempt,
            managed: resolved.managed_route.is_some(),
        };
        let mut result = if is_gemini_native {
            execute_gemini_image_bridge(&state, execution).await
        } else if use_chat_bridge {
            execute_chat_image_bridge(&state, execution).await
        } else {
            execute_direct_images(&state, execution).await
        };
        let dispatch_scope = dispatch.scope;
        let dispatch_attempt = dispatch.attempt;
        if !filtered.restore_map.is_empty() && let Ok(r)=&mut result &&
            let Some(value)=r.response.extensions_mut().get_mut::<super::common::BufferedJsonOutput>(){
            crate::filter_coordinator::restore_json_value(&mut value.0,&filtered.restore_map);
        }
        let produced_image=result.as_ref().is_ok_and(|r|r.completed && r.response.status().is_success());
        let response = finalize_response(&state, dispatch, result).await;
        if produced_image && response.status().is_success() {
            let key=resolved.managed_route.as_ref().map(|r|crate::vendors::image_evidence::managed_key(r.vendor_id,r.vendor_revision,&r.model_alias,r.model_revision))
                .or_else(||super::common::static_route_revision(&state,model).map(|rev|format!("static:{rev}:{public_model}")));
            if let Some(key)=key {
                let store=state.store.clone();
                state.diagnostic_writes.spawn(async move {
                    if store.record_image_delivery(dispatch_scope,dispatch_attempt,&key).await.is_err() {
                        tracing::warn!(attempt_id=%dispatch_attempt,"Could not save image delivery evidence");
                    }
                });
            }
        }
        let failure = response
            .extensions()
            .get::<niu_storage::RequestFailure>()
            .copied();
        let retry_after = response
            .extensions()
            .get::<crate::error::UpstreamRetryAfterSeconds>()
            .copied()
            .map(|secs| secs.0);
        let is_quota_exhausted = response.status() == axum::http::StatusCode::PAYMENT_REQUIRED
            || response
                .headers()
                .get("x-niu-error-code")
                .and_then(|v| v.to_str().ok())
                == Some("insufficient_quota");
        record_per_model_health_outcome(
            &state,
            Some(dispatch_scope),
            Some(dispatch_attempt),
            managed_health_target
                .as_ref()
                .map(|(vendor_id, _, _)| *vendor_id),
            managed_health_target
                .as_ref()
                .map(|(_, vendor_revision, _)| *vendor_revision),
            managed_health_target
                .as_ref()
                .map(|(_, _, alias)| alias.as_str()),
            response.status().is_success(),
            Some(response.status().as_u16()),
            failure,
            retry_after,
            is_quota_exhausted,
        )
        .await;
        Ok(response)
    }
    .await;

    if let Some(selection) = selection {
        crate::web::workspace_pools::finish_selection(&state, selection, result).await
    } else {
        result
    }
}

fn uses_chat_image_bridge(model: &crate::config::ModelConfig) -> bool {
    let has_text = model
        .catalog
        .output_modalities
        .iter()
        .any(|m| m.eq_ignore_ascii_case("text"));
    let has_image = model
        .catalog
        .output_modalities
        .iter()
        .any(|m| m.eq_ignore_ascii_case("image"));
    // Preserve the legacy OpenRouter bridge when no output metadata is published.
    (has_text && has_image) || (model.provider.eq_ignore_ascii_case("openrouter") && !has_image)
}

pub(in crate::web) struct ValidatedImageRequest {
    pub model: String,
    pub prompt: String,
    pub n: u64,
    pub size: Option<String>,
    pub aspect_ratio: Option<String>,
}

pub(in crate::web) fn validate_image_generation_request(
    body: &mut Value,
) -> Result<ValidatedImageRequest, ApiError> {
    let object = body
        .as_object_mut()
        .ok_or_else(|| ApiError::invalid_request("The request body must be a JSON object"))?;
    if object
        .get("stream")
        .is_some_and(|v| !v.is_null() && v != &Value::Bool(false))
    {
        return Err(ApiError::invalid_request(
            "This endpoint delivers complete image responses. Omit stream or use a streaming generation endpoint.",
        ));
    }
    object.remove("stream");
    if object
        .get("store")
        .is_some_and(|value| !value.is_null() && value != &Value::Bool(false))
    {
        return Err(ApiError::invalid_request(
            "store must be false; stored image generations are not supported",
        ));
    }
    for key in [
        "n",
        "size",
        "aspect_ratio",
        "quality",
        "style",
        "response_format",
        "output_format",
        "background",
        "user",
        "store",
    ] {
        if object.get(key).is_some_and(Value::is_null) {
            object.remove(key);
        }
    }
    let model = object
        .get("model")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && value.len() <= 256)
        .ok_or_else(|| ApiError::invalid_request("A model name is required"))?
        .to_owned();
    let prompt = object
        .get("prompt")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty() && value.len() <= 32_000)
        .ok_or_else(|| {
            ApiError::invalid_request("prompt must be a non-empty string up to 32000 bytes")
        })?
        .to_owned();
    let n = match object.get("n") {
        None => 1,
        Some(value) => value
            .as_u64()
            .filter(|count| (1..=4).contains(count))
            .ok_or_else(|| ApiError::invalid_request("n must be an integer between 1 and 4"))?,
    };
    let size = match object.get("size") {
        None => None,
        Some(value) => {
            let text = value
                .as_str()
                .filter(|s| validate_image_size(s))
                .ok_or_else(|| {
                    ApiError::invalid_request(
                        "size must be '0.5K', '1K', '2K', '4K', 'auto', or WxH dimensions",
                    )
                })?;
            Some(text.to_owned())
        }
    };
    let aspect_ratio = match object.get("aspect_ratio") {
        None => None,
        Some(value) => {
            let text = value
                .as_str()
                .filter(|s| validate_aspect_ratio(s))
                .ok_or_else(|| {
                    ApiError::invalid_request(
                        "aspect_ratio must be a positive W:H ratio such as '16:9' or '1:1'",
                    )
                })?;
            Some(text.to_owned())
        }
    };
    for key in [
        "quality",
        "style",
        "response_format",
        "output_format",
        "background",
    ] {
        if object.get(key).is_some_and(|v| !v.is_string()) {
            return Err(ApiError::invalid_request(
                "Image format and appearance parameters must be strings",
            ));
        }
    }
    if let Some(user) = object.get("user")
        && !user.as_str().is_some_and(|s| s.len() <= 512)
    {
        return Err(ApiError::invalid_request(
            "user must be a string up to 512 bytes",
        ));
    }
    Ok(ValidatedImageRequest {
        model,
        prompt,
        n,
        size,
        aspect_ratio,
    })
}

struct ImageExecution<'a> {
    public_model: &'a str,
    model: &'a crate::config::ModelConfig,
    api_key: String,
    body: Value,
    effective_prompt: String,
    size: Option<String>,
    aspect_ratio: Option<String>,
    endpoint: String,
    timeout: Duration,
    client: reqwest::Client,
    scope: niu_storage::TenantScope,
    attempt: uuid::Uuid,
    managed: bool,
}

fn size_to_image_config(size: Option<&str>, aspect_ratio: Option<&str>) -> Option<Value> {
    let mut cfg = serde_json::Map::new();
    let derived_ratio = match size {
        Some("1024x1024" | "512x512" | "2048x2048") => Some("1:1"),
        Some("1536x1024") => Some("3:2"),
        Some("1024x1536") => Some("2:3"),
        Some("1792x1024") => Some("16:9"),
        Some("1024x1792") => Some("9:16"),
        _ => None,
    };
    let derived_size = match size {
        Some("0.5K" | "1K" | "2K" | "4K") => size,
        Some("512x512") => Some("0.5K"),
        Some("1024x1024") => Some("1K"),
        Some("1536x1024" | "1024x1536" | "1792x1024" | "1024x1792" | "2048x2048") => Some("2K"),
        _ => None,
    };
    if let Some(ratio) = aspect_ratio.or(derived_ratio) {
        cfg.insert("aspect_ratio".to_owned(), Value::String(ratio.to_owned()));
    }
    if let Some(preset) = derived_size {
        cfg.insert("image_size".to_owned(), Value::String(preset.to_owned()));
    }
    (!cfg.is_empty()).then_some(Value::Object(cfg))
}

fn image_item_from_url(url: &str, revised_prompt: Option<&str>) -> Option<Value> {
    let mut item = serde_json::Map::new();
    if let Some(rest) = url.strip_prefix("data:") {
        let (meta, payload) = rest.split_once(',')?;
        if !meta.to_ascii_lowercase().contains(";base64") || payload.is_empty() {
            return None;
        }
        item.insert("b64_json".to_owned(), Value::String(payload.to_owned()));
    } else if url.starts_with("https://") || url.starts_with("http://") {
        item.insert("url".to_owned(), Value::String(url.to_owned()));
    } else {
        return None;
    }
    if let Some(text) = revised_prompt.filter(|t| !t.trim().is_empty()) {
        item.insert(
            "revised_prompt".to_owned(),
            Value::String(text.trim().to_owned()),
        );
    }
    Some(Value::Object(item))
}

fn extract_images_from_chat_response(value: &Value) -> Vec<Value> {
    let mut items = Vec::new();
    let Some(choices) = value.get("choices").and_then(Value::as_array) else {
        return items;
    };
    for choice in choices {
        let Some(message) = choice.get("message") else {
            continue;
        };
        let text_caption = message.get("content").and_then(Value::as_str);
        if let Some(images) = message.get("images").and_then(Value::as_array) {
            for entry in images {
                let url = entry
                    .pointer("/image_url/url")
                    .or_else(|| entry.get("url"))
                    .and_then(Value::as_str);
                if let Some(url) = url
                    && let Some(item) = image_item_from_url(url, text_caption)
                {
                    items.push(item);
                } else if let Some(b64) = entry.get("b64_json").and_then(Value::as_str)
                    && !b64.is_empty()
                {
                    let mut map = serde_json::Map::new();
                    map.insert("b64_json".to_owned(), Value::String(b64.to_owned()));
                    if let Some(text) = text_caption.filter(|t| !t.trim().is_empty()) {
                        map.insert(
                            "revised_prompt".to_owned(),
                            Value::String(text.trim().to_owned()),
                        );
                    }
                    items.push(Value::Object(map));
                }
            }
        }
        if let Some(parts) = message.get("content").and_then(Value::as_array) {
            let joined_text: String = parts
                .iter()
                .filter_map(|part| {
                    (part.get("type").and_then(Value::as_str) == Some("text"))
                        .then(|| part.get("text").and_then(Value::as_str))
                        .flatten()
                })
                .collect::<Vec<_>>()
                .join("\n");
            let caption = (!joined_text.trim().is_empty()).then_some(joined_text.as_str());
            for part in parts {
                if let Some(url) = part.pointer("/image_url/url").and_then(Value::as_str)
                    && let Some(item) = image_item_from_url(url, caption)
                {
                    items.push(item);
                } else if let Some(b64) = part
                    .pointer("/inline_data/data")
                    .or_else(|| part.pointer("/inlineData/data"))
                    .and_then(Value::as_str)
                    && !b64.is_empty()
                {
                    let mut map = serde_json::Map::new();
                    map.insert("b64_json".to_owned(), Value::String(b64.to_owned()));
                    if let Some(text) = caption {
                        map.insert(
                            "revised_prompt".to_owned(),
                            Value::String(text.trim().to_owned()),
                        );
                    }
                    items.push(Value::Object(map));
                }
            }
        }
    }
    items
}

fn unix_timestamp_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn reported_images_usage(value: &Value) -> Option<(u64, u64)> {
    if let Some(usage) = super::chat::reported_chat_usage(value) {
        return Some(usage);
    }
    let usage = value.get("usage")?.as_object()?;
    let input = usage.get("input_tokens")?.as_u64()?;
    let output = usage
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if input > i64::MAX as u64 || output > i64::MAX as u64 {
        return None;
    }
    Some((input, output))
}

fn size_to_gemini_image_config(size: Option<&str>, aspect_ratio: Option<&str>) -> Option<Value> {
    let base = size_to_image_config(size, aspect_ratio)?;
    let obj = base.as_object()?;
    let mut cfg = serde_json::Map::new();
    if let Some(ratio) = obj.get("aspect_ratio").and_then(Value::as_str) {
        cfg.insert("aspectRatio".to_owned(), Value::String(ratio.to_owned()));
    }
    if let Some(preset) = obj.get("image_size").and_then(Value::as_str) {
        cfg.insert("imageSize".to_owned(), Value::String(preset.to_owned()));
    }
    (!cfg.is_empty()).then_some(Value::Object(cfg))
}

fn extract_images_from_gemini_response(value: &Value) -> Vec<Value> {
    let mut items = Vec::new();
    let Some(candidates) = value.get("candidates").and_then(Value::as_array) else {
        return items;
    };
    for candidate in candidates {
        let Some(parts) = candidate
            .pointer("/content/parts")
            .and_then(Value::as_array)
        else {
            continue;
        };
        let caption_text: String = parts
            .iter()
            .filter(|part| part.get("thought").and_then(Value::as_bool) != Some(true))
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let caption = (!caption_text.is_empty()).then_some(caption_text.as_str());
        for part in parts {
            let b64 = part
                .pointer("/inlineData/data")
                .or_else(|| part.pointer("/inline_data/data"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            if let Some(data) = b64 {
                let mut item = serde_json::Map::new();
                item.insert("b64_json".to_owned(), Value::String(data.to_owned()));
                if let Some(text) = caption {
                    item.insert("revised_prompt".to_owned(), Value::String(text.to_owned()));
                }
                items.push(Value::Object(item));
            }
        }
    }
    items
}

async fn execute_gemini_image_bridge(
    state: &AppState,
    execution: ImageExecution<'_>,
) -> Result<ProviderResponse, ApiError> {
    let ImageExecution {
        public_model,
        model,
        api_key,
        effective_prompt,
        size,
        aspect_ratio,
        endpoint,
        timeout,
        client,
        ..
    } = execution;
    let mut gen_cfg = json!({
        "responseModalities": ["IMAGE", "TEXT"],
    });
    if let Some(image_cfg) = size_to_gemini_image_config(size.as_deref(), aspect_ratio.as_deref())
        && let Some(obj) = gen_cfg.as_object_mut()
    {
        obj.insert("imageConfig".to_owned(), image_cfg);
    }
    let gemini_body = json!({
        "contents": [{
            "role": "user",
            "parts": [{ "text": effective_prompt }]
        }],
        "generationConfig": gen_cfg,
    });

    let usage_attempt = state.usage.begin();
    let upstream = client
        .post(endpoint)
        .header("x-goog-api-key", api_key)
        .timeout(timeout)
        .json(&gemini_body)
        .send()
        .await
        .map_err(|error| {
            state.failures.fetch_add(1, Ordering::Relaxed);
            ApiError::upstream_transport(&error)
        })?;
    if !upstream.status().is_success() {
        state.failures.fetch_add(1, Ordering::Relaxed);
        return Err(provider_rejection_for_base(upstream, model.endpoint_base()).await);
    }
    let mut raw: Value = provider_json(upstream).await.map_err(|_| {
        state.failures.fetch_add(1, Ordering::Relaxed);
        ApiError::upstream_invalid_response()
    })?;
    let provider_model = raw
        .get("modelVersion")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| provider_reported_model(&raw));
    let google_proto_usage = matches!(
        model.endpoint_base().map(|b| b.trim_end_matches('/')),
        Some(
            "https://generativelanguage.googleapis.com/v1beta"
                | "https://generativelanguage.googleapis.com/v1"
        )
    );
    let parsed_usage = raw
        .get("usageMetadata")
        .map(|meta| crate::streaming::parse_usage_metadata(meta, google_proto_usage));
    let usage = parsed_usage.as_ref().and_then(|u| u.usage);
    let token_categories = parsed_usage.and_then(|u| u.token_categories);
    if let Some((prompt, completion)) = usage {
        usage_attempt.report(&json!({
            "prompt_tokens": prompt,
            "completion_tokens": completion
        }));
    }
    let images = extract_images_from_gemini_response(&raw);
    if images.is_empty() {
        state.failures.fetch_add(1, Ordering::Relaxed);
        if usage.is_some() {
            return Ok(ProviderResponse {
                finish_reasons: None,
                token_categories,
                response: ApiError::upstream_invalid_response().into_response(),
                completed: true,
                usage,
                provider_model,
            });
        }
        return Err(ApiError::upstream_invalid_response());
    }
    crate::customer_response::sanitize(&mut raw);
    let mut response_json = json!({
        "created": unix_timestamp_now(),
        "model": public_model,
        "data": images
    });
    if let Some((input, output)) = usage {
        response_json["usage"] = json!({
            "input_tokens": input,
            "output_tokens": output,
            "total_tokens": input.saturating_add(output)
        });
    }
    Ok(ProviderResponse {
        finish_reasons: None,
        token_categories,
        response: buffered_json_response(response_json),
        completed: true,
        usage,
        provider_model,
    })
}

async fn execute_chat_image_bridge(
    state: &AppState,
    execution: ImageExecution<'_>,
) -> Result<ProviderResponse, ApiError> {
    let ImageExecution {
        public_model,
        model,
        api_key,
        effective_prompt,
        size,
        aspect_ratio,
        endpoint,
        timeout,
        client,
        scope,
        attempt,
        managed,
        ..
    } = execution;
    let mut chat_body = json!({
        "model": model.upstream_model,
        "messages": [{ "role": "user", "content": effective_prompt }],
        "modalities": ["image", "text"],
        "stream": false
    });
    if let Some(image_config) = size_to_image_config(size.as_deref(), aspect_ratio.as_deref())
        && let Some(obj) = chat_body.as_object_mut()
    {
        obj.insert("image_config".to_owned(), image_config);
    }

    let usage_attempt = state.usage.begin();
    let upstream = client
        .post(endpoint)
        .bearer_auth(api_key)
        .timeout(timeout)
        .json(&chat_body)
        .send()
        .await
        .map_err(|error| {
            state.failures.fetch_add(1, Ordering::Relaxed);
            ApiError::upstream_transport(&error)
        })?;
    retain_openrouter_reference(state, scope, attempt, model, managed, upstream.headers()).await;
    if !upstream.status().is_success() {
        state.failures.fetch_add(1, Ordering::Relaxed);
        return Err(provider_rejection_for_base(upstream, model.endpoint_base()).await);
    }
    let mut raw: Value = provider_json(upstream).await.map_err(|_| {
        state.failures.fetch_add(1, Ordering::Relaxed);
        ApiError::upstream_invalid_response()
    })?;
    let provider_model = provider_reported_model(&raw);
    let usage = reported_images_usage(&raw);
    let token_categories = usage.and_then(|totals| {
        niu_storage::RequestTokenCategories::from_openai_usage(&raw["usage"], totals)
    });
    if let Some((prompt, completion)) = usage {
        usage_attempt.report(&json!({
            "prompt_tokens": prompt,
            "completion_tokens": completion
        }));
    }
    let images = extract_images_from_chat_response(&raw);
    if images.is_empty() {
        state.failures.fetch_add(1, Ordering::Relaxed);
        if usage.is_some() {
            return Ok(ProviderResponse {
                finish_reasons: niu_storage::RequestChoiceFinish::from_chat_response(&raw),
                token_categories,
                response: ApiError::upstream_invalid_response().into_response(),
                completed: true,
                usage,
                provider_model,
            });
        }
        return Err(ApiError::upstream_invalid_response());
    }
    crate::customer_response::sanitize(&mut raw);
    let created = raw
        .get("created")
        .and_then(Value::as_i64)
        .unwrap_or_else(unix_timestamp_now);
    let mut response_json = json!({
        "created": created,
        "model": public_model,
        "data": images
    });
    if let Some((input, output)) = usage {
        response_json["usage"] = json!({
            "input_tokens": input,
            "output_tokens": output,
            "total_tokens": input.saturating_add(output)
        });
    }
    Ok(ProviderResponse {
        finish_reasons: None,
        token_categories,
        response: buffered_json_response(response_json),
        completed: true,
        usage,
        provider_model,
    })
}

async fn execute_direct_images(
    state: &AppState,
    execution: ImageExecution<'_>,
) -> Result<ProviderResponse, ApiError> {
    let ImageExecution {
        public_model,
        model,
        api_key,
        scope,
        attempt,
        managed,
        mut body,
        endpoint,
        timeout,
        client,
        ..
    } = execution;
    let object = body
        .as_object_mut()
        .ok_or_else(|| ApiError::invalid_request("The request body must be a JSON object"))?;
    object.insert("model".to_owned(), json!(model.upstream_model));
    strip_server_control_fields(object);

    let usage_attempt = state.usage.begin();
    let upstream = client
        .post(endpoint)
        .bearer_auth(api_key)
        .timeout(timeout)
        .json(&body)
        .send()
        .await
        .map_err(|error| {
            state.failures.fetch_add(1, Ordering::Relaxed);
            ApiError::upstream_transport(&error)
        })?;
    retain_openrouter_reference(state, scope, attempt, model, managed, upstream.headers()).await;
    if !upstream.status().is_success() {
        state.failures.fetch_add(1, Ordering::Relaxed);
        return Err(provider_rejection_for_base(upstream, model.endpoint_base()).await);
    }
    let mut value: Value = provider_json(upstream).await.map_err(|_| {
        state.failures.fetch_add(1, Ordering::Relaxed);
        ApiError::upstream_invalid_response()
    })?;
    let valid_data = value
        .get("data")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            !items.is_empty()
                && items.iter().all(|item| {
                    item.get("b64_json")
                        .and_then(Value::as_str)
                        .is_some_and(|s| !s.is_empty())
                        || item
                            .get("url")
                            .and_then(Value::as_str)
                            .is_some_and(|s| s.starts_with("https://") || s.starts_with("http://"))
                })
        });
    let usage = reported_images_usage(&value);
    if let Some((prompt, completion)) = usage {
        usage_attempt.report(&json!({
            "prompt_tokens": prompt,
            "completion_tokens": completion
        }));
    }
    if !valid_data {
        state.failures.fetch_add(1, Ordering::Relaxed);
        if usage.is_some() {
            return Ok(ProviderResponse {
                finish_reasons: None,
                token_categories: None,
                response: ApiError::upstream_invalid_response().into_response(),
                completed: true,
                usage,
                provider_model: None,
            });
        }
        return Err(ApiError::upstream_invalid_response());
    }
    crate::customer_response::sanitize(&mut value);
    if let Some(obj) = value.as_object_mut() {
        obj.entry("created")
            .or_insert_with(|| json!(unix_timestamp_now()));
        obj.insert("model".to_owned(), json!(public_model));
    }
    Ok(ProviderResponse {
        finish_reasons: None,
        token_categories: None,
        response: buffered_json_response(value),
        completed: true,
        usage,
        provider_model: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openrouter_image_only_models_use_the_dedicated_transport() {
        let mut model: crate::config::ModelConfig = serde_json::from_value(json!({
            "provider":"openrouter", "api_key_env":"IMAGE_KEY", "upstream_model":"image"
        }))
        .unwrap();
        assert!(uses_chat_image_bridge(&model));
        model.catalog.output_modalities = vec!["image".into()];
        assert!(!uses_chat_image_bridge(&model));
        model.catalog.output_modalities.push("text".into());
        assert!(uses_chat_image_bridge(&model));
    }

    #[test]
    fn validates_image_generation_request_and_strips_nulls() {
        let mut body = json!({
            "model": "google/gemini-2.5-flash-image-preview",
            "prompt": "A minimalist architectural diagram of a glowing bridge",
            "size": "1536x1024",
            "aspect_ratio": null,
            "quality": "high",
            "response_format": "b64_json",
            "n": 1,
            "store": false
        });
        let validated = validate_image_generation_request(&mut body).unwrap();
        assert_eq!(validated.model, "google/gemini-2.5-flash-image-preview");
        assert_eq!(validated.n, 1);
        assert_eq!(validated.size.as_deref(), Some("1536x1024"));
        assert!(body.get("aspect_ratio").is_none());

        let mut extension = json!({"model":"m","prompt":"hi","native_extension":true});
        validate_image_generation_request(&mut extension).unwrap();
        assert_eq!(extension["native_extension"], true);
        for bad in [
            json!({"model": "", "prompt": "hi"}),
            json!({"model": "m", "prompt": "   "}),
            json!({"model": "m", "prompt": "hi", "n": 0}),
            json!({"model": "m", "prompt": "hi", "n": 5}),
            json!({"model": "m", "prompt": "hi", "size": "99999x1"}),
            json!({"model": "m", "prompt": "hi", "aspect_ratio": "0:9"}),
            json!({"model": "m", "prompt": "hi", "store": true}),
        ] {
            let mut copy = bad;
            assert!(
                validate_image_generation_request(&mut copy).is_err(),
                "expected invalid request to fail"
            );
        }
    }

    #[test]
    fn extracts_openrouter_chat_images_and_maps_sizes() {
        assert_eq!(
            size_to_image_config(Some("1792x1024"), None),
            Some(json!({"aspect_ratio": "16:9", "image_size": "2K"}))
        );
        let chat_reply = json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "Generated sunset bridge",
                    "images": [{
                        "type": "image_url",
                        "image_url": { "url": "data:image/png;base64,iVBORw0KGgo=" }
                    }]
                }
            }]
        });
        let items = extract_images_from_chat_response(&chat_reply);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["b64_json"], "iVBORw0KGgo=");
        assert_eq!(items[0]["revised_prompt"], "Generated sunset bridge");
    }

    #[test]
    fn extracts_gemini_inline_images_and_maps_camel_case_config() {
        assert_eq!(
            size_to_gemini_image_config(Some("1792x1024"), None),
            Some(json!({"aspectRatio": "16:9", "imageSize": "2K"}))
        );
        let gemini_reply = json!({
            "candidates": [{
                "content": {
                    "role": "model",
                    "parts": [
                        { "text": "internal thought", "thought": true },
                        { "text": "A clean blue square." },
                        { "inlineData": { "mimeType": "image/png", "data": "iVBORw0KGgo=" } }
                    ]
                }
            }]
        });
        let items = extract_images_from_gemini_response(&gemini_reply);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["b64_json"], "iVBORw0KGgo=");
        assert_eq!(items[0]["revised_prompt"], "A clean blue square.");
    }
}
