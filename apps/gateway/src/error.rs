use axum::{Json, http::StatusCode, response::IntoResponse};
use serde_json::{Value, json};
use std::borrow::Cow;

#[derive(Clone, Debug)]
pub struct ApiError {
    status: StatusCode,
    kind: &'static str,
    message: Cow<'static, str>,
    failure: Option<niu_storage::RequestFailure>,
    retry_after_seconds: Option<u32>,
}

/// Sanitized integer Retry-After seconds from an upstream rejection (1..=300).
#[derive(Clone, Copy, Debug)]
pub(crate) struct UpstreamRetryAfterSeconds(pub(crate) u32);

impl ApiError {
    /// Customer-facing inference storage error mapping. Prevents internal
    /// platform-currency configuration instructions ("Admin → Account balances")
    /// from leaking as HTTP 400 client errors on customer inference endpoints.
    pub fn from_inference_store(error: niu_storage::StoreError) -> Self {
        if let niu_storage::StoreError::Database(ref database) = error {
            if let Some(mapped) = niu_storage::trigger_error::classify(database) {
                return Self::from_inference_store(mapped);
            }
            if let Some(mapped) =
                niu_storage::trigger_error::classify_integrity_or_concurrency(database)
            {
                return Self::from_inference_store(mapped);
            }
        }
        match error {
            niu_storage::StoreError::PlatformCurrencyMismatch => {
                tracing::error!(
                    "customer inference rejected due to platform currency mismatch in configured route pricing"
                );
                Self {
                    failure: None,
                    status: StatusCode::SERVICE_UNAVAILABLE,
                    kind: "service_not_ready",
                    message: Cow::Borrowed(
                        "This model's pricing is not aligned with the deployment currency; contact the platform administrator",
                    ),
                    retry_after_seconds: None,
                }
            }
            other => Self::from_store(other),
        }
    }

    pub fn spending_limit_below_committed() -> Self {
        Self {
            failure: None,
            status: StatusCode::CONFLICT,
            kind: "spending_limit_below_committed",
            message: Cow::Borrowed(
                "Spending limit cannot be lower than the amount already used in this period.",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn protocol_apply_conflict() -> Self {
        Self {
            failure: None,
            status: StatusCode::CONFLICT,
            kind: "protocol_apply_conflict",
            message: Cow::Borrowed(
                "Protocols were checked but could not be saved because the model or connection changed. Review recorded expenses and refresh the model before another check.",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn conflict_message(message: &'static str) -> Self {
        Self {
            failure: None,
            status: StatusCode::CONFLICT,
            kind: "conflict_error",
            message: Cow::Borrowed(message),
            retry_after_seconds: None,
        }
    }

    pub fn from_store(error: niu_storage::StoreError) -> Self {
        // Storage methods translate trigger failures they observe. This catch
        // keeps errors returned from custom SQL in other paths on the same
        // table instead of exposing a generic storage failure.
        if let niu_storage::StoreError::Database(ref database) = error {
            if let Some(mapped) = niu_storage::trigger_error::classify(database) {
                return Self::from_store(mapped);
            }
            if let Some(mapped) =
                niu_storage::trigger_error::classify_integrity_or_concurrency(database)
            {
                return Self::from_store(mapped);
            }
        }
        match error {
            niu_storage::StoreError::LastRootAdministrator => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "last_root_administrator",
                message: Cow::Borrowed("At least one active root administrator must remain"),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::AdministratorAccountNotFound => Self {
                failure: None,
                status: StatusCode::NOT_FOUND,
                kind: "administrator_account_not_found",
                message: Cow::Borrowed("No active user account matches that email address"),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::RequestExportTooLarge => Self::export_too_large(),
            niu_storage::StoreError::CandidatePriceMissing => Self {
                kind: "candidate_price_missing",
                ..Self::invalid_request("Candidate model pricing is not configured")
            },
            niu_storage::StoreError::InvalidVendor => {
                Self::invalid_request("Invalid vendor or model configuration")
            }
            niu_storage::StoreError::SafeKeyRotationRequired => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "safe_key_rotation_required",
                message: Cow::Borrowed(
                    "Direct API key overwrite via PUT is forbidden for connections already in service. Use POST /api/v1/admin/providers/connections/{id}/rotate to verify a replacement candidate key before cutover.",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::ResumeReverificationRequired => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "resume_reverification_required",
                message: Cow::Borrowed(
                    "Paused connections must be re-verified via POST /api/v1/admin/providers/connections/{id}/resume before enabling.",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::DuplicateCredential => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "duplicate_credential",
                message: Cow::Borrowed(
                    "This API key matches an existing credential and cannot be re-submitted directly.",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::EvaluationBindingMismatch => Self::invalid_request(
                "Evaluation sample does not match the pinned definition or effective request fingerprint. Inspect the evaluation revision and sample before retrying.",
            ),
            niu_storage::StoreError::EvaluationGrantRequired => {
                Self::api_key_scope_denied("evaluations:read")
            }
            niu_storage::StoreError::InvalidObservation => Self::invalid_request(
                "Invalid execution record version, graph, identifiers or size",
            ),
            niu_storage::StoreError::InvalidLedgerHistoryQuery => {
                Self::invalid_request("Invalid ledger history filters, time range or page size")
            }
            niu_storage::StoreError::InvalidSupplierHistoryQuery => {
                Self::invalid_request("Invalid Provider history filters, time range or page size")
            }
            niu_storage::StoreError::PurchaseAboveRetail => Self::invalid_request(
                "Cost exceeds a selling price or promotion. Review selling prices before raising cost.",
            ),
            niu_storage::StoreError::InvalidPrice => {
                Self::invalid_request("Invalid price, currency or monetary amount")
            }
            niu_storage::StoreError::PlatformCurrencyMismatch => Self::invalid_request(
                "Use the configured platform currency. Configure it once in Admin → Account balances.",
            ),
            niu_storage::StoreError::InvalidProviderSettlement => Self::invalid_request(
                "Choose one currency and a valid cutoff. Do not combine attempt IDs with currency, cutoff or period fields.",
            ),
            niu_storage::StoreError::NoProviderSettlementEarnings => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "no_settlement_earnings",
                message: Cow::Borrowed(
                    "No unpaid earnings match the selected currency and cutoff. Refresh the unpaid balance and try again.",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::ProviderSettlementOverflow => Self::invalid_request(
                "The selected earnings exceed the supported settlement amount. Narrow the currency or cutoff.",
            ),
            niu_storage::StoreError::InvalidCustomerUnit => Self::invalid_request(
                "Use a valid Credits definition, exact quantity, conversion and future expiry",
            ),
            niu_storage::StoreError::UnsupportedTokenPricing => Self {
                failure: None,
                status: StatusCode::UNPROCESSABLE_ENTITY,
                kind: "unsupported_token_pricing",
                message: Cow::Borrowed(
                    "This route requires token usage categories unavailable through the selected protocol",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::BudgetExceeded => Self {
                failure: None,
                status: StatusCode::PAYMENT_REQUIRED,
                kind: "budget_exceeded",
                message: Cow::Borrowed("Insufficient available funds for this request"),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::ProcurementUnavailable => Self {
                failure: None,
                status: StatusCode::SERVICE_UNAVAILABLE,
                kind: "service_not_ready",
                message: Cow::Borrowed(
                    "This service is not ready to process the request; contact the platform administrator",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::UnconfirmedGeneration => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "usage_reconciliation_incomplete",
                message: Cow::Borrowed(
                    "Provider metadata does not confirm a completed generation; usage and charges remain unresolved",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::UsageReconciliationIdentityMismatch => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "usage_reconciliation_identity_mismatch",
                message: Cow::Borrowed(
                    "Provider usage evidence does not match the captured request identity; usage and charges remain unresolved",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::GuardrailAdmissionConflict => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "guardrail_admission_conflict",
                message: Cow::Borrowed(
                    "Guardrail policy rejected dispatch after request inspection; submit a new request under the current policy",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::KeyRequestRateDisabled => Self {
                failure: None,
                status: StatusCode::TOO_MANY_REQUESTS,
                kind: "key_request_rate_disabled",
                message: Cow::Borrowed(
                    "This API key's request rate is configured as zero; an authorized administrator must change the policy before requests can proceed",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::InvocationDenied => Self {
                failure: None,
                status: StatusCode::FORBIDDEN,
                kind: "invocation_not_authorized",
                message: Cow::Borrowed(
                    "This connection can discover or manage authorized resources but cannot invoke models. Request invocation approval from the workspace owner before running a model.",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::VendorRequestRateDisabled => Self {
                failure: None,
                status: StatusCode::TOO_MANY_REQUESTS,
                kind: "upstream_request_rate_disabled",
                message: Cow::Borrowed(
                    "The upstream credential's request rate is configured as zero; a platform administrator must change the policy before requests can proceed",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::KeyTokenRateExceeded => Self {
                failure: None,
                status: StatusCode::TOO_MANY_REQUESTS,
                kind: "key_token_rate_exceeded",
                message: Cow::Borrowed(
                    "This API key's token budget is exhausted; wait for known usage to expire or resolve unknown usage",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::KeyTokenBoundRequired => Self {
                failure: None,
                status: StatusCode::UNPROCESSABLE_ENTITY,
                kind: "key_token_bound_required",
                message: Cow::Borrowed(
                    "Token admission requires supported text input with an explicit output limit and bounded prior usage",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::KeyConcurrencyExceeded => Self {
                failure: None,
                status: StatusCode::TOO_MANY_REQUESTS,
                kind: "key_concurrency_exceeded",
                message: Cow::Borrowed(
                    "This API key has reached its concurrent request limit; wait for active work to finish or resolve uncertain requests",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::VendorRequestRateExceeded => Self {
                failure: None,
                status: StatusCode::TOO_MANY_REQUESTS,
                kind: "upstream_request_rate_exceeded",
                message: Cow::Borrowed(
                    "The selected upstream route has reached its rolling 60-second request limit; retry after 60 seconds",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::KeyRequestRateExceeded => Self {
                failure: None,
                status: StatusCode::TOO_MANY_REQUESTS,
                kind: "key_request_rate_exceeded",
                message: Cow::Borrowed(
                    "This API key's rolling 60-second request limit is exhausted; retry after 60 seconds",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::KeyIpDenied => Self {
                failure: None,
                status: StatusCode::FORBIDDEN,
                kind: "key_ip_not_allowed",
                message: Cow::Borrowed("This API key does not allow the request source address"),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::KeySpendingLimitExceeded => Self {
                failure: None,
                status: StatusCode::PAYMENT_REQUIRED,
                kind: "key_spending_limit_exceeded",
                message: Cow::Borrowed("This API key's customer spending limit is exhausted"),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::WorkspaceSpendingLimitExceeded => Self {
                failure: None,
                status: StatusCode::PAYMENT_REQUIRED,
                kind: "workspace_spending_limit_exceeded",
                message: Cow::Borrowed("This request exceeds the workspace spending limit"),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::Unresolved => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "reconciliation_required",
                message: Cow::Borrowed("Execution or usage evidence remains unresolved"),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::AgentAuthorizationPollLimited => Self::sign_in_limited(),
            niu_storage::StoreError::Unauthorized => Self::unauthorized(),
            niu_storage::StoreError::InvalidAccount => {
                Self::invalid_request("Invalid account or quota configuration")
            }
            niu_storage::StoreError::AssetLibraryCapacityExceeded => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "asset_library_capacity_exceeded",
                message: Cow::Borrowed(
                    "Workspace material storage is full; delete retained materials before uploading",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::ImageSourceCapacityExceeded => Self {
                failure: None,
                status: StatusCode::SERVICE_UNAVAILABLE,
                kind: "image_source_capacity_exceeded",
                message: Cow::Borrowed(
                    "Image source storage is temporarily full. Try again after content expires or is erased",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::AccountUnavailable => Self {
                failure: None,
                status: StatusCode::SERVICE_UNAVAILABLE,
                kind: "account_unavailable",
                message: Cow::Borrowed("The selected account is unavailable"),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::InvalidKey => {
                Self::invalid_request("Invalid key name, model permissions, or lifetime")
            }
            niu_storage::StoreError::InvalidGatewayAdmissionBatch => {
                Self::invalid_request("Invalid gateway admission batch")
            }
            niu_storage::StoreError::InvalidOperator => {
                Self::invalid_request("Invalid operator name, role, or session lifetime")
            }
            niu_storage::StoreError::InvalidRegistration => Self::invalid_request(
                "Enter a valid name, email, organization or workspace name, note, and a password of 8 to 1024 bytes",
            ),
            niu_storage::StoreError::InvalidRegistrationQuery => {
                Self::invalid_request("Invalid registration status filter, cursor, or page size")
            }
            niu_storage::StoreError::RegistrationDisabled => Self::registration_disabled(),
            niu_storage::StoreError::RegistrationEmailExists => Self::registration_email_exists(),
            niu_storage::StoreError::InvalidInvitation => Self::invalid_request(
                "Enter a valid recipient email, role, workspace scope and invitation expiry",
            ),
            niu_storage::StoreError::InvitationUnavailable => Self {
                failure: None,
                status: StatusCode::NOT_FOUND,
                kind: "invitation_unavailable",
                message: Cow::Borrowed(
                    "This invitation is invalid, expired, canceled, already used, or no longer authorized. Ask the organization owner for a new invitation.",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::InvitationIdentityMismatch => Self {
                failure: None,
                status: StatusCode::FORBIDDEN,
                kind: "invitation_identity_mismatch",
                message: Cow::Borrowed("Sign in with the email this invitation was issued to"),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::InvitationRecipientAlreadyMember => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "invitation_recipient_already_member",
                message: Cow::Borrowed(
                    "This email already belongs to a member of this organization. Change the existing member's role instead of inviting them again.",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::InvitationAuthorityLost => Self {
                failure: None,
                status: StatusCode::FORBIDDEN,
                kind: "invitation_authority_lost",
                message: Cow::Borrowed(
                    "Invitation authority changed. Ask an organization owner to create a new invitation.",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::InvitationAlreadyAccepted => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "invitation_already_accepted",
                message: Cow::Borrowed(
                    "This invitation has already been accepted. Manage the member in the member list.",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::InvalidPlatformAuditQuery => {
                Self::invalid_request("Invalid platform audit category, cursor, or page size")
            }
            niu_storage::StoreError::InvalidOperatorAuditQuery => {
                Self::invalid_request("Invalid operator audit cursor or page size")
            }
            niu_storage::StoreError::InvalidGenerationsInput => {
                Self::invalid_request("Invalid Generations session input or page cursor")
            }
            niu_storage::StoreError::InvalidMediaQuery => {
                Self::invalid_request("Invalid video history cursor or page size")
            }
            niu_storage::StoreError::WorkspaceNotEmpty => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "workspace_not_empty",
                message: Cow::Borrowed(
                    "This workspace has saved records or is the installation default and cannot be deleted",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::ManagedRouteChanged => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "route_configuration_changed",
                message: Cow::Borrowed(
                    "The model route changed before dispatch; this request was not sent upstream",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::GatewayRequestDeadlineExceeded => Self {
                failure: None,
                status: StatusCode::GATEWAY_TIMEOUT,
                kind: "request_deadline_exceeded",
                message: Cow::Borrowed(
                    "The request deadline expired before dispatch; this attempt was not sent upstream",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::ChatHistoryCapacityExceeded => Self {
                failure: None,
                status: StatusCode::PAYLOAD_TOO_LARGE,
                kind: "chat_history_capacity_exceeded",
                message: Cow::Borrowed(
                    "Saved Chat history is too large for one response. Use continuation paging or export one conversation",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::KeySpendingCurrencyUnavailable => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "spending_currency_unavailable",
                message: Cow::Borrowed(
                    "Configure a company balance account for the spending-limit currency, or choose a configured currency",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::WorkspaceSlugTaken => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "workspace_slug_taken",
                message: Cow::Borrowed("This slug is already in use. Choose a different slug."),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::OrganizationSlugTaken => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "organization_slug_taken",
                message: Cow::Borrowed(
                    "This organization slug is already in use. Choose a different slug.",
                ),
                retry_after_seconds: None,
            },
            niu_storage::StoreError::Conflict => Self {
                failure: None,
                status: StatusCode::CONFLICT,
                kind: "conflict_error",
                message: Cow::Borrowed(
                    "This item was updated or is no longer available. Refresh and try again.",
                ),
                retry_after_seconds: None,
            },
            error => {
                if let Some(diagnostic) = error.database_diagnostic() {
                    tracing::error!(
                        database_error_category = diagnostic.category,
                        sqlstate = diagnostic.sqlstate.as_deref().unwrap_or("unavailable"),
                        "Durable storage operation failed"
                    );
                } else {
                    tracing::error!("Durable storage operation failed without a database cause");
                }
                Self {
                    failure: None,
                    status: StatusCode::SERVICE_UNAVAILABLE,
                    kind: "storage_error",
                    message: Cow::Borrowed(
                        "Service is temporarily unavailable. Please try again in a moment.",
                    ),
                    retry_after_seconds: None,
                }
            }
        }
    }

    pub fn unauthorized() -> Self {
        Self {
            failure: None,
            status: StatusCode::UNAUTHORIZED,
            kind: "authentication_error",
            message: Cow::Borrowed("A valid bearer token is required"),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn sign_in_failed() -> Self {
        Self {
            failure: None,
            status: StatusCode::UNAUTHORIZED,
            kind: "authentication_error",
            message: Cow::Borrowed("Email or password is incorrect"),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn sign_in_limited() -> Self {
        Self {
            failure: None,
            status: StatusCode::TOO_MANY_REQUESTS,
            kind: "authentication_rate_limit",
            message: Cow::Borrowed("Sign-in is temporarily limited. Try again later."),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn registration_pending_approval() -> Self {
        Self {
            failure: None,
            status: StatusCode::FORBIDDEN,
            kind: "registration_pending_approval",
            message: Cow::Borrowed(
                "Your Limited Preview registration is awaiting administrator approval. Sign in again once an administrator approves your account.",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn registration_disabled() -> Self {
        Self {
            failure: None,
            status: StatusCode::FORBIDDEN,
            kind: "registration_disabled",
            message: Cow::Borrowed(
                "Limited Preview registration is closed on this deployment. Ask an administrator for an invitation or account setup.",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn registration_rate_limited() -> Self {
        Self {
            failure: None,
            status: StatusCode::TOO_MANY_REQUESTS,
            kind: "registration_rate_limit",
            message: Cow::Borrowed(
                "Registration requests are temporarily limited. Try again later.",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn registration_email_exists() -> Self {
        Self {
            failure: None,
            status: StatusCode::CONFLICT,
            kind: "registration_email_exists",
            message: Cow::Borrowed("This email address is already used by an existing account."),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn invalid_installation_token() -> Self {
        Self {
            failure: None,
            status: StatusCode::UNAUTHORIZED,
            kind: "invalid_installation_token",
            message: Cow::Borrowed(
                "That administrator token is invalid. Verify NIU_ADMIN_TOKENS and try again.",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn installation_already_initialized() -> Self {
        Self {
            failure: None,
            status: StatusCode::CONFLICT,
            kind: "installation_already_initialized",
            message: Cow::Borrowed(
                "Initial administrator setup has already been completed. Sign in with your email and password.",
            ),
            retry_after_seconds: None,
        }
    }

    /// Preparation policy refusal; detailed rules remain in authorized diagnostics.
    pub(crate) fn guardrail_denied() -> Self {
        Self {
            failure: None,
            status: StatusCode::FORBIDDEN,
            kind: "guardrail_denied",
            message: Cow::Borrowed(
                "The request was rejected by configured guardrails before model dispatch",
            ),
            retry_after_seconds: None,
        }
    }

    /// Output was withheld after dispatch; never imply that generation was free.
    pub(crate) fn guardrail_output_withheld() -> Self {
        Self {
            failure: None,
            status: StatusCode::FORBIDDEN,
            kind: "guardrail_output_withheld",
            message: Cow::Borrowed(
                "The response was withheld by output guardrails after model dispatch; generation charges may apply",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn image_inspection_required() -> Self {
        Self {
            failure: None,
            status: StatusCode::FORBIDDEN,
            kind: "image_inspection_required",
            message: Cow::Borrowed(
                "Image processing requires an authorized inspector and current workspace processing consent",
            ),
            retry_after_seconds: None,
        }
    }

    pub fn forbidden() -> Self {
        Self {
            failure: None,
            status: StatusCode::FORBIDDEN,
            kind: "permission_denied",
            message: Cow::Borrowed("This administrator role cannot perform the requested action"),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn password_confirmation_failed() -> Self {
        Self {
            failure: None,
            status: StatusCode::FORBIDDEN,
            kind: "password_confirmation_failed",
            message: Cow::Borrowed("Current password is incorrect"),
            retry_after_seconds: None,
        }
    }

    /// Customer-facing API key capability denial. Explicitly names the missing
    /// capability and never implies an administrator-role rejection.
    pub(crate) fn api_key_scope_denied(capability: &str) -> Self {
        Self {
            failure: None,
            status: StatusCode::FORBIDDEN,
            kind: "permission_denied",
            message: Cow::Owned(format!(
                "This API key lacks the required '{capability}' capability. Grant it in workspace API key settings or /connect."
            )),
            retry_after_seconds: None,
        }
    }

    /// Customer-facing 403 rejection with an explicit, context-appropriate message.
    pub(crate) fn permission_denied_message(message: impl Into<Cow<'static, str>>) -> Self {
        Self {
            failure: None,
            status: StatusCode::FORBIDDEN,
            kind: "permission_denied",
            message: message.into(),
            retry_after_seconds: None,
        }
    }

    /// Invocation is approved, but not through this model interface. The
    /// distinction matters: a truthful refusal must not claim that all model
    /// calls are disabled when another approved interface remains available.
    pub(crate) fn invocation_protocol_not_authorized() -> Self {
        Self {
            failure: None,
            status: StatusCode::FORBIDDEN,
            kind: "invocation_not_authorized",
            message: Cow::Borrowed(
                "This connection is not authorized for this model interface. Request approval for this interface from the workspace owner, or use an interface already approved for this connection.",
            ),
            retry_after_seconds: None,
        }
    }

    pub fn invalid_request(message: &'static str) -> Self {
        Self {
            failure: None,
            status: StatusCode::BAD_REQUEST,
            kind: "invalid_request_error",
            message: Cow::Borrowed(message),
            retry_after_seconds: None,
        }
    }

    pub fn invalid_request_owned(message: impl Into<String>) -> Self {
        Self {
            failure: None,
            status: StatusCode::BAD_REQUEST,
            kind: "invalid_request_error",
            message: Cow::Owned(message.into()),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn with_message(mut self, message: impl Into<Cow<'static, str>>) -> Self {
        self.message = message.into();
        self
    }

    #[cfg(test)]
    pub(crate) fn test_message(&self) -> &str {
        self.message.as_ref()
    }

    pub fn request_body_timeout() -> Self {
        Self {
            failure: None,
            status: StatusCode::REQUEST_TIMEOUT,
            kind: "request_timeout",
            message: Cow::Borrowed(
                "Request body did not finish within the configured upload deadline",
            ),
            retry_after_seconds: None,
        }
    }

    pub fn request_too_large() -> Self {
        Self {
            failure: None,
            status: StatusCode::PAYLOAD_TOO_LARGE,
            kind: "invalid_request_error",
            message: Cow::Borrowed("Request exceeds the configured body limit"),
            retry_after_seconds: None,
        }
    }

    pub fn export_too_large() -> Self {
        Self {
            failure: None,
            status: StatusCode::PAYLOAD_TOO_LARGE,
            kind: "invalid_request_error",
            message: Cow::Borrowed(
                "Export exceeds 10000 requests. Narrow the date range or model/API key filters.",
            ),
            retry_after_seconds: None,
        }
    }

    pub fn not_found() -> Self {
        Self {
            failure: None,
            status: StatusCode::NOT_FOUND,
            kind: "not_found_error",
            message: Cow::Borrowed("The requested resource is not available"),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn is_vendor_rate_limited(&self) -> bool {
        matches!(
            self.kind,
            "upstream_request_rate_exceeded" | "upstream_request_rate_disabled"
        )
    }

    pub(crate) fn status(&self) -> StatusCode {
        self.status
    }

    pub(crate) fn is_preexecution_pool_failover_eligible(&self) -> bool {
        self.is_vendor_rate_limited()
            || matches!(
                self.kind,
                "upstream_credential_cooldown"
                    | "upstream_refused"
                    | "upstream_model_not_found"
                    | "rate_limit_exceeded"
                    | "route_pool_unavailable"
                    | "service_unavailable"
            )
    }

    pub(crate) fn is_region_unavailable(&self) -> bool {
        self.kind == "upstream_region_unavailable"
            || self.failure.is_some_and(|f| {
                f.kind == niu_storage::RequestFailureKind::UpstreamRegionUnavailable
            })
    }

    pub(crate) fn is_key_rate_limited(&self) -> bool {
        matches!(
            self.kind,
            "key_request_rate_exceeded"
                | "key_request_rate_disabled"
                | "key_token_rate_exceeded"
                | "key_concurrency_exceeded"
        )
    }

    pub(crate) fn credential_cooldown() -> Self {
        Self::credential_cooldown_with_retry_after(Some(30))
    }

    pub(crate) fn credential_cooldown_with_retry_after(retry_after: Option<u32>) -> Self {
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "upstream_credential_cooldown",
            message: Cow::Borrowed(
                "The model route is temporarily unavailable after confirmed upstream refusals",
            ),
            retry_after_seconds: retry_after
                .filter(|s| (1..=(niu_storage::MAX_RETRY_AFTER_SECONDS as u32)).contains(s))
                .or(Some(30)),
        }
    }

    pub(crate) fn upstream_model_health_error(excl: &niu_storage::ModelHealthExclusion) -> Self {
        match excl.status.as_str() {
            "rate_limited" => {
                let retry_after = excl
                    .retry_after_remaining_seconds
                    .or(excl.retry_after_seconds)
                    .and_then(|s| u32::try_from(s).ok())
                    .filter(|s| (1..=(niu_storage::MAX_RETRY_AFTER_SECONDS as u32)).contains(s))
                    .or(Some(30));
                Self {
                    failure: None,
                    status: StatusCode::TOO_MANY_REQUESTS,
                    kind: "rate_limit_exceeded",
                    message: Cow::Borrowed(
                        "The upstream provider rate-limited this model route. Retry after the indicated delay.",
                    ),
                    retry_after_seconds: retry_after,
                }
            }
            "region_unavailable" => {
                let status = excl
                    .http_status
                    .and_then(|code| u16::try_from(code).ok())
                    .and_then(|code| StatusCode::from_u16(code).ok())
                    .filter(|s| {
                        *s == StatusCode::FORBIDDEN
                            || *s == StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
                    })
                    .unwrap_or(StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS);
                Self {
                    failure: None,
                    status,
                    kind: "upstream_region_unavailable",
                    message: Cow::Borrowed(
                        "The provider does not offer this model in the gateway region. Check the configured upstream network route",
                    ),
                    retry_after_seconds: None,
                }
            }
            "not_found" => Self {
                failure: None,
                status: StatusCode::SERVICE_UNAVAILABLE,
                kind: "upstream_model_not_found",
                message: Cow::Borrowed(
                    "The upstream provider reported that this model is unavailable or not found; new verification evidence is required before traffic resumes",
                ),
                retry_after_seconds: None,
            },
            _ => Self {
                failure: None,
                status: StatusCode::SERVICE_UNAVAILABLE,
                kind: "upstream_refused",
                message: Cow::Borrowed(
                    "This model route is isolated after confirmed upstream refusals; new verification evidence is required before traffic resumes",
                ),
                retry_after_seconds: None,
            },
        }
    }

    pub(crate) fn verification_evidence_required(message: &'static str) -> Self {
        Self {
            failure: None,
            status: StatusCode::CONFLICT,
            kind: "verification_evidence_required",
            message: Cow::Borrowed(message),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn probe_budget_required(message: &'static str) -> Self {
        Self {
            failure: None,
            status: StatusCode::BAD_REQUEST,
            kind: "probe_budget_required",
            message: Cow::Borrowed(message),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn upstream_retry_after_active(
        remaining_seconds: u32,
        retry_after_until: &str,
    ) -> Self {
        let clamped = remaining_seconds.clamp(1, niu_storage::MAX_RETRY_AFTER_SECONDS as u32);
        Self {
            failure: None,
            status: StatusCode::TOO_MANY_REQUESTS,
            kind: "upstream_retry_after_active",
            message: Cow::Owned(format!(
                "Upstream Retry-After window is active until {retry_after_until} ({clamped}s remaining). Probing and re-verification are blocked until the wait window elapses."
            )),
            retry_after_seconds: Some(clamped),
        }
    }

    pub(crate) fn route_pool_unavailable() -> Self {
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "route_pool_unavailable",
            message: Cow::Borrowed("No eligible route is available for this model and protocol"),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn routing_decision_rejected() -> Self {
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "routing_decision_rejected",
            message: Cow::Borrowed(
                "Auto routing could not select a compatible execution path under the configured policy",
            ),
            retry_after_seconds: None,
        }
    }

    /// The explicit decision capability requires a concrete qualified model.
    /// A pool or Auto policy cannot substitute a generated response for a
    /// structured decision.
    pub(crate) fn decision_pool_not_supported() -> Self {
        Self {
            failure: None,
            status: StatusCode::BAD_REQUEST,
            kind: "decision_pool_not_supported",
            message: Cow::Borrowed(
                "Decision requests require a concrete qualified model; workspace pool and Auto routing cannot substitute a generated response",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn decision_invalid_request(message: &'static str) -> Self {
        Self {
            failure: None,
            status: StatusCode::BAD_REQUEST,
            kind: "decision_invalid_request",
            message: Cow::Borrowed(message),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn decision_not_qualified() -> Self {
        Self {
            failure: None,
            status: StatusCode::NOT_IMPLEMENTED,
            kind: "decision_not_qualified",
            message: Cow::Borrowed(
                "The selected model is not qualified for structured decisions; choose a visible workspace Chat model with declared structured output support",
            ),
            retry_after_seconds: None,
        }
    }

    /// The model ran, but its content cannot be accepted as the requested
    /// typed decision. The call may already have incurred customer charges.
    pub(crate) fn decision_invalid_output() -> Self {
        Self {
            failure: None,
            status: StatusCode::BAD_GATEWAY,
            kind: "decision_invalid_output",
            message: Cow::Borrowed(
                "The decision model returned content that does not satisfy the requested decision schema; the call may have incurred customer charges",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn decision_output_bound_exceeded() -> Self {
        Self {
            failure: None,
            status: StatusCode::BAD_GATEWAY,
            kind: "decision_output_bound_exceeded",
            message: Cow::Borrowed(
                "The decision model exceeded the requested completion bound; the call may have incurred customer charges",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn decision_timeout() -> Self {
        Self {
            failure: None,
            status: StatusCode::GATEWAY_TIMEOUT,
            kind: "decision_timeout",
            message: Cow::Borrowed(
                "The decision model did not return within the requested timeout; the call may have incurred customer charges or remain unresolved",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn decision_cancelled() -> Self {
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "decision_cancelled",
            message: Cow::Borrowed(
                "The decision request was cancelled before a decision could be validated",
            ),
            retry_after_seconds: None,
        }
    }

    pub fn unavailable() -> Self {
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "upstream_error",
            message: Cow::Borrowed("The configured provider credential is unavailable"),
            retry_after_seconds: None,
        }
    }

    /// No public fetch origin is configured for workspace-material dispatch.
    /// This is a pre-dispatch configuration refusal, never an uncertain send.
    pub fn workspace_asset_source_unavailable() -> Self {
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "workspace_asset_source_unavailable",
            message: Cow::Borrowed(
                "Workspace media fetch is not configured; use a public HTTPS URL instead",
            ),
            retry_after_seconds: None,
        }
    }

    pub fn storage_unavailable() -> Self {
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "storage_error",
            message: Cow::Borrowed(
                "Service is temporarily unavailable. Please try again in a moment.",
            ),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn from_endpoint(error: crate::upstream::EndpointError) -> Self {
        use crate::upstream::EndpointError;
        let message = match error {
            EndpointError::InvalidTimeout => "The configured provider timeout budget is invalid",
            EndpointError::InvalidUrl => "The configured provider endpoint URL is invalid",
            EndpointError::ResolutionFailed => {
                "The provider hostname could not be resolved. Check the gateway DNS connection"
            }
            EndpointError::PrivateAddress => {
                "The provider hostname resolves to a private or reserved address. If using a VPN or proxy with fake-IP DNS, configure real DNS resolution for the provider hostname"
            }
            EndpointError::ClientConfiguration => {
                "The gateway could not initialize the provider connection"
            }
        };
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "provider_connection_error",
            message: Cow::Borrowed(message),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn guardrail_output_busy() -> Self {
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "guardrail_output_busy",
            message: Cow::Borrowed("Output inspection is busy. Try again later."),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn asset_management_busy() -> Self {
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "asset_management_busy",
            message: Cow::Borrowed("Asset management is busy. Try again later."),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn media_result_busy() -> Self {
        Self {
            failure: None,
            status: StatusCode::SERVICE_UNAVAILABLE,
            kind: "media_result_busy",
            message: Cow::Borrowed("Result downloads are busy. Try again later."),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn from_media_result(error: niu_media::result::ResultError) -> Self {
        use niu_media::result::ResultError;
        let (status, kind, message) = match error {
            ResultError::Timeout => (
                StatusCode::GATEWAY_TIMEOUT,
                "media_result_timeout",
                "Result retrieval timed out. Try again later.",
            ),
            ResultError::HttpStatus(410) => (
                StatusCode::BAD_GATEWAY,
                "media_result_gone",
                "The Provider download endpoint reports that this result is no longer available.",
            ),
            ResultError::Unavailable | ResultError::HttpStatus(403 | 404) => (
                StatusCode::BAD_GATEWAY,
                "media_result_unavailable",
                "The Provider cannot currently serve this saved result. Its link may have expired.",
            ),
            ResultError::TooLarge => (
                StatusCode::BAD_GATEWAY,
                "media_result_too_large",
                "The saved result exceeds the download limit.",
            ),
            ResultError::InvalidMedia => (
                StatusCode::BAD_GATEWAY,
                "media_result_invalid",
                "The Provider returned an unsupported or invalid media file.",
            ),
            ResultError::EndpointRejected => (
                StatusCode::BAD_GATEWAY,
                "media_result_destination_rejected",
                "The result destination could not be safely reached. Check gateway DNS and public HTTPS access.",
            ),
            ResultError::InvalidConfiguration => (
                StatusCode::SERVICE_UNAVAILABLE,
                "media_result_configuration_error",
                "Result retrieval is unavailable because the gateway configuration is invalid.",
            ),
            ResultError::Transport | ResultError::HttpStatus(_) => (
                StatusCode::BAD_GATEWAY,
                "media_result_transport_error",
                "The Provider result request failed. Try again later.",
            ),
        };
        Self {
            failure: None,
            status,
            kind,
            message: Cow::Borrowed(message),
            retry_after_seconds: None,
        }
    }

    pub(crate) fn upstream_status(status: StatusCode, regional: bool) -> Self {
        use niu_storage::{RequestFailure, RequestFailureKind};
        Self {
            status,
            kind: "upstream_error",
            message: Cow::Borrowed(if regional {
                "The provider does not offer this model in the gateway region. Check the configured upstream network route"
            } else {
                match status.as_u16() {
                    401 | 403 => {
                        "The provider refused this request. Check credential access and regional model availability"
                    }
                    429 => "The upstream returned HTTP 429",
                    _ => "The provider returned a non-success HTTP response",
                }
            }),
            failure: Some(RequestFailure {
                kind: if regional {
                    RequestFailureKind::UpstreamRegionUnavailable
                } else {
                    RequestFailureKind::UpstreamHttpError
                },
                upstream_http_status: Some(status.as_u16()),
                transport_phase: None,
            }),
            retry_after_seconds: None,
        }
    }

    /// Safe allowlisted upstream error classification with optional sanitized
    /// diagnostic detail (scrubbed of URLs, credentials, and provider account info).
    pub(crate) fn upstream_classified(
        status: StatusCode,
        kind: &'static str,
        message: impl Into<Cow<'static, str>>,
        retry_after_seconds: Option<u32>,
    ) -> Self {
        use niu_storage::{RequestFailure, RequestFailureKind};
        Self {
            status,
            kind,
            message: message.into(),
            failure: Some(RequestFailure {
                kind: RequestFailureKind::UpstreamHttpError,
                upstream_http_status: Some(status.as_u16()),
                transport_phase: None,
            }),
            retry_after_seconds: retry_after_seconds
                .filter(|s| (1..=(niu_storage::MAX_RETRY_AFTER_SECONDS as u32)).contains(s)),
        }
    }

    pub(crate) fn with_retry_after(mut self, seconds: Option<u32>) -> Self {
        self.retry_after_seconds =
            seconds.filter(|s| (1..=(niu_storage::MAX_RETRY_AFTER_SECONDS as u32)).contains(s));
        self
    }

    pub(crate) fn upstream_account_restricted(message: &'static str) -> Self {
        let status = StatusCode::FORBIDDEN;
        let mut error = Self::upstream_status(status, false);
        error.message = Cow::Borrowed(message);
        error.failure = Some(niu_storage::RequestFailure {
            kind: niu_storage::RequestFailureKind::UpstreamAccountRestricted,
            upstream_http_status: Some(status.as_u16()),
            transport_phase: None,
        });
        error
    }

    pub(crate) fn upstream_transport(error: &reqwest::Error) -> Self {
        use niu_storage::RequestFailureKind;
        let kind = if error.is_timeout() {
            RequestFailureKind::UpstreamTimeout
        } else if error.is_connect() {
            RequestFailureKind::UpstreamConnectionError
        } else {
            RequestFailureKind::UpstreamTransportError
        };
        let mut result = Self::upstream();
        result.message = Cow::Borrowed(match (error.is_timeout(), error.is_connect()) {
            (true, true) => {
                "The provider connection timed out. Check upstream connectivity and the configured connection budget"
            }
            (true, false) => "The provider request timed out before completion",
            (false, true) => "The provider connection failed. Check upstream connectivity",
            _ => "The provider request failed",
        });
        let transport_phase = if error.is_connect() {
            Some(niu_storage::RequestTransportPhase::Connection)
        } else if error.is_timeout() {
            Some(niu_storage::RequestTransportPhase::Request)
        } else {
            None
        };
        result.failure = Some(niu_storage::RequestFailure {
            kind,
            upstream_http_status: None,
            transport_phase,
        });
        result
    }

    pub(crate) fn upstream_invalid_response() -> Self {
        let mut result = Self::upstream_message("The provider returned an invalid response");
        result.failure = Some(niu_storage::RequestFailure {
            kind: niu_storage::RequestFailureKind::UpstreamInvalidResponse,
            upstream_http_status: None,
            transport_phase: None,
        });
        result
    }

    pub fn upstream() -> Self {
        Self::upstream_message("The provider request failed")
    }

    /// Sanitized read-only Provider price-source failure. The machine-readable
    /// kind identifies timeout/auth/redirect/etc. without exposing source data.
    pub fn price_source(kind: &'static str, message: &'static str) -> Self {
        Self {
            failure: None,
            status: StatusCode::BAD_GATEWAY,
            kind,
            message: Cow::Borrowed(message),
            retry_after_seconds: None,
        }
    }

    pub fn upstream_message(message: &'static str) -> Self {
        Self {
            failure: None,
            status: StatusCode::BAD_GATEWAY,
            kind: "upstream_error",
            message: Cow::Borrowed(message),
            retry_after_seconds: None,
        }
    }

    pub fn unsupported() -> Self {
        Self::unsupported_message(
            "The requested operation is not supported for this provider route",
        )
    }

    pub fn unsupported_message(message: &'static str) -> Self {
        Self {
            failure: None,
            status: StatusCode::NOT_IMPLEMENTED,
            kind: "unsupported_operation_error",
            message: Cow::Borrowed(message),
            retry_after_seconds: None,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let retry_after = self
            .retry_after_seconds
            .filter(|s| (1..=(niu_storage::MAX_RETRY_AFTER_SECONDS as u32)).contains(s));
        let mut error_obj = serde_json::Map::new();
        error_obj.insert("message".to_owned(), json!(self.message));
        error_obj.insert("type".to_owned(), json!(self.kind));
        error_obj.insert("param".to_owned(), Value::Null);
        error_obj.insert("code".to_owned(), json!(self.status.as_u16()));
        if let Some(seconds) = retry_after {
            error_obj.insert("retry_after_seconds".to_owned(), json!(seconds));
        }
        let body = Value::Object(serde_json::Map::from_iter([(
            "error".to_owned(),
            Value::Object(error_obj),
        )]));
        let mut response = (self.status, Json(body)).into_response();
        // Keep the machine-readable Niu reason across native protocol envelopes.
        // `kind` is a local static error identifier, never upstream response data.
        response.headers_mut().insert(
            "x-niu-error-code",
            axum::http::HeaderValue::from_static(self.kind),
        );
        if let Some(seconds) = retry_after {
            if let Ok(value) = axum::http::HeaderValue::from_str(&seconds.to_string()) {
                response
                    .headers_mut()
                    .insert(axum::http::header::RETRY_AFTER, value);
            }
            response
                .extensions_mut()
                .insert(UpstreamRetryAfterSeconds(seconds));
        } else if matches!(
            self.kind,
            "key_request_rate_exceeded"
                | "key_token_rate_exceeded"
                | "upstream_request_rate_exceeded"
                | "rate_limit_exceeded"
                | "authentication_rate_limit"
                | "registration_rate_limit"
        ) {
            response.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("60"),
            );
        } else if self.kind == "key_concurrency_exceeded" {
            response.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("5"),
            );
        } else if self.status == StatusCode::TOO_MANY_REQUESTS
            && !matches!(
                self.kind,
                "key_request_rate_disabled" | "upstream_request_rate_disabled"
            )
        {
            response.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("60"),
            );
        } else if matches!(
            self.kind,
            "provider_price_source_timeout"
                | "provider_price_source_unreachable"
                | "provider_price_source_transport"
                | "provider_price_source_rate_limited"
                | "provider_price_source_server_error"
        ) {
            response.headers_mut().insert(
                axum::http::header::RETRY_AFTER,
                axum::http::HeaderValue::from_static("30"),
            );
        }
        if let Some(failure) = self.failure {
            response.extensions_mut().insert(failure);
        }
        response
    }
}

#[cfg(test)]
mod endpoint_tests {
    use super::*;
    use crate::upstream::EndpointError;

    #[tokio::test]
    async fn media_result_failures_keep_safe_actionable_categories() {
        use http_body_util::BodyExt;
        use niu_media::result::ResultError;
        let mut categories = std::collections::HashSet::new();
        for (cause, expected) in [
            (ResultError::Timeout, StatusCode::GATEWAY_TIMEOUT),
            (ResultError::Unavailable, StatusCode::BAD_GATEWAY),
            (ResultError::TooLarge, StatusCode::BAD_GATEWAY),
            (ResultError::InvalidMedia, StatusCode::BAD_GATEWAY),
            (ResultError::EndpointRejected, StatusCode::BAD_GATEWAY),
            (
                ResultError::InvalidConfiguration,
                StatusCode::SERVICE_UNAVAILABLE,
            ),
            (ResultError::Transport, StatusCode::BAD_GATEWAY),
        ] {
            let error = ApiError::from_media_result(cause);
            assert!(categories.insert(error.kind));
            let response = error.into_response();
            assert_eq!(response.status(), expected);
            let body = response.into_body().collect().await.unwrap().to_bytes();
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["error"]["code"], expected.as_u16());
            assert!(!body.to_string().contains("credential"));
            assert!(!body.to_string().contains("https://"));
        }
        assert_eq!(
            ApiError::from_media_result(ResultError::HttpStatus(429)).kind,
            ApiError::from_media_result(ResultError::Transport).kind
        );
        let busy = ApiError::media_result_busy();
        assert_eq!(busy.status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(!busy.message.contains("credential"));
    }

    #[test]
    fn endpoint_failures_are_not_reported_as_missing_credentials() {
        for cause in [
            EndpointError::InvalidUrl,
            EndpointError::ResolutionFailed,
            EndpointError::PrivateAddress,
            EndpointError::ClientConfiguration,
        ] {
            let error = ApiError::from_endpoint(cause);
            assert_eq!(error.status, StatusCode::SERVICE_UNAVAILABLE);
            assert_eq!(error.kind, "provider_connection_error");
            assert!(!error.message.contains("credential"));
        }
        assert!(
            ApiError::from_endpoint(EndpointError::PrivateAddress)
                .message
                .contains("fake-IP DNS")
        );
        assert!(
            ApiError::from_endpoint(EndpointError::ResolutionFailed)
                .message
                .contains("DNS")
        );
        assert_eq!(
            ApiError::unavailable().message,
            "The configured provider credential is unavailable"
        );
    }

    #[test]
    fn storage_and_conflict_errors_never_expose_raw_database_jargon() {
        for err in [
            ApiError::from_store(niu_storage::StoreError::Conflict),
            ApiError::from_store(niu_storage::StoreError::MigrationBaselineInvalid),
            ApiError::storage_unavailable(),
            ApiError::registration_email_exists(),
        ] {
            assert!(!err.message.contains("The record is unavailable"));
            assert!(!err.message.contains("Durable storage"));
            assert!(!err.message.contains("SQLSTATE"));
            assert!(!err.message.contains("sqlx"));
            assert!(!err.message.contains("constraint"));
        }
        let inference_currency =
            ApiError::from_inference_store(niu_storage::StoreError::PlatformCurrencyMismatch);
        assert_eq!(inference_currency.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(inference_currency.kind, "service_not_ready");
        assert!(!inference_currency.message.contains("Admin"));
        let admin_currency =
            ApiError::from_store(niu_storage::StoreError::PlatformCurrencyMismatch);
        assert_eq!(admin_currency.status, StatusCode::BAD_REQUEST);
        assert!(admin_currency.message.contains("Admin"));
    }

    #[tokio::test]
    async fn upstream_classified_emits_bounded_retry_after_and_extension() {
        use http_body_util::BodyExt;
        let err = ApiError::upstream_classified(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limit_exceeded",
            "The upstream provider rate-limited this request. Retry shortly.",
            Some(45),
        );
        let response = err.into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            response
                .headers()
                .get("x-niu-error-code")
                .and_then(|v| v.to_str().ok()),
            Some("rate_limit_exceeded")
        );
        assert_eq!(
            response
                .headers()
                .get(axum::http::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok()),
            Some("45")
        );
        assert_eq!(
            response
                .extensions()
                .get::<UpstreamRetryAfterSeconds>()
                .map(|v| v.0),
            Some(45)
        );
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let json_body: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json_body["error"]["type"], "rate_limit_exceeded");
    }
}
