use crate::{error::ApiError, state::AppState};
use axum::{
    Json,
    extract::{Path, State},
    http::HeaderMap,
};
use serde_json::Value;
use uuid::Uuid;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::web) struct HistoryQuery {
    pub(super) before: Option<Uuid>,
    pub(super) limit: Option<i64>,
}

/// ```openapi
/// {
///   "path": "/v1/video/jobs",
///   "method": "get",
///   "operation": {
///     "operationId": "listVideoJobHistory",
///     "summary": "List durable workspace video jobs",
///     "description": "Reads saved dispatched jobs, including uncertain submissions, in newest-first creation order with an ID tie-breaker. Applies current key workspace/model grants and returns no upstream references, prompts, credentials or procurement terms. Listing does not poll or regenerate videos. Cursor jobs must remain accessible under the current key. New head entries do not move existing cursor positions.",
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
///         "name": "before",
///         "in": "query",
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         },
///         "description": "next_before from the preceding page; scoped to currently accessible jobs."
///       },
///       {
///         "name": "limit",
///         "in": "query",
///         "schema": {
///           "type": "integer",
///           "minimum": 1,
///           "maximum": 100,
///           "default": 25
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Saved scoped job history",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "data",
///                 "has_more",
///                 "next_before"
///               ],
///               "properties": {
///                 "has_more": {
///                   "type": "boolean"
///                 },
///                 "next_before": {
///                   "type": [
///                     "string",
///                     "null"
///                   ],
///                   "format": "uuid"
///                 },
///                 "data": {
///                   "type": "array",
///                   "maxItems": 100,
///                   "items": {
///                     "type": "object",
///                     "additionalProperties": false,
///                     "required": [
///                       "id",
///                       "object",
///                       "model",
///                       "status",
///                       "created_at_ms"
///                     ],
///                     "properties": {
///                       "id": {
///                         "type": "string",
///                         "format": "uuid"
///                       },
///                       "object": {
///                         "const": "video.job"
///                       },
///                       "model": {
///                         "type": "string"
///                       },
///                       "created_at_ms": {
///                         "type": "string",
///                         "pattern": "^-?[0-9]+$",
///                         "description": "Exact Unix milliseconds from the saved attempt."
///                       },
///                       "status": {
///                         "type": "string",
///                         "enum": [
///                           "submission_unknown",
///                           "queued",
///                           "running",
///                           "succeeded",
///                           "failed",
///                           "unknown",
///                           "reconciliation_required"
///                         ]
///                       }
///                     }
///                   }
///                 }
///               }
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid limit, unknown query field, malformed or inaccessible cursor"
///       },
///       "401": {
///         "description": "Invalid, expired or revoked credential"
///       }
///     },
///     "x-niu-implementation": "implemented",
///     "x-niu-status": "Reads persisted scoped evidence without upstream dispatch. Available results and customer charge settlement require separate evidence."
///   }
/// }
/// ```
pub(in crate::web) async fn history(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<axum::extract::Query<HistoryQuery>, axum::extract::rejection::QueryRejection>,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_api_headers_with_permission(&headers, niu_storage::AdminPermission::Read)
        .await?;
    let axum::extract::Query(query) = query
        .map_err(|_| ApiError::invalid_request("Invalid video history cursor or page size"))?;
    state
        .store
        .media_jobs_for_key(&principal, query.before, query.limit.unwrap_or(25))
        .await
        .map(Json)
        .map_err(ApiError::from_store)
}

/// ```openapi
/// {
///   "path": "/v1/video/jobs/{id}/billing",
///   "method": "get",
///   "operation": {
///     "operationId": "retrieveVideoJobBilling",
///     "summary": "Read saved customer video billing",
///     "description": "Current workspace/model authorization applies. This read performs no upstream query or settlement. Exact amounts are decimal strings in billionths of the declared currency. Only a posted customer debit is a charge; unresolved liability remains explicit. Personal owner-funded jobs have no Niu customer price or charge. Procurement terms and internal revision identifiers are excluded.",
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
///         "name": "id",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Saved customer accounting snapshot",
///         "content": {
///           "application/json": {
///             "schema": {
///               "$ref": "#/components/schemas/VideoJobBilling"
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Invalid credential"
///       },
///       "404": {
///         "description": "Missing job or workspace/model access denied"
///       }
///     },
///     "x-niu-implementation": "implemented",
///     "x-niu-status": "Reads persisted scoped evidence without upstream dispatch. Available results and customer charge settlement require separate evidence."
///   },
///   "schemas": {
///     "VideoJobBilling": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "mode",
///         "state",
///         "currency",
///         "reserved_nanos",
///         "charge_nanos",
///         "usage",
///         "price",
///         "bound_exceeded",
///         "effective_output",
///         "estimate"
///       ],
///       "properties": {
///         "mode": {
///           "type": "string",
///           "enum": [
///             "owner_funded",
///             "customer",
///             "unavailable"
///           ]
///         },
///         "state": {
///           "type": "string",
///           "enum": [
///             "owner_funded",
///             "unavailable",
///             "reserved",
///             "awaiting_usage",
///             "awaiting_settlement",
///             "settled",
///             "reconciliation_required"
///           ]
///         },
///         "currency": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "reserved_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "charge_nanos": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "unit_code": {
///           "type": [
///             "string",
///             "null"
///           ]
///         },
///         "reserved_atoms": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "charge_atoms": {
///           "type": [
///             "string",
///             "null"
///           ],
///           "pattern": "^[0-9]+$"
///         },
///         "settled_usage": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "additionalProperties": false,
///           "description": "Immutable quantity behind a posted customer charge, distinct from later usage observations or conflicts.",
///           "required": [
///             "meter",
///             "quantity",
///             "billable_quantity",
///             "provenance"
///           ],
///           "properties": {
///             "meter": {
///               "type": "string"
///             },
///             "quantity": {
///               "$ref": "#/components/schemas/VideoBillingQuantity"
///             },
///             "billable_quantity": {
///               "$ref": "#/components/schemas/VideoBillingQuantity"
///             },
///             "provenance": {
///               "type": "string",
///               "enum": [
///                 "Reported"
///               ]
///             }
///           }
///         },
///         "bound_exceeded": {
///           "type": [
///             "boolean",
///             "null"
///           ]
///         },
///         "effective_output": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "additionalProperties": false,
///           "description": "Immutable effective output from submission; absent for legacy jobs. Revisions identify calculation evidence, not current availability.",
///           "required": [
///             "specification",
///             "duration_seconds",
///             "frames_per_second",
///             "schema_revision",
///             "estimator",
///             "estimator_revision"
///           ],
///           "properties": {
///             "specification": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "resolution",
///                 "ratio",
///                 "width",
///                 "height"
///               ],
///               "properties": {
///                 "resolution": {
///                   "type": "string"
///                 },
///                 "ratio": {
///                   "type": "string"
///                 },
///                 "width": {
///                   "type": "integer",
///                   "minimum": 1,
///                   "maximum": 4294967295
///                 },
///                 "height": {
///                   "type": "integer",
///                   "minimum": 1,
///                   "maximum": 4294967295
///                 }
///               }
///             },
///             "duration_seconds": {
///               "type": "integer",
///               "minimum": 1
///             },
///             "frames_per_second": {
///               "type": [
///                 "integer",
///                 "null"
///               ],
///               "minimum": 1,
///               "maximum": 4294967295,
///               "description": "Null when the seconds estimator has no configured frame rate; required for pixel-based estimation."
///             },
///             "schema_revision": {
///               "type": "string"
///             },
///             "estimator": {
///               "type": "string",
///               "enum": [
///                 "SeedancePixelsV1",
///                 "OutputSecondsV1"
///               ]
///             },
///             "estimator_revision": {
///               "type": "string"
///             }
///           }
///         },
///         "estimate": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "additionalProperties": false,
///           "description": "Saved estimated quantity priced using the original customer tariff. Neither confirmed usage, maximum liability nor a final charge. Owner-funded or unpriceable amounts remain null.",
///           "required": [
///             "meter",
///             "quantity",
///             "provenance",
///             "currency",
///             "amount_nanos"
///           ],
///           "properties": {
///             "meter": {
///               "type": "string"
///             },
///             "quantity": {
///               "$ref": "#/components/schemas/VideoBillingQuantity"
///             },
///             "provenance": {
///               "type": "string",
///               "enum": [
///                 "Estimate"
///               ]
///             },
///             "currency": {
///               "type": [
///                 "string",
///                 "null"
///               ]
///             },
///             "amount_nanos": {
///               "type": [
///                 "string",
///                 "null"
///               ],
///               "pattern": "^[0-9]+$"
///             },
///             "unit_code": {
///               "type": [
///                 "string",
///                 "null"
///               ]
///             },
///             "amount_atoms": {
///               "type": [
///                 "string",
///                 "null"
///               ],
///               "pattern": "^[0-9]+$"
///             }
///           }
///         },
///         "usage": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "additionalProperties": false,
///           "required": [
///             "meter",
///             "quantity"
///           ],
///           "properties": {
///             "meter": {
///               "type": "string"
///             },
///             "quantity": {
///               "$ref": "#/components/schemas/VideoBillingQuantity"
///             }
///           }
///         },
///         "price": {
///           "type": [
///             "object",
///             "null"
///           ],
///           "additionalProperties": false,
///           "required": [
///             "meter",
///             "amount_units",
///             "decimal_places",
///             "per_quantity",
///             "minimum_quantity",
///             "rounding",
///             "resolution",
///             "reference_video",
///             "effective_from",
///             "effective_until",
///             "discounts"
///           ],
///           "properties": {
///             "meter": {
///               "type": "string"
///             },
///             "amount_units": {
///               "type": "string",
///               "pattern": "^[0-9]+$"
///             },
///             "amount_atoms": {
///               "type": [
///                 "string",
///                 "null"
///               ],
///               "pattern": "^[0-9]+$"
///             },
///             "unit_code": {
///               "type": [
///                 "string",
///                 "null"
///               ]
///             },
///             "decimal_places": {
///               "type": "integer",
///               "minimum": 0,
///               "maximum": 9
///             },
///             "per_quantity": {
///               "$ref": "#/components/schemas/VideoBillingQuantity"
///             },
///             "minimum_quantity": {
///               "$ref": "#/components/schemas/VideoBillingQuantity"
///             },
///             "rounding": {
///               "type": "string",
///               "enum": [
///                 "Down",
///                 "Up",
///                 "HalfEven"
///               ]
///             },
///             "resolution": {
///               "type": "string"
///             },
///             "reference_video": {
///               "type": "boolean"
///             },
///             "effective_from": {
///               "type": "string",
///               "pattern": "^-?[0-9]+$"
///             },
///             "effective_until": {
///               "type": [
///                 "string",
///                 "null"
///               ],
///               "pattern": "^-?[0-9]+$"
///             },
///             "discounts": {
///               "type": "array",
///               "items": {
///                 "type": "object",
///                 "additionalProperties": false,
///                 "required": [
///                   "multiplier",
///                   "stacking",
///                   "effective_from",
///                   "effective_until"
///                 ],
///                 "properties": {
///                   "multiplier": {
///                     "$ref": "#/components/schemas/VideoBillingQuantity"
///                   },
///                   "stacking": {
///                     "type": "string",
///                     "enum": [
///                       "Exclusive",
///                       "Multiply"
///                     ]
///                   },
///                   "effective_from": {
///                     "type": "string",
///                     "pattern": "^-?[0-9]+$"
///                   },
///                   "effective_until": {
///                     "type": [
///                       "string",
///                       "null"
///                     ],
///                     "pattern": "^-?[0-9]+$"
///                   }
///                 }
///               }
///             }
///           }
///         }
///       }
///     },
///     "VideoBillingQuantity": {
///       "type": "object",
///       "additionalProperties": false,
///       "required": [
///         "numerator",
///         "denominator"
///       ],
///       "properties": {
///         "numerator": {
///           "type": "string",
///           "pattern": "^[0-9]+$"
///         },
///         "denominator": {
///           "type": "string",
///           "pattern": "^[1-9][0-9]*$"
///         }
///       }
///     }
///   }
/// }
/// ```
pub(in crate::web) async fn billing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_api_headers_with_permission(&headers, niu_storage::AdminPermission::Read)
        .await?;
    state
        .store
        .media_billing_for_key(&principal, id)
        .await
        .map_err(ApiError::from_store)?
        .map(Json)
        .ok_or_else(ApiError::not_found)
}

/// Reads persisted evidence only: no upstream poll, paid submission or refund.
/// ```openapi
/// {
///   "path": "/v1/video/jobs/{id}",
///   "method": "get",
///   "operation": {
///     "operationId": "retrieveVideoJobState",
///     "summary": "Read persisted video job state",
///     "description": "Requires a current workspace API key with access to the original model. Reads saved evidence only; performs no upstream poll, generation or settlement. Succeeded does not guarantee available results, reported usage or a settled charge. No upstream identifiers, credentials or procurement values are returned.",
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
///         "name": "id",
///         "in": "path",
///         "required": true,
///         "schema": {
///           "type": "string",
///           "format": "uuid"
///         }
///       }
///     ],
///     "responses": {
///       "200": {
///         "description": "Durable scoped state",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "additionalProperties": false,
///               "required": [
///                 "id",
///                 "object",
///                 "model",
///                 "status"
///               ],
///               "properties": {
///                 "id": {
///                   "type": "string",
///                   "format": "uuid"
///                 },
///                 "object": {
///                   "const": "video.job"
///                 },
///                 "model": {
///                   "type": "string"
///                 },
///                 "status": {
///                   "type": "string",
///                   "enum": [
///                     "submission_unknown",
///                     "queued",
///                     "running",
///                     "succeeded",
///                     "failed",
///                     "unknown",
///                     "reconciliation_required"
///                   ]
///                 }
///               }
///             }
///           }
///         }
///       },
///       "401": {
///         "description": "Invalid, expired or revoked credential"
///       },
///       "404": {
///         "description": "Missing job, workspace mismatch or model access denied"
///       }
///     },
///     "x-niu-implementation": "implemented",
///     "x-niu-status": "Reads persisted scoped evidence without upstream dispatch. Available results and customer charge settlement require separate evidence."
///   }
/// }
/// ```
pub(in crate::web) async fn status(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_api_headers_with_permission(&headers, niu_storage::AdminPermission::Read)
        .await?;
    state
        .store
        .media_job_state_for_key(&principal, id)
        .await
        .map_err(ApiError::from_store)?
        .map(Json)
        .ok_or_else(ApiError::not_found)
}

pub(super) struct VideoAdmission {
    route: niu_storage::VendorRoute,
    pub(super) request: niu_media::ValidatedVideoRequest,
    selling: Option<niu_storage::SelectedCustomerMediaRate>,
    pub(super) owner_funded: bool,
    route_generation: Option<i64>,
    provider_assets: Option<super::video_provider_assets::ResolvedProviderAssets>,
}

/// Current configuration only. No reference resolution, byte reads or upstream work.
pub(super) async fn draft_route(
    state: &AppState,
    principal: &niu_storage::Principal,
    model: &str,
) -> Result<
    (
        niu_storage::VendorRoute,
        bool,
        Option<i64>,
        niu_media::VideoSchema,
    ),
    ApiError,
> {
    let scope = principal.scope();
    let allow_internal = state.operating_mode == crate::state::OperatingMode::Internal;
    let published = crate::vendors::publication::snapshot(state).await?;
    let route_generation = published.as_ref().map(|published| published.generation);
    let (route, owner_funded) = if let Some(published) = &published {
        if published.registry.pools.contains_key(model) {
            return Err(ApiError::not_found());
        }
        let configured = published
            .registry
            .routes
            .get(model)
            .ok_or_else(ApiError::not_found)?;
        let metadata = &configured.metadata;
        if !metadata.vendor.enabled
            || !metadata.model.enabled
            || !metadata.visible_to(Some(scope.organization_id), allow_internal)
        {
            return Err(ApiError::not_found());
        }
        let live = state
            .store
            .shared_vendor_route(model)
            .await
            .map_err(ApiError::from_store)?
            .ok_or_else(|| ApiError::from_store(niu_storage::StoreError::ManagedRouteChanged))?;
        if live.route.vendor.id != metadata.vendor.id
            || live.route.vendor.revision != metadata.vendor.revision
            || live.route.model.revision != metadata.model.revision
            || live.route.personal_organization_id != metadata.personal_organization_id
            || live.route.access_scope() != metadata.access_scope()
        {
            return Err(ApiError::from_store(
                niu_storage::StoreError::ManagedRouteChanged,
            ));
        }
        let owner_funded = metadata.personal_organization_id.is_some();
        if !owner_funded && !live.supplier_available {
            return Err(ApiError::unavailable());
        }
        (
            niu_storage::VendorRoute {
                vendor: metadata.vendor.clone(),
                model: metadata.model.clone(),
                provider_id: metadata.provider_id,
                personal_organization_id: metadata.personal_organization_id,
                access_scope: live.route.access_scope,
                credential_ciphertext: live.route.credential_ciphertext,
            },
            owner_funded,
        )
    } else {
        let personal = state
            .store
            .accessible_vendor_route(scope.organization_id, model, allow_internal)
            .await
            .map_err(ApiError::from_store)?;
        let owner_funded = personal.is_some();
        let route = if let Some(route) = personal {
            route
        } else {
            let route = state
                .store
                .vendor_route(model)
                .await
                .map_err(ApiError::from_store)?
                .ok_or_else(ApiError::not_found)?;
            if !route.vendor.enabled
                || !route.model.enabled
                || state
                    .store
                    .personal_vendor_organization(route.vendor.id)
                    .await
                    .map_err(ApiError::from_store)?
                    .is_some()
            {
                return Err(ApiError::not_found());
            }
            if !state
                .store
                .supplier_model_available(model)
                .await
                .map_err(ApiError::from_store)?
            {
                return Err(ApiError::unavailable());
            }
            route
        };
        (route, owner_funded)
    };
    // Personal upstream bills belong to the credential owner. Only shared
    // routes need platform procurement admission; legacy video procurement
    // reservations are not supported. Customer retail caps remain separate.
    if !owner_funded
        && state
            .store
            .budget(scope)
            .await
            .map_err(ApiError::from_store)?
            .is_some()
    {
        return Err(ApiError::unsupported_message(
            "Video admission under this workspace budget is not supported",
        ));
    }
    crate::vendors::require_selectable_credential(state, route.vendor.id).await?;
    let schema: niu_media::VideoSchema = serde_json::from_value(
        route
            .model
            .capabilities
            .get("video_schema")
            .cloned()
            .ok_or_else(ApiError::unsupported)?,
    )
    .map_err(|_| ApiError::unsupported())?;
    Ok((route, owner_funded, route_generation, schema))
}

pub(super) struct DraftReferenceFacts {
    pub(super) reference_video: bool,
    pub(super) images: bool,
    pub(super) provider_references: bool,
}

/// Retail and policy checks shared by intent saving and live admission.
/// Saving does not reserve funds, inspect media or assert reference readiness.
pub(super) async fn draft_terms(
    state: &AppState,
    principal: &niu_storage::Principal,
    route: &niu_storage::VendorRoute,
    owner_funded: bool,
    schema: &niu_media::VideoSchema,
    request: &niu_media::ValidatedVideoRequest,
    facts: DraftReferenceFacts,
) -> Result<Option<niu_storage::SelectedCustomerMediaRate>, ApiError> {
    let model = route.model.alias.as_str();
    let DraftReferenceFacts {
        reference_video,
        images,
        provider_references,
    } = facts;
    let scope = principal.scope();
    let selling = if owner_funded {
        None
    } else {
        if schema
            .output
            .as_ref()
            .is_some_and(|output| output.allow_unmapped_output)
            && request.effective_output().is_none()
        {
            return Err(ApiError::unsupported_message(
                "Customer-funded video requires a mapped output specification for this resolution and aspect ratio",
            ));
        }
        let resolution = request
            .effective_controls()
            .get("resolution")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ApiError::invalid_request(
                    "A configured effective video resolution is required for billing",
                )
            })?;
        let dimensions = niu_storage::MediaBillingDimensions {
            model: model.into(),
            channel: schema.channel.clone(),
            resolution: resolution.into(),
            reference_video,
        };
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|v| i64::try_from(v.as_secs()).ok())
            .ok_or_else(ApiError::unavailable)?;
        let selected = state
            .store
            .preview_customer_video_rate(scope, route, &dimensions, at)
            .await
            .map_err(ApiError::from_store)?
            .ok_or_else(|| {
                ApiError::unsupported_message("No effective customer video tariff is configured")
            })?;
        if selected.vendor_id != route.vendor.id
            || selected.vendor_revision != route.vendor.revision
            || selected.model_revision != route.model.revision
            || selected.schema_revision != request.schema_revision()
            || selected.liability.meter != "video_tokens"
        {
            return Err(ApiError::unavailable());
        }
        Some(selected)
    };
    let snapshot = state
        .store
        .guardrail_snapshot(scope, principal.key_id())
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(|| {
            ApiError::permission_denied_message(
                "This API key is no longer authorized for workspace video operations",
            )
        })?;
    if provider_references && super::video_images::inspection_required(&snapshot)? {
        return Err(ApiError::unsupported_message(
            "Required image inspection cannot inspect remote Provider assets",
        ));
    }
    if !policy_permits_video_with_images(&snapshot, model, &route.vendor.adapter, images)
        || images
            && super::video_images::inspection_required(&snapshot)?
            && !super::video_images::permitted(state, &snapshot, principal)
    {
        return Err(ApiError::permission_denied_message(
            "This workspace guardrail policy does not permit this API key to run the requested video request",
        ));
    }
    Ok(selling)
}

/// Direct-channel submission with separate personal and prepaid admission.
/// Media inspection remains required before reference inputs become available.
/// Shared authorization, capability and tariff checks for estimates and creates.
pub(super) async fn validate_admission(
    state: &AppState,
    principal: &niu_storage::Principal,
    body: &Value,
    model: &str,
) -> Result<VideoAdmission, ApiError> {
    let provider_prepared = super::video_provider_assets::prepare(body)?;
    let workspace = super::video_workspace_assets::prepare(provider_prepared.original_body())?;
    let workspace_admission = workspace.admission_body(state, principal).await?;
    let prepared = super::video_ingested_images::prepare(&workspace_admission)?;
    let body = prepared.admission_body();
    let placeholders = prepared.trusted_placeholders();
    let (route, owner_funded, route_generation, schema) =
        draft_route(state, principal, model).await?;
    let scope = principal.scope();
    let openrouter = schema.channel == niu_media::openrouter::REVISION;
    let babelark = schema.channel == niu_media::babelark_video::REVISION;
    if workspace.has_references() && schema.channel != "ark-direct-v1" {
        return Err(ApiError::unsupported_message(
            "This video channel does not support workspace image references",
        ));
    }
    if prepared.has_references() && schema.channel != "ark-direct-v1" {
        return Err(ApiError::unsupported_message(
            "This video channel does not support ingested image references",
        ));
    }
    if (schema.channel != "ark-direct-v1" && !openrouter && !babelark)
        || body.get("callback_url").is_some()
    {
        return Err(ApiError::unsupported_message(
            "This video channel or notification contract is not implemented",
        ));
    }
    if (openrouter || babelark) && !owner_funded {
        return Err(ApiError::unsupported_message(
            "This video channel requires a personal owner-funded route",
        ));
    }
    if openrouter && route.vendor.adapter != "openrouter" {
        return Err(ApiError::unsupported_message(
            "OpenRouter video requires a personal route; customer billing is not qualified",
        ));
    }
    let provider_assets = if provider_prepared.has_references() {
        let snapshot = state
            .store
            .guardrail_snapshot(scope, principal.key_id())
            .await
            .map_err(ApiError::from_store)?
            .ok_or_else(|| {
                ApiError::permission_denied_message(
                    "This API key is no longer authorized for workspace video operations",
                )
            })?;
        Some(
            super::video_provider_assets::resolve(
                state,
                principal,
                &snapshot,
                &route,
                &schema,
                &provider_prepared,
            )
            .await?,
        )
    } else {
        None
    };
    let body = provider_assets
        .as_ref()
        .map(|resolved| resolved.body())
        .unwrap_or(body);
    let bytes =
        serde_json::to_vec(body).map_err(|_| ApiError::invalid_request("Invalid video request"))?;
    let provider_references = provider_assets
        .as_ref()
        .map(|resolved| resolved.trusted_references())
        .unwrap_or_default();
    let request = if provider_assets.is_some() {
        schema.validate_request_with_provider_assets(&bytes, &provider_references)
    } else {
        schema.validate_request_with_ingested_images(&bytes, &placeholders)
    }
    .map_err(|_| {
        ApiError::invalid_request("The request does not match this model's video schema")
    })?;
    if openrouter {
        niu_media::openrouter::submission_body(&request).map_err(|_| {
            ApiError::unsupported_message("This OpenRouter video control or input is not supported")
        })?;
    }
    if babelark {
        niu_media::babelark_video::submission_body(&request).map_err(|_| {
            ApiError::unsupported_message("This BabelArk video control or input is not supported")
        })?;
    }
    if request.effective_output().is_some_and(|output| {
        output.estimator.meter()
            != if openrouter || babelark {
                "seconds"
            } else {
                "video_tokens"
            }
    }) {
        return Err(ApiError::unsupported_message(
            "This video adapter does not qualify the configured media meter",
        ));
    }
    if body
        .get("content")
        .and_then(Value::as_array)
        .is_none_or(|items| {
            items.iter().enumerate().any(|(position, item)| {
                !matches!(
                    item.get("type").and_then(Value::as_str),
                    Some("text" | "image_url" | "audio_url" | "video_url")
                ) || item["type"] == "image_url"
                    && !item["image_url"]["url"].as_str().is_some_and(|url| {
                        url.starts_with("https://")
                            || url.starts_with("data:image/")
                            || placeholders
                                .iter()
                                .any(|(approved_position, approved_uri)| {
                                    *approved_position == position && *approved_uri == url
                                })
                            || provider_references.iter().any(|(p, kind, uri)| {
                                *p == position && *kind == "image_url" && *uri == url
                            })
                    })
                    || item["type"].as_str().is_some_and(|kind| {
                        matches!(kind, "audio_url" | "video_url")
                            && !item[kind]["url"].as_str().is_some_and(|url| {
                                url.starts_with("https://")
                                    || provider_references.iter().any(|(p, ref_kind, uri)| {
                                        *p == position && *ref_kind == kind && *uri == url
                                    })
                            })
                    })
            })
        })
    {
        return Err(ApiError::unsupported_message(
            "This video channel does not support the requested reference form",
        ));
    }
    let reference_video = provider_assets
        .as_ref()
        .is_some_and(|assets| assets.has_video())
        || provider_prepared.original_body()["content"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["type"] == "video_url"));
    let selling = draft_terms(
        state,
        principal,
        &route,
        owner_funded,
        &schema,
        &request,
        DraftReferenceFacts {
            reference_video,
            images: has_images(body),
            provider_references: provider_assets.is_some(),
        },
    )
    .await?;
    Ok(VideoAdmission {
        route,
        request,
        selling,
        owner_funded,
        route_generation,
        provider_assets,
    })
}

/// Video supports local text rules, but not media detectors or output buffering.
/// Discovery and admission use the same policy boundary.
pub(super) fn policy_permits_video(
    snapshot: &niu_storage::GuardrailSnapshot,
    model: &str,
    adapter: &str,
) -> bool {
    policy_permits_video_with_images(snapshot, model, adapter, false)
}

fn has_images(body: &Value) -> bool {
    body["content"].as_array().is_some_and(|items| {
        items.iter().any(|item| {
            matches!(
                item["type"].as_str(),
                Some("image_url" | "ingested_image" | "workspace_asset")
            )
        })
    })
}

pub(super) fn policy_permits_video_with_images(
    snapshot: &niu_storage::GuardrailSnapshot,
    model: &str,
    adapter: &str,
    images: bool,
) -> bool {
    [&snapshot.workspace_policy, &snapshot.key_policy]
        .into_iter()
        .flatten()
        .all(|stored| {
            let Ok(policy) =
                serde_json::from_value::<crate::guardrails::PolicyDraft>(stored.clone())
            else {
                return false;
            };
            policy.validate_shape().is_ok()
                && crate::guardrails::EffectiveAccess::compose([policy.models]).permits(model)
                && crate::guardrails::EffectiveAccess::compose([policy.providers]).permits(adapter)
                && (policy.image_detectors.is_empty() || images)
                && policy.media_detectors.is_empty()
                && policy.input_detectors.is_empty()
                && policy.output.is_none()
        })
}

fn estimated_nanos(receipt: &niu_metered_cost::Receipt) -> Result<String, ApiError> {
    let scale = 9_u8
        .checked_sub(receipt.decimal_places)
        .ok_or_else(ApiError::unavailable)?;
    let amount = u128::from(receipt.amount_units)
        .checked_mul(10_u128.pow(u32::from(scale)))
        .and_then(|amount| i64::try_from(amount).ok())
        .ok_or_else(ApiError::unavailable)?;
    Ok(amount.to_string())
}

/// Read-only estimate: no attempt, reservation, credentials or upstream call.
pub(in crate::web) async fn estimate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_api_headers_with_permission(&headers, niu_storage::AdminPermission::Read)
        .await?;
    estimate_as(state, body, principal).await
}

pub(super) async fn estimate_as(
    state: AppState,
    body: Value,
    principal: niu_storage::Principal,
) -> Result<Json<Value>, ApiError> {
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::invalid_request("A video model is required"))?;
    if !principal.allows_model(model) {
        return Err(ApiError::not_found());
    }
    let VideoAdmission {
        request,
        selling,
        owner_funded,
        ..
    } = validate_admission(&state, &principal, &body, model).await?;
    let output = request.effective_output().ok_or_else(|| {
        ApiError::unsupported_message(
            "No output estimate is available for this video configuration",
        )
    })?;
    let usage = output
        .estimate(niu_metered_cost::Quantity::integer(0))
        .map_err(|_| ApiError::unavailable())?;
    let niu_metered_cost::Usage::Known {
        ref meter,
        quantity,
        ..
    } = usage
    else {
        return Err(ApiError::unavailable());
    };
    let (currency, unit_code, amount, amount_atoms, maximum, maximum_atoms, selected_at) =
        if let Some(rate) = selling {
            let receipt = rate
                .pricing
                .calculate(&usage)
                .map_err(|_| ApiError::unavailable())?;
            let maximum = rate
                .pricing
                .calculate(&niu_metered_cost::Usage::Known {
                    meter: rate.liability.meter,
                    quantity: rate.liability.maximum_quantity,
                    provenance: niu_metered_cost::Provenance::Estimate,
                })
                .map_err(|_| ApiError::unavailable())?;
            if rate.unit_tariff_revision.is_some() {
                (
                    None,
                    rate.unit_code.clone(),
                    None,
                    Some(receipt.amount_units.to_string()),
                    None,
                    Some(maximum.amount_units.to_string()),
                    Some(rate.pricing.selected_at().to_string()),
                )
            } else {
                (
                    Some(receipt.currency.clone()),
                    None,
                    Some(estimated_nanos(&receipt)?),
                    None,
                    Some(estimated_nanos(&maximum)?),
                    None,
                    Some(rate.pricing.selected_at().to_string()),
                )
            }
        } else {
            (None, None, None, None, None, None, None)
        };
    let mut estimate_obj = serde_json::json!({
        "meter": meter,
        "quantity": quantity,
        "provenance": "Estimate",
        "currency": currency,
        "amount_nanos": amount
    });
    if unit_code.is_some() || amount_atoms.is_some() {
        estimate_obj["unit_code"] = serde_json::json!(unit_code);
        estimate_obj["amount_atoms"] = serde_json::json!(amount_atoms);
    }
    let mut response_obj = serde_json::json!({
        "object": "video.estimate",
        "model": model,
        "mode": if owner_funded { "owner_funded" } else { "customer" },
        "effective_output": output,
        "estimate": estimate_obj,
        "maximum_charge_nanos": maximum,
        "selected_at": selected_at
    });
    if unit_code.is_some() || maximum_atoms.is_some() {
        response_obj["unit_code"] = serde_json::json!(unit_code);
        response_obj["maximum_charge_atoms"] = serde_json::json!(maximum_atoms);
    }
    Ok(Json(response_obj))
}

/// ```openapi
/// {
///   "path": "/v1/video/jobs",
///   "method": "post",
///   "operation": {
///     "operationId": "createOwnerFundedVideoJob",
///     "summary": "Submit a schema-validated video job",
///     "description": "Personal routes support configured ark-direct-v1 or openrouter-video-v1 channels. Customer-funded video currently requires a qualified ark-direct-v1 route and video_tokens pricing; OpenRouter remains personal-only. Shared routes with a legacy procurement budget are unsupported, while personal routes retain ordinary authorization and key limits. Exactly one upstream submission follows durable dispatch intent. HTTP or transport errors retain submission_unknown and any unresolved liability. Observed non-success HTTP statuses are saved as upstream_http_error in scoped request diagnostics, without upstream bodies or credentials; they do not prove nonexecution or authorize a retry. Fresh creation responses include x-niu-attempt-id. Logs retain the inspected Niu request and delivered Niu creation response for up to 24 hours by default; x-niu-log-payloads: false opts out. Requests larger than the 1 MiB capture bound are not retained. This is not an upstream transport-body capture, and replay does not recreate deleted or expired payloads. Optional workspace-scoped Idempotency-Key supports text and schema-approved upstream URL creation: identical replay returns the original reference and current saved status, including after restart. Changed input conflicts. Unkeyed requests are not idempotent. Configured controls, reference inputs and required inspection remain subject to the selected schema and supported channel. Ordinary public HTTPS image/audio/video URLs are forwarded only when the exact selected upstream schema supports them. Inline image data follows the configured schema. Explicit required image policies still enforce local inspection; unsupported remote inspection fails closed. Short-lived ordinary ingested_image references accept Niu ingestion/readiness IDs with explicit consent_to_reuse. Provider asset URIs remain private and are resolved only for the exact selected Ark route. This does not grant durable library or portrait rights; expired, erased, revoked or unavailable bindings fail closed before dispatch. Durable workspace image references do not reuse Provider readiness or old inspection receipts; they undergo fresh current inspection and atomic local-content authorization. Owned Provider references use content.type provider_asset with provider_asset.id identifying a Niu workspace asset, not a raw upstream URI. Current scope, model, account, acknowledged creation and Active asset state are checked; the same live binding is checked atomically with dispatch. Source model revision is retained as history, while current selected model/schema and tariffs govern the request. Kind, roles and input limits follow backend metadata and the selected schema. Explicit required image inspection refuses these remote assets; ordinary default policy adds no detector. Mixing these references with ingested/workspace material or inline image data is currently unsupported. On creation, idempotency and request captures retain Niu IDs and inspected text, never the resolved asset URI.",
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
///         "name": "Idempotency-Key",
///         "in": "header",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "minLength": 1,
///           "maxLength": 128
///         },
///         "description": "Reuse only with the same JSON document in the same workspace; object field order is ignored."
///       },
///       {
///         "name": "x-niu-log-payloads",
///         "in": "header",
///         "required": false,
///         "schema": {
///           "type": "string",
///           "enum": [
///             "true",
///             "false"
///           ],
///           "default": "true"
///         },
///         "description": "Capture the inspected Niu request and Niu creation response in bounded 24-hour Logs storage. False opts out; repeated or invalid values are rejected. Replay never creates a new capture."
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
///               "content"
///             ],
///             "properties": {
///               "model": {
///                 "type": "string",
///                 "minLength": 1
///               },
///               "content": {
///                 "type": "array",
///                 "minItems": 1,
///                 "maxItems": 32,
///                 "items": {
///                   "oneOf": [
///                     {
///                       "type": "object",
///                       "required": [
///                         "type",
///                         "text"
///                       ],
///                       "properties": {
///                         "type": {
///                           "const": "text"
///                         },
///                         "text": {
///                           "type": "string",
///                           "minLength": 1
///                         },
///                         "role": {
///                           "type": "string",
///                           "description": "Only roles explicitly supported by the selected schema are accepted."
///                         }
///                       },
///                       "additionalProperties": false
///                     },
///                     {
///                       "type": "object",
///                       "required": [
///                         "type",
///                         "image_url"
///                       ],
///                       "properties": {
///                         "type": {
///                           "const": "image_url"
///                         },
///                         "image_url": {
///                           "type": "object",
///                           "required": [
///                             "url"
///                           ],
///                           "properties": {
///                             "url": {
///                               "type": "string",
///                               "pattern": "^(https://|data:image/(png|jpeg|webp);base64,)"
///                             }
///                           },
///                           "additionalProperties": false
///                         },
///                         "role": {
///                           "type": "string",
///                           "description": "Only roles explicitly supported by the selected schema are accepted."
///                         }
///                       },
///                       "additionalProperties": false
///                     },
///                     {
///                       "type": "object",
///                       "required": [
///                         "type",
///                         "audio_url"
///                       ],
///                       "properties": {
///                         "type": {
///                           "const": "audio_url"
///                         },
///                         "audio_url": {
///                           "type": "object",
///                           "required": [
///                             "url"
///                           ],
///                           "properties": {
///                             "url": {
///                               "type": "string",
///                               "pattern": "^https://",
///                               "description": "Public HTTPS input, accepted only when the selected upstream channel and exact model schema support this kind."
///                             }
///                           },
///                           "additionalProperties": false
///                         },
///                         "role": {
///                           "type": "string",
///                           "description": "Only roles explicitly supported by the selected schema are accepted."
///                         }
///                       },
///                       "additionalProperties": false
///                     },
///                     {
///                       "type": "object",
///                       "required": [
///                         "type",
///                         "video_url"
///                       ],
///                       "properties": {
///                         "type": {
///                           "const": "video_url"
///                         },
///                         "video_url": {
///                           "type": "object",
///                           "required": [
///                             "url"
///                           ],
///                           "properties": {
///                             "url": {
///                               "type": "string",
///                               "pattern": "^https://",
///                               "description": "Public HTTPS input, accepted only when the selected upstream channel and exact model schema support this kind."
///                             }
///                           },
///                           "additionalProperties": false
///                         },
///                         "role": {
///                           "type": "string",
///                           "description": "Only roles explicitly supported by the selected schema are accepted."
///                         }
///                       },
///                       "additionalProperties": false
///                     },
///                     {
///                       "type": "object",
///                       "additionalProperties": false,
///                       "required": [
///                         "type",
///                         "ingested_image"
///                       ],
///                       "properties": {
///                         "type": {
///                           "const": "ingested_image"
///                         },
///                         "role": {
///                           "type": "string",
///                           "description": "Only roles declared by the selected image input rule."
///                         },
///                         "ingested_image": {
///                           "type": "object",
///                           "additionalProperties": false,
///                           "required": [
///                             "ingestion_id",
///                             "readiness_id",
///                             "consent_to_reuse"
///                           ],
///                           "properties": {
///                             "ingestion_id": {
///                               "type": "string",
///                               "format": "uuid"
///                             },
///                             "readiness_id": {
///                               "type": "string",
///                               "format": "uuid"
///                             },
///                             "consent_to_reuse": {
///                               "const": true
///                             }
///                           }
///                         }
///                       }
///                     },
///                     {
///                       "type": "object",
///                       "additionalProperties": false,
///                       "required": [
///                         "type",
///                         "workspace_asset"
///                       ],
///                       "properties": {
///                         "type": {
///                           "const": "workspace_asset"
///                         },
///                         "role": {
///                           "type": "string",
///                           "minLength": 1
///                         },
///                         "workspace_asset": {
///                           "type": "object",
///                           "additionalProperties": false,
///                           "required": [
///                             "asset_id",
///                             "consent_to_process"
///                           ],
///                           "properties": {
///                             "asset_id": {
///                               "type": "string",
///                               "format": "uuid"
///                             },
///                             "consent_to_process": {
///                               "const": true
///                             }
///                           }
///                         }
///                       }
///                     },
///                     {
///                       "type": "object",
///                       "additionalProperties": false,
///                       "required": [
///                         "type",
///                         "provider_asset"
///                       ],
///                       "properties": {
///                         "type": {
///                           "type": "string",
///                           "const": "provider_asset"
///                         },
///                         "provider_asset": {
///                           "type": "object",
///                           "additionalProperties": false,
///                           "required": [
///                             "id"
///                           ],
///                           "properties": {
///                             "id": {
///                               "type": "string",
///                               "format": "uuid"
///                             }
///                           }
///                         },
///                         "role": {
///                           "type": "string"
///                         }
///                       }
///                     }
///                   ]
///                 },
///                 "description": "Ordered model-supported text, image data, public HTTPS image/audio/video URLs or Niu ingested_image IDs. Ingested references require current original-account Active observation, retained inspected content and unexpired original grants/consent; dispatch rechecks all bindings atomically. Ordinary URL inputs require direct Ark and exact schema support; OpenRouter remains text-only. Mixed inline/ingested input and idempotency for ingested or independently inspected inline references are unsupported. Client asset:// URIs are never accepted. Workspace image-library references require explicit processing consent and current workspace ownership; fresh configured inspection is required only when the current policy requires it. Local bytes are resolved privately and deletion/content identity is rechecked atomically before dispatch. Stored audio/video and mixed ingested/library input remain unsupported; canonical idempotency supports ordinary upstream URL requests and durable workspace image references, preserving the original Niu reference identity."
///               }
///             },
///             "additionalProperties": true
///           }
///         }
///       }
///     },
///     "responses": {
///       "202": {
///         "description": "Durable Niu reference; acceptance alone does not establish upstream execution or billing.",
///         "content": {
///           "application/json": {
///             "schema": {
///               "type": "object",
///               "required": [
///                 "id",
///                 "object",
///                 "model",
///                 "status"
///               ],
///               "properties": {
///                 "id": {
///                   "type": "string",
///                   "format": "uuid"
///                 },
///                 "object": {
///                   "const": "video.job"
///                 },
///                 "model": {
///                   "type": "string"
///                 },
///                 "status": {
///                   "type": "string",
///                   "enum": [
///                     "unknown",
///                     "submission_unknown",
///                     "queued",
///                     "running",
///                     "succeeded",
///                     "failed",
///                     "reconciliation_required"
///                   ]
///                 }
///               }
///             }
///           }
///         },
///         "headers": {
///           "x-niu-attempt-id": {
///             "description": "Present on fresh creation; identifies the attempt for scoped Logs. Replay does not generate a new capture.",
///             "schema": {
///               "type": "string",
///               "format": "uuid"
///             }
///           }
///         }
///       },
///       "400": {
///         "description": "Invalid request/schema or idempotency header."
///       },
///       "401": {
///         "description": "Invalid, expired or revoked key."
///       },
///       "402": {
///         "description": "Customer capacity or spending limit denied before submission."
///       },
///       "403": {
///         "description": "Current workspace/model policy cannot be satisfied."
///       },
///       "404": {
///         "description": "Model or original job is unavailable to this scope."
///       },
///       "409": {
///         "description": "Changed idempotent input or conflicting route/key/policy/offer revision."
///       },
///       "429": {
///         "description": "Current key request/concurrency limit exceeded."
///       },
///       "501": {
///         "description": "Unsupported video channel, notification contract, mixed inline/ingested inputs or unsupported ingested/inspected-inline idempotency; no upstream dispatch."
///       },
///       "503": {
///         "description": "Qualified offer, original route or storage unavailable."
///       }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub(in crate::web) async fn create(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<axum::response::Response, ApiError> {
    let _in_flight = state.track_inference();
    let principal = state
        .authorize_invocation_headers(&headers, "video")
        .await?;
    let identity = submission_identity(&headers, &body)?;
    create_as(state, body, principal, identity, None).await
}

pub(super) struct SubmissionIdentity {
    pub(super) key: Vec<u8>,
    pub(super) request: Vec<u8>,
}

pub(super) fn submission_identity(
    headers: &HeaderMap,
    body: &Value,
) -> Result<Option<SubmissionIdentity>, ApiError> {
    use sha2::{Digest, Sha256};
    let mut values = headers.get_all("idempotency-key").iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    let key = value.as_bytes();
    if values.next().is_some()
        || key.is_empty()
        || key.len() > 128
        || !key.iter().all(|b| b.is_ascii_graphic())
    {
        return Err(ApiError::invalid_request(
            "Use one Idempotency-Key containing 1 to 128 visible ASCII characters",
        ));
    }
    let mut canonical = body.clone();
    canonical.sort_all_objects();
    let document = serde_json::to_vec(&canonical)
        .map_err(|_| ApiError::invalid_request("Invalid video request"))?;
    Ok(Some(SubmissionIdentity {
        key: Sha256::digest(key).to_vec(),
        request: Sha256::digest(document).to_vec(),
    }))
}

async fn replay_submission(
    state: &AppState,
    principal: &niu_storage::Principal,
    attempt: Uuid,
    model: &str,
) -> Result<axum::response::Response, ApiError> {
    let saved = state
        .store
        .media_job_state_for_key(principal, attempt)
        .await
        .map_err(ApiError::from_store)?;
    // Preparation may still be running, or the original process may have died
    // before dispatch. Neither case grants a retry permission to submit.
    use axum::response::IntoResponse;
    let mut response = (
        axum::http::StatusCode::ACCEPTED,
        Json(saved.unwrap_or_else(|| {
            serde_json::json!({"id":attempt,"object":"video.job","model":model,
            "status":"submission_unknown"})
        })),
    )
        .into_response();
    if let Ok(value) = attempt.to_string().parse() {
        response.headers_mut().insert("x-niu-attempt-id", value);
    }
    Ok(response)
}

pub(super) async fn create_as(
    state: AppState,
    mut body: Value,
    principal: niu_storage::Principal,
    identity: Option<SubmissionIdentity>,
    expected_owner_funded: Option<bool>,
) -> Result<axum::response::Response, ApiError> {
    if !principal.invocation_allowed() {
        return Err(ApiError::from_store(
            niu_storage::StoreError::InvocationDenied,
        ));
    }
    if !principal.allows_invocation_protocol("video") {
        return Err(ApiError::invocation_protocol_not_authorized());
    }
    let model = body
        .get("model")
        .and_then(Value::as_str)
        .ok_or_else(|| ApiError::invalid_request("A video model is required"))?
        .to_owned();
    let model = model.as_str();
    if !principal.allows_model(model) {
        return Err(ApiError::not_found());
    }
    let scope = principal.scope();
    if let Some(identity) = &identity
        && let Some(attempt) = state
            .store
            .media_submission_attempt(scope, &identity.key, &identity.request)
            .await
            .map_err(ApiError::from_store)?
    {
        return replay_submission(&state, &principal, attempt, model).await;
    }
    if identity.is_some() && has_images(&body) {
        let managed_reference = body["content"].as_array().is_some_and(|items| {
            items
                .iter()
                .any(|item| matches!(item["type"].as_str(), Some("ingested_image")))
        });
        let snapshot = state
            .store
            .guardrail_snapshot(scope, principal.key_id())
            .await
            .map_err(ApiError::from_store)?
            .ok_or_else(|| {
                ApiError::permission_denied_message(
                    "This API key is no longer authorized for workspace video operations",
                )
            })?;
        let workspace_reference = body["content"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item["type"] == "workspace_asset"));
        if managed_reference
            || (!workspace_reference && super::video_images::inspection_required(&snapshot)?)
        {
            return Err(ApiError::unsupported_message(
                "Idempotent video submission does not support locally processed references",
            ));
        }
    }
    let VideoAdmission {
        route,
        selling,
        owner_funded,
        route_generation,
        provider_assets,
        ..
    } = validate_admission(&state, &principal, &body, model).await?;
    if expected_owner_funded.is_some_and(|expected| expected != owner_funded) {
        return Err(ApiError::from_store(niu_storage::StoreError::Conflict));
    }
    let images_present = has_images(&body)
        || provider_assets
            .as_ref()
            .is_some_and(|assets| assets.has_images());
    let references_present = body["content"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item["type"] != "text"));
    let mut text_body = body.clone();
    let content_items = body["content"]
        .as_array()
        .ok_or_else(|| ApiError::invalid_request("Video content must be an array"))?;
    let text_positions: Vec<usize> = content_items
        .iter()
        .enumerate()
        .filter(|(_, item)| item["type"] == "text")
        .map(|(position, _)| position)
        .collect();
    if references_present {
        let managed_reference = body["content"].as_array().is_some_and(|items| {
            items.iter().any(|item| {
                matches!(
                    item["type"].as_str(),
                    Some("ingested_image" | "workspace_asset")
                )
            })
        });
        if text_positions.is_empty() && managed_reference {
            return Err(ApiError::unsupported_message(
                "Locally managed reference video requires a text prompt",
            ));
        }
        text_body["content"] = Value::Array(
            text_positions
                .iter()
                .map(|position| body["content"][*position].clone())
                .collect(),
        );
    }
    let snapshot = super::common::inspect_request_input_with_image_requirements(
        &state,
        &principal,
        model,
        &route.vendor.adapter,
        crate::guardrails::input::Protocol::VideoText,
        &mut text_body,
        images_present,
    )
    .await?;
    if references_present {
        for (index, position) in text_positions.iter().enumerate() {
            body["content"][*position] = text_body["content"][index].clone();
        }
    } else {
        body = text_body;
    }
    if !policy_permits_video_with_images(&snapshot, model, &route.vendor.adapter, images_present) {
        return Err(ApiError::permission_denied_message(
            "This workspace guardrail policy does not permit this API key to run the requested video request",
        ));
    }
    if provider_assets.is_some() && super::video_images::inspection_required(&snapshot)? {
        return Err(ApiError::unsupported_message(
            "Required image inspection cannot inspect remote Provider assets",
        ));
    }
    let provider_log_body = provider_assets.as_ref().map(|_| body.clone());
    let workspace_prepared = super::video_workspace_assets::prepare(&body)?;
    let workspace_log_body = workspace_prepared.has_references().then(|| body.clone());
    let workspace_resolved = if workspace_prepared.has_references() {
        Some(super::video_workspace_assets::resolve(&state, &principal, &workspace_prepared).await?)
    } else {
        None
    };
    if let Some(resolved) = &workspace_resolved {
        body = resolved.body().clone();
    }
    // Redaction must still satisfy the exact schema selected before inspection.
    // Never select another route or tariff after transforming the prompt.
    let schema: niu_media::VideoSchema =
        serde_json::from_value(route.model.capabilities["video_schema"].clone())
            .map_err(|_| ApiError::unsupported())?;
    let prepared = super::video_ingested_images::prepare(&body)?;
    let resolved = if prepared.has_references() {
        Some(
            super::video_ingested_images::resolve(
                &state, &principal, &snapshot, &route, &schema, &prepared,
            )
            .await?,
        )
    } else {
        None
    };
    if let Some(provider) = &provider_assets {
        let mut transport = provider.body().clone();
        for position in &text_positions {
            transport["content"][*position] = body["content"][*position].clone();
        }
        body = transport;
    }
    let ordinary_request = if resolved.is_none() {
        Some(
            {
                let bytes = serde_json::to_vec(&body)
                    .map_err(|_| ApiError::invalid_request("Invalid inspected video request"))?;
                if let Some(provider) = &provider_assets {
                    schema.validate_request_with_provider_assets(
                        &bytes,
                        &provider.trusted_references(),
                    )
                } else {
                    schema.validate_request(&bytes)
                }
            }
            .map_err(|_| {
                ApiError::invalid_request(
                    "The inspected request does not match this model's video schema",
                )
            })?,
        )
    } else {
        None
    };
    let request = resolved
        .as_ref()
        .map(|value| &value.request)
        .or(ordinary_request.as_ref())
        .ok_or_else(ApiError::unavailable)?;
    let cipher = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?;
    let token = cipher
        .open(route.vendor.id, &route.credential_ciphertext)
        .map_err(|_| ApiError::unavailable())?;
    let endpoint = format!(
        "{}/{}",
        route.vendor.api_base.trim_end_matches('/'),
        if schema.channel == niu_media::openrouter::REVISION
            || schema.channel == niu_media::babelark_video::REVISION
        {
            "videos"
        } else {
            "contents/generations/tasks"
        }
    );
    let timeout = std::time::Duration::from_secs(state.config.server.request_timeout_seconds.min(
        if schema.channel == niu_media::babelark_video::REVISION {
            300
        } else {
            60
        },
    ));
    // Verify endpoint policy before committing dispatch intent. Transport repeats
    // this check; if it later fails, intent remains conservatively unresolved.
    crate::upstream::client_for_endpoint(&endpoint, timeout)
        .await
        .map_err(ApiError::from_endpoint)?;
    let images = super::video_images::inspect(&state, &principal, &snapshot, &mut body).await?;
    let image_bindings: Vec<_> = images
        .iter()
        .map(super::video_images::InspectedImage::binding)
        .collect();
    let revision = selling
        .as_ref()
        .map(|rate| rate.pricing.offer().to_owned())
        .unwrap_or_else(|| format!("video:{}:{}", route.vendor.revision, route.model.revision));
    let attempt = if let Some(identity) = &identity {
        let (attempt, fresh) = state
            .store
            .prepare_media_submission_with_generation(
                scope,
                model,
                &revision,
                &identity.key,
                &identity.request,
                route_generation,
            )
            .await
            .map_err(ApiError::from_store)?;
        if !fresh {
            return replay_submission(&state, &principal, attempt, model).await;
        }
        attempt
    } else {
        state
            .store
            .prepare_gateway_attempt_with_generation(
                scope,
                model,
                None,
                &revision,
                route_generation,
            )
            .await
            .map_err(ApiError::from_store)?
            .1
    };
    if owner_funded {
        state
            .store
            .bind_personal_attempt_route(scope, attempt, &route)
            .await
            .map_err(ApiError::from_store)?;
    } else {
        state
            .store
            .bind_provider_offer(
                scope,
                attempt,
                model,
                &route.model.upstream_model,
                Some(&route.vendor.api_base),
            )
            .await
            .map_err(ApiError::from_inference_store)?;
    }
    state
        .store
        .pin_media_recovery_route(scope, attempt)
        .await
        .map_err(ApiError::from_store)?;
    state
        .store
        .pin_media_output_snapshot(scope, attempt, request)
        .await
        .map_err(ApiError::from_store)?;
    state
        .store
        .require_media_dispatch_route(scope, attempt, &route)
        .await
        .map_err(ApiError::from_store)?;
    state
        .store
        .bind_inspected_guardrails(scope, attempt, principal.key_id(), &snapshot)
        .await
        .map_err(ApiError::from_store)?;
    state
        .store
        .set_attempt_dispatch_provider(scope, attempt, &route.vendor.adapter)
        .await
        .map_err(ApiError::from_store)?;
    if !image_bindings.is_empty() {
        state
            .store
            .bind_image_request(&principal, attempt, &snapshot, request, &image_bindings)
            .await
            .map_err(ApiError::from_store)?;
    }
    if let Some(rate) = &selling {
        state
            .store
            .bind_and_reserve_customer_video_rate(scope, attempt, &route, rate)
            .await
            .map_err(ApiError::from_inference_store)?;
    }
    let dispatch = if let Some(provider) = &provider_assets {
        let assets = provider.dispatch_references();
        state
            .store
            .mark_workspace_provider_assets_video_dispatched(
                &principal,
                attempt,
                niu_storage::WorkspaceProviderAssetVideoDispatch {
                    snapshot: &snapshot,
                    route: &route,
                    request,
                    assets: &assets,
                },
            )
            .await
    } else if let Some(workspace) = &workspace_resolved {
        let references: Vec<_> = workspace
            .references
            .iter()
            .map(|reference| niu_storage::WorkspaceAssetVideoReference {
                position: reference.position,
                asset_id: reference.asset_id,
                content_sha256: reference.content_sha256.clone(),
                observed_revision: reference.revision,
            })
            .collect();
        state
            .store
            .mark_workspace_asset_video_dispatched(
                &principal,
                attempt,
                niu_storage::WorkspaceAssetVideoDispatch {
                    snapshot: &snapshot,
                    request,
                    approvals: &image_bindings,
                    assets: &references,
                },
            )
            .await
    } else if let Some(resolved) = &resolved {
        let selected = niu_storage::IngestedImageRoute {
            vendor_id: route.vendor.id,
            vendor_revision: route.vendor.revision,
            model_alias: &route.model.alias,
            model_revision: route.model.revision,
            channel: &schema.channel,
        };
        let detectors: Vec<_> = state
            .image_detectors
            .iter()
            .map(|(name, runtime)| (name.as_str(), runtime))
            .collect();
        let references: Vec<_> = resolved
            .images
            .iter()
            .map(|image| niu_storage::IngestedVideoImage {
                position: image.position,
                input: &image.input,
                reference: &image.reference,
            })
            .collect();
        state
            .store
            .mark_ingested_video_dispatched(
                &principal,
                attempt,
                niu_storage::IngestedVideoDispatch {
                    snapshot: &snapshot,
                    route: &selected,
                    detectors: &detectors,
                    request,
                    images: &references,
                },
            )
            .await
    } else if image_bindings.is_empty() {
        state.store.mark_dispatched(&principal, attempt).await
    } else {
        state
            .store
            .mark_image_dispatched(&principal, attempt, &snapshot, request, &image_bindings)
            .await
    };
    if let Err(error) = dispatch {
        if selling.is_some() {
            // Only confirmed pre-dispatch failure can release this hold. The
            // storage method rejects ambiguous dispatch/transaction outcomes.
            let _ = state
                .store
                .release_nonexecuted_customer_balance(scope, attempt)
                .await;
        }
        return Err(ApiError::from_store(error));
    }
    let clock = TransportClock::start();
    let result = niu_media::submission::submit_job(
        &endpoint,
        &token,
        &schema.channel,
        request,
        64 * 1024,
        timeout,
    )
    .await;
    let upstream_http_status = match &result {
        Err(
            niu_media::submission::SubmissionError::UncertainHttpStatus(status)
            | niu_media::submission::SubmissionError::UncertainHttpResponse { status, .. },
        ) => Some(i32::from(*status)),
        _ => None,
    };
    let diagnostic = match &result {
        Err(niu_media::submission::SubmissionError::UncertainHttpResponse {
            diagnostic, ..
        }) => Some(niu_storage::MediaTransportDiagnostic {
            upstream_error_code: diagnostic.error_code.clone(),
            upstream_request_id: diagnostic.request_id.clone(),
        }),
        _ => None,
    };
    clock
        .save_with_diagnostics(
            &state,
            scope,
            attempt,
            "submission",
            result.is_ok(),
            (upstream_http_status, diagnostic.as_ref()),
        )
        .await;
    let bound = match result {
        Ok(receipt) => state
            .store
            .bind_media_job(
                scope,
                attempt,
                receipt.upstream_job(),
                request.schema_revision(),
            )
            .await
            .is_ok(),
        Err(error) => {
            let status = match error {
                niu_media::submission::SubmissionError::UncertainHttpStatus(status)
                | niu_media::submission::SubmissionError::UncertainHttpResponse {
                    status, ..
                } => Some(status),
                _ => None,
            };
            if let Some(status) = status {
                // Persist only a bounded status/classification, never the
                // upstream body, URL or credential. The pinned media route
                // excludes text nonexecution/retry classification in storage.
                let failure = niu_storage::RequestFailure {
                    kind: niu_storage::RequestFailureKind::UpstreamHttpError,
                    upstream_http_status: Some(status),
                    transport_phase: None,
                };
                if state
                    .store
                    .save_request_failure(scope, attempt, failure)
                    .await
                    .is_err()
                {
                    tracing::error!(attempt_id = %attempt, "video submission failure classification persistence failed");
                }
            }
            false
        }
    };
    if !bound {
        // Dispatch intent already committed. Preserve the client recovery
        // reference even when receipt persistence temporarily fails; never
        // convert an uncertain paid submission into a retryable create error.
        if state
            .store
            .record_media_submission_uncertainty(scope, attempt)
            .await
            .is_err()
        {
            tracing::error!(attempt_id = %attempt, "video uncertainty marker persistence failed");
        }
    }
    use axum::response::IntoResponse;
    let mut response = (
        axum::http::StatusCode::ACCEPTED,
        Json(serde_json::json!({
            "id":attempt,"object":"video.job","model":model,
            "status":if bound {"unknown"} else {"submission_unknown"}
        })),
    )
        .into_response();
    if let Ok(value) = attempt.to_string().parse() {
        response.headers_mut().insert("x-niu-attempt-id", value);
    }
    // Only the inspected customer request belongs in Logs. Upstream transport
    // bodies, credentials and result references have a different trust boundary.
    // Replays return above and cannot replace the original capture or its expiry.
    // Keep the inspected prompt and original library references; never duplicate
    // privately resolved material bytes into the customer request capture.
    if let Some(original) = provider_log_body.or(workspace_log_body) {
        body = original;
    }
    crate::request_payloads::remove_credentials(&mut body);
    if crate::inference_schema::json_serialized_len_within(&body, 1_048_576).is_ok() {
        response
            .extensions_mut()
            .insert(crate::request_payloads::InspectedRequestPayload(body));
    }
    Ok(response)
}

/// Explicit single-query refresh, never a generation retry. The opt-in worker
/// uses this same durable evidence path for personal and prepaid jobs.
pub(in crate::web) async fn refresh(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let _in_flight = state.track_inference();
    let principal = state.authorize_api_headers(&headers).await?;
    refresh_for_principal(&state, &principal, id)
        .await
        .map(Json)
}

pub(crate) async fn refresh_for_principal(
    state: &AppState,
    principal: &niu_storage::Principal,
    id: Uuid,
) -> Result<Value, ApiError> {
    refresh_with_results(state, principal, id)
        .await
        .map(|(saved, _)| saved)
}

type RefreshResult = Result<(Value, Vec<(niu_storage::MediaResultKind, Vec<u8>)>), ApiError>;
type CoalescedRefreshResult = Result<Vec<(niu_storage::MediaResultKind, Vec<u8>)>, ApiError>;
type RefreshKey = (Uuid, Uuid, Uuid);

static IN_FLIGHT_REFRESHES: std::sync::LazyLock<
    std::sync::Mutex<
        std::collections::HashMap<
            RefreshKey,
            tokio::sync::watch::Receiver<Option<CoalescedRefreshResult>>,
        >,
    >,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

struct RefreshFlightGuard {
    key: RefreshKey,
}

impl Drop for RefreshFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = IN_FLIGHT_REFRESHES.lock() {
            guard.remove(&self.key);
        }
    }
}

async fn authorize_refresh_for_principal(
    state: &AppState,
    principal: &niu_storage::Principal,
    id: Uuid,
) -> Result<(Value, niu_storage::MediaRecoveryRoute, bool), ApiError> {
    let scope = principal.scope();
    let saved = state
        .store
        .media_job_state_for_key(principal, id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    let route = state
        .store
        .media_recovery_route(scope, id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(|| ApiError::from_store(niu_storage::StoreError::Unresolved))?;
    let owner = state
        .store
        .personal_vendor_organization(route.vendor_id)
        .await
        .map_err(ApiError::from_store)?;
    let internal_shared = state.operating_mode == crate::state::OperatingMode::Internal
        && state
            .store
            .vendor_access_scope(route.vendor_id)
            .await
            .map_err(ApiError::from_store)?
            == Some(niu_storage::VendorAccessScope::Internal);
    let owner_funded = owner.is_some();
    let owned_by_workspace = owner == Some(scope.organization_id) || internal_shared;
    let priced = state
        .store
        .customer_media_is_priced(scope, id)
        .await
        .map_err(ApiError::from_store)?;
    let openrouter = route.channel == niu_media::openrouter::REVISION;
    let babelark = route.channel == niu_media::babelark_video::REVISION;
    if (route.channel != "ark-direct-v1" && !openrouter && !babelark)
        || (openrouter && (route.adapter != "openrouter" || priced || !owned_by_workspace))
        || (babelark && (priced || !owner_funded || !owned_by_workspace))
        || (!owned_by_workspace && !(!owner_funded && priced))
    {
        return Err(ApiError::unsupported_message(
            "This video recovery channel is not implemented",
        ));
    }
    let snapshot = state
        .store
        .guardrail_snapshot(scope, principal.key_id())
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(|| {
            ApiError::permission_denied_message(
                "This API key is no longer authorized for workspace video operations",
            )
        })?;
    for stored in [&snapshot.workspace_policy, &snapshot.key_policy]
        .into_iter()
        .flatten()
    {
        let policy: crate::guardrails::PolicyDraft = serde_json::from_value(stored.clone())
            .map_err(|_| {
                ApiError::permission_denied_message(
                    "This workspace guardrail policy could not be evaluated for this API key",
                )
            })?;
        if policy.validate_shape().is_err()
            || !crate::guardrails::EffectiveAccess::compose([policy.models])
                .permits(saved["model"].as_str().ok_or_else(ApiError::not_found)?)
            || !crate::guardrails::EffectiveAccess::compose([policy.providers])
                .permits(&route.adapter)
        {
            return Err(ApiError::permission_denied_message(
                "This workspace guardrail policy does not permit this API key to access this video job",
            ));
        }
    }
    Ok((saved, route, openrouter))
}

/// An explicit query can return new delivery references even when the old cache expired.
pub(super) async fn refresh_with_results(
    state: &AppState,
    principal: &niu_storage::Principal,
    id: Uuid,
) -> RefreshResult {
    let (_initial_saved, route, openrouter) =
        authorize_refresh_for_principal(state, principal, id).await?;
    let scope = principal.scope();
    let key = (scope.organization_id, scope.project_id, id);
    let flight = {
        let mut map = IN_FLIGHT_REFRESHES
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(rx) = map.get(&key).cloned() {
            Ok(rx)
        } else {
            let (tx, rx) = tokio::sync::watch::channel(None);
            map.insert(key, rx);
            Err(tx)
        }
    };
    let results = match flight {
        Ok(mut rx) => {
            let mut joined = None;
            loop {
                let ready = rx.borrow_and_update().clone();
                if let Some(result) = ready {
                    joined = Some(result);
                    break;
                }
                if rx.changed().await.is_err() {
                    break;
                }
            }
            match joined {
                Some(result) => result?,
                None => query_and_apply_refresh(state, scope, id, &route, openrouter).await?,
            }
        }
        Err(tx) => {
            let _guard = RefreshFlightGuard { key };
            let result = query_and_apply_refresh(state, scope, id, &route, openrouter).await;
            let _ = tx.send(Some(result.clone()));
            result?
        }
    };
    let saved = state
        .store
        .media_job_state_for_key(principal, id)
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;
    Ok((saved, results))
}

async fn query_and_apply_refresh(
    state: &AppState,
    scope: niu_storage::TenantScope,
    id: Uuid,
    route: &niu_storage::MediaRecoveryRoute,
    openrouter: bool,
) -> CoalescedRefreshResult {
    let babelark = route.channel == niu_media::babelark_video::REVISION;
    let cipher = state
        .vendor_cipher
        .as_ref()
        .ok_or_else(ApiError::unavailable)?;
    let token = cipher
        .open(route.vendor_id, &route.credential_ciphertext)
        .map_err(|_| ApiError::unavailable())?;
    let mut endpoint = if babelark {
        url::Url::parse(&format!(
            "{}/videos/{}",
            route.api_base.trim_end_matches('/'),
            route.upstream_job_id
        ))
    } else {
        url::Url::parse(&format!(
            "{}/contents/generations/tasks",
            route.api_base.trim_end_matches('/')
        ))
    }
    .map_err(|_| ApiError::unavailable())?;
    if !babelark {
        endpoint
            .path_segments_mut()
            .map_err(|_| ApiError::unavailable())?
            .push(&route.upstream_job_id);
    }
    let protocol = niu_media::query::DirectQueryProtocol {
        revision: if babelark {
            niu_media::babelark_video::REVISION.into()
        } else {
            "ark-direct-v1".into()
        },
        meter: if babelark {
            "seconds".into()
        } else {
            "video_tokens".into()
        },
        maximum_body_bytes: 64 * 1024,
        maximum_url_bytes: 8192,
    };
    let clock = TransportClock::start();
    let result = if openrouter {
        niu_media::openrouter::query_job(
            &route.api_base,
            &token,
            &route.upstream_job_id,
            &route.upstream_model,
            std::time::Duration::from_secs(state.config.server.request_timeout_seconds.min(60)),
        )
        .await
    } else if babelark {
        niu_media::babelark_video::query_job(
            &route.api_base,
            &token,
            &route.upstream_job_id,
            &route.upstream_model,
            std::time::Duration::from_secs(state.config.server.request_timeout_seconds.min(60)),
        )
        .await
    } else {
        niu_media::transport::query_job(
            &protocol,
            endpoint.as_str(),
            &token,
            &route.upstream_job_id,
            &route.upstream_model,
            std::time::Duration::from_secs(state.config.server.request_timeout_seconds.min(60)),
        )
        .await
    };
    clock
        .save(
            state,
            scope,
            id,
            "query",
            result.is_ok(),
            match &result {
                Err(niu_media::transport::QueryTransportError::HttpStatus(status)) => {
                    Some(i32::from(*status))
                }
                _ => None,
            },
        )
        .await;
    let observation = result.map_err(|_| {
        ApiError::upstream_message(
            "Video status could not be refreshed; the original job remains unchanged",
        )
    })?;
    let mut results = Vec::new();
    if observation.status == niu_media::query::QueryStatus::Succeeded {
        for (kind, url) in [
            (niu_storage::MediaResultKind::Video, observation.video_url()),
            (
                niu_storage::MediaResultKind::LastFrame,
                observation.last_frame_url(),
            ),
        ] {
            if let Some(url) = url {
                let encrypted = cipher
                    .seal_media_result(scope, id, kind, url)
                    .map_err(|_| ApiError::unavailable())?;
                results.push((kind, encrypted));
            }
        }
    }
    state
        .store
        .apply_media_query_observation_with_results(scope, id, &observation, &results)
        .await
        .map_err(ApiError::from_store)?;
    Ok(results)
}

pub(super) struct TransportClock {
    start: std::time::Instant,
    unix_ms: Option<i64>,
}
impl TransportClock {
    pub(super) fn start() -> Self {
        Self {
            start: std::time::Instant::now(),
            unix_ms: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()
                .and_then(|v| i64::try_from(v.as_millis()).ok()),
        }
    }
    pub(super) async fn save(
        self,
        state: &AppState,
        scope: niu_storage::TenantScope,
        id: Uuid,
        phase: &'static str,
        received: bool,
        upstream_http_status: Option<i32>,
    ) {
        self.save_with_diagnostics(
            state,
            scope,
            id,
            phase,
            received,
            (upstream_http_status, None),
        )
        .await;
    }
    async fn save_with_diagnostics(
        self,
        state: &AppState,
        scope: niu_storage::TenantScope,
        id: Uuid,
        phase: &'static str,
        received: bool,
        response: (Option<i32>, Option<&niu_storage::MediaTransportDiagnostic>),
    ) {
        let (upstream_http_status, diagnostic) = response;
        let Some(started_unix_ms) = self.unix_ms else {
            return;
        };
        let Ok(elapsed_ms) = i64::try_from(self.start.elapsed().as_millis()) else {
            return;
        };
        let timing = niu_storage::MediaTransportTiming {
            id: Uuid::new_v4(),
            phase,
            started_unix_ms,
            elapsed_ms,
            received,
            upstream_http_status,
        };
        if state
            .store
            .record_media_transport_timing_with_diagnostics(scope, id, &timing, diagnostic)
            .await
            .is_err()
        {
            tracing::error!(
                attempt_id = %id,
                phase,
                received,
                upstream_http_status = ?upstream_http_status,
                "video transport timing persistence failed"
            );
        }
    }
}

pub(in crate::web) async fn timings(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let principal = state
        .authorize_api_headers_with_permission(&headers, niu_storage::AdminPermission::Read)
        .await?;
    state
        .store
        .media_transport_timings_for_key(&principal, id)
        .await
        .map_err(ApiError::from_store)?
        .map(Json)
        .ok_or_else(ApiError::not_found)
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    use serde_json::json;

    fn snapshot() -> niu_storage::GuardrailSnapshot {
        niu_storage::GuardrailSnapshot {
            input_detector_decision_ids: vec![],
            input_outcome: None,
            input_elapsed_ms: None,
            workspace_revision: None,
            workspace_policy: None,
            key_assignment_revision: None,
            key_policy_revision: None,
            key_policy: None,
        }
    }
    fn policy() -> Value {
        json!({"schema_version":1,"name":"Video access","models":{"mode":"allow_all"},"providers":{"mode":"allow_all"}})
    }
    #[test]
    fn video_policy_never_weakens_key_or_workspace_access() {
        let mut snapshot = snapshot();
        assert!(policy_permits_video(&snapshot, "video", "openai"));
        let mut local_rules = policy();
        local_rules["input_rules"] = json!([{"pattern":"secret","action":"redact"}]);
        snapshot.workspace_policy = Some(local_rules);
        assert!(policy_permits_video(&snapshot, "video", "openai"));
        snapshot.workspace_policy = Some(policy());
        let mut restricted = policy();
        restricted["models"] = json!({"mode":"allow_list","values":["other"]});
        snapshot.key_policy = Some(restricted.clone());
        assert!(!policy_permits_video(&snapshot, "video", "openai"));
        snapshot.key_policy = Some(policy());
        snapshot.workspace_policy = Some(restricted);
        assert!(!policy_permits_video(&snapshot, "video", "openai"));
        let mut provider = policy();
        provider["providers"] = json!({"mode":"deny_all"});
        snapshot.workspace_policy = Some(provider);
        assert!(!policy_permits_video(&snapshot, "video", "openai"));
    }
    #[test]
    fn unsupported_inspection_and_malformed_policies_fail_closed() {
        for value in [
            json!({"output":{"mode":"observe_only","rules":[]}}),
            json!({"output":{"mode":"buffered_full","rules":[]}}),
            json!({"schema_version":999}),
            json!({"unknown_setting":true}),
        ] {
            let mut configured = policy();
            for (key, value) in value.as_object().unwrap() {
                configured[key] = value.clone();
            }
            let mut state = snapshot();
            state.workspace_policy = Some(configured.clone());
            assert!(!policy_permits_video(&state, "video", "openai"));
            state.workspace_policy = None;
            state.key_policy = Some(configured);
            assert!(!policy_permits_video(&state, "video", "openai"));
        }
    }
}
