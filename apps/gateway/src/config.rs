use std::net::IpAddr;
use std::{collections::BTreeMap, env, fs};

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub server: ServerConfig,
    #[serde(default)]
    pub models: BTreeMap<String, ModelConfig>,
    #[serde(default)]
    pub detectors: BTreeMap<String, crate::guardrails::detector::Config>,
    #[serde(default)]
    pub image_detectors: BTreeMap<String, niu_media::image_detector::Config>,
    /// Separate kind-bound consent; image consent never authorizes audio/video.
    #[serde(default)]
    pub media_detectors: BTreeMap<String, niu_media::media_detector::Config>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ServerConfig {
    /// Trusted deployment origin for short-lived Provider image fetches.
    #[serde(default)]
    pub image_source_origin: Option<String>,
    #[serde(default = "default_timeout")]
    pub request_timeout_seconds: u64,
    /// Absolute time to receive a request body, independent of upstream work.
    #[serde(default = "default_body_timeout")]
    pub request_body_timeout_seconds: u64,
    /// Direct text inference and Provider connectivity; media keeps its own budget.
    #[serde(default = "default_endpoint_timeout")]
    pub provider_connect_timeout_seconds: u64,
    #[serde(default = "default_endpoint_timeout")]
    pub provider_dns_timeout_seconds: u64,
}

impl ServerConfig {
    pub(crate) fn image_source_url(&self, token: &str) -> Result<String, ConfigError> {
        let origin = self
            .image_source_origin
            .as_deref()
            .ok_or_else(|| ConfigError::Invalid("Image source origin is not configured".into()))?;
        let parsed = url::Url::parse(origin)
            .map_err(|_| ConfigError::Invalid("Invalid image source origin".into()))?;
        let host = parsed.host_str().unwrap_or_default();
        if origin.len() > 2048
            || origin
                .bytes()
                .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
            || parsed.scheme() != "https"
            || parsed.port_or_known_default() != Some(443)
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.path() != "/"
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || !host.contains('.')
            || host.ends_with('.')
            || host.ends_with(".localhost")
            || host.ends_with(".local")
            || host.ends_with(".internal")
            || host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok()
            || token.len() != 68
            || !(token.starts_with("nis_") || token.starts_with("nws_"))
            || !token[4..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(ConfigError::Invalid(
                "Invalid image source origin or capability".into(),
            ));
        }
        Ok(format!(
            "{}/v1/media/sources/{token}",
            parsed.as_str().trim_end_matches('/')
        ))
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            image_source_origin: None,
            request_timeout_seconds: default_timeout(),
            request_body_timeout_seconds: default_body_timeout(),
            provider_connect_timeout_seconds: default_endpoint_timeout(),
            provider_dns_timeout_seconds: default_endpoint_timeout(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, serde::Serialize)]
pub struct ModelConfig {
    #[serde(default)]
    pub catalog: crate::catalog_metadata::CatalogMetadata,
    pub provider: String,
    pub upstream_model: String,
    pub api_key_env: String,
    #[serde(default)]
    pub public_catalog: bool,
    #[serde(default)]
    pub supports_embeddings: bool,
    #[serde(default)]
    pub supports_embedding_dimensions: bool,
    #[serde(default)]
    pub supports_embedding_base64: bool,
    #[serde(default)]
    pub supports_tool_calls: bool,
    #[serde(default)]
    pub supports_streaming_tool_calls: bool,
    #[serde(default)]
    pub supports_structured_output: bool,
    #[serde(default)]
    pub supports_responses: bool,
    #[serde(default)]
    pub supports_messages: bool,
    #[serde(default)]
    pub supports_messages_streaming: bool,
    #[serde(default)]
    pub supports_messages_tools: bool,
    #[serde(default)]
    pub supports_messages_streaming_tools: bool,
    #[serde(default)]
    pub supports_generate_content: bool,
    #[serde(default)]
    pub supports_generate_content_streaming: bool,
    #[serde(default)]
    pub supports_decisions: bool,
    #[serde(default)]
    pub api_base: Option<String>,
    #[serde(default)]
    pub pricing: Option<RoutePricing>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModelProtocol {
    OpenAiCompatible,
    Anthropic,
    Bedrock,
    Unsupported,
}

impl ModelProtocol {
    pub fn supports_chat_completions(self) -> bool {
        self != Self::Unsupported
    }

    pub fn supports_streaming(self) -> bool {
        self == Self::OpenAiCompatible
    }

    pub fn is_openai_compatible(self) -> bool {
        self == Self::OpenAiCompatible
    }
}

/// Validated request capabilities used only to filter route-pool candidates.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ModelRequirements {
    pub project_id: Option<uuid::Uuid>,
    pub streaming: bool,
    pub messages_streaming: bool,
    pub messages_tools: bool,
    pub messages_streaming_tools: bool,
    pub generate_content_streaming: bool,
    pub tools: bool,
    pub streaming_tools: bool,
    pub structured_output: bool,
    pub embedding_dimensions: bool,
    pub embedding_base64: bool,
    pub vision: bool,
    pub image_output: bool,
    pub reasoning: bool,
    pub decisions: bool,
    pub estimated_input_tokens: Option<u64>,
    pub requested_output_tokens: Option<u64>,
}

impl ModelRequirements {
    pub fn without_reasoning(&self) -> Self {
        Self {
            reasoning: false,
            ..self.clone()
        }
    }

    pub fn allows(&self, model: &ModelConfig) -> bool {
        (!self.image_output || model.supports_image_output("")) && (!self.streaming || model.protocol().supports_streaming())
            && (!self.messages_streaming || model.supports_messages_streaming)
            && (!self.messages_tools || model.supports_messages_tools)
            && (!self.messages_streaming_tools || model.supports_messages_streaming_tools)
            && (!self.generate_content_streaming || model.supports_generate_content_streaming)
            && (!self.tools || model.supports_tool_calls)
            && (!self.streaming_tools || model.supports_streaming_tool_calls)
            && (!self.structured_output || model.supports_structured_output)
            && (!self.embedding_dimensions || model.supports_embedding_dimensions)
            && (!self.embedding_base64 || model.supports_embedding_base64)
            // Gateway pass-through charter: undeclared/unknown optional capabilities
            // (empty input_modalities or empty supported_parameters) default-allow
            // so upstream models decide rather than Niu blocking unknown metadata.
            // Explicit non-empty declarations that omit a capability are still honored.
            && (!self.vision
                || model.catalog.input_modalities.is_empty()
                || model
                    .catalog
                    .input_modalities
                    .iter()
                    .any(|mode| mode == "image"))
            && (!self.reasoning
                || model.catalog.supported_parameters.is_empty()
                || model.catalog.supported_parameters.iter().any(|parameter| {
                    parameter.eq_ignore_ascii_case("reasoning")
                        || parameter.eq_ignore_ascii_case("include_reasoning")
                        || parameter.eq_ignore_ascii_case("reasoning_effort")
                }))
            && (!self.decisions || model.supports_decisions)
            && self.estimated_input_tokens.is_none_or(|tokens| model.allows_input_tokens(tokens))
            && self.requested_output_tokens.is_none_or(|tokens| model.allows_output_tokens(tokens))
            // Context capacity includes both input and the requested output budget.
            && match (self.estimated_input_tokens, self.requested_output_tokens, model.catalog.context_length) {
                (Some(input), Some(output), Some(context)) => input.checked_add(output).is_some_and(|total| total <= context),
                _ => true,
            }
    }
}

impl ModelConfig {
    pub(crate) fn supports_image_output(&self, alias: &str) -> bool {
        let gemini_native = self.provider == "gemini" && self.supports_generate_content;
        if !self.protocol().is_openai_compatible() && !gemini_native {
            return false;
        }
        if !self.catalog.output_modalities.is_empty() {
            return self
                .catalog
                .output_modalities
                .iter()
                .any(|mode| mode.eq_ignore_ascii_case("image"));
        }
        (!alias.is_empty() && niu_media::has_image_generation_modality_token(alias))
            || niu_media::has_image_generation_modality_token(&self.upstream_model)
    }

    pub fn protocol(&self) -> ModelProtocol {
        match self.provider.as_str() {
            "openai" | "openrouter" => ModelProtocol::OpenAiCompatible,
            "anthropic" => ModelProtocol::Anthropic,
            "bedrock" => ModelProtocol::Bedrock,
            _ => ModelProtocol::Unsupported,
        }
    }

    pub fn allows_input_tokens(&self, tokens: u64) -> bool {
        self.catalog.context_length.is_none_or(|ctx| tokens <= ctx)
            && self
                .pricing
                .as_ref()
                .is_none_or(|p| p.max_input_tokens <= 0 || tokens <= p.max_input_tokens as u64)
    }

    pub fn allows_output_tokens(&self, tokens: u64) -> bool {
        self.catalog
            .max_completion_tokens
            .is_none_or(|max_out| tokens <= max_out)
            && self
                .pricing
                .as_ref()
                .and_then(|p| p.max_output_tokens)
                .is_none_or(|max_out| max_out <= 0 || tokens <= max_out as u64)
    }

    /// Canonical maximum output token limit for this route, shared by discovery
    /// (`/v1/models`, `/catalog/v1/models`) and runtime inference admission.
    /// An explicit positive `pricing.max_output_tokens` overrides the catalog
    /// value; when omitted or null, inherits `catalog.max_completion_tokens`
    /// and falls back to 16,384 only if no catalog limit is known.
    pub fn effective_max_output_tokens(&self) -> i64 {
        if let Some(price) = &self.pricing {
            return price.effective_max_output_tokens(self.catalog.max_completion_tokens);
        }
        self.catalog
            .max_completion_tokens
            .and_then(|v| i64::try_from(v).ok())
            .filter(|&v| v > 0)
            .unwrap_or(DEFAULT_FALLBACK_MAX_OUTPUT_TOKENS)
    }

    pub fn endpoint_base(&self) -> Option<&str> {
        self.api_base.as_deref().or(match self.provider.as_str() {
            "openai" => Some("https://api.openai.com/v1"),
            "openrouter" => Some("https://openrouter.ai/api/v1"),
            "gemini" => Some("https://generativelanguage.googleapis.com/v1beta"),
            "typesafe" => Some("https://api.typesafe.ai/v1"),
            _ => None,
        })
    }
}

pub const DEFAULT_FALLBACK_MAX_OUTPUT_TOKENS: i64 = 16_384;

/// Operator-attested provider bounds; these are not token estimates.
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct RoutePricing {
    pub currency: String,
    pub api_prompt_rate: i64,
    pub api_completion_rate: i64,
    pub cash_prompt_rate: i64,
    pub cash_completion_rate: i64,
    pub max_input_tokens: i64,
    /// Optional operator override for maximum output tokens. When `None`
    /// (omitted or JSON `null`), inherits `catalog.max_completion_tokens`
    /// and falls back to `DEFAULT_FALLBACK_MAX_OUTPUT_TOKENS` (16,384).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output_tokens: Option<i64>,
}

impl RoutePricing {
    pub fn effective_max_output_tokens(&self, catalog_max_completion: Option<u64>) -> i64 {
        if let Some(limit) = self.max_output_tokens
            && limit > 0
        {
            return limit;
        }
        catalog_max_completion
            .and_then(|v| i64::try_from(v).ok())
            .filter(|&v| v > 0)
            .unwrap_or(DEFAULT_FALLBACK_MAX_OUTPUT_TOKENS)
    }

    pub fn validate_with_catalog(
        &self,
        catalog_max_completion: Option<u64>,
    ) -> Result<(), ConfigError> {
        if self.currency.len() != 3
            || !self.currency.bytes().all(|b| b.is_ascii_uppercase())
            || self.max_input_tokens <= 0
            || self.max_output_tokens.is_some_and(|limit| limit <= 0)
        {
            return Err(ConfigError::Invalid(
                "invalid pricing currency or token bounds".into(),
            ));
        }
        let effective_output = self.effective_max_output_tokens(catalog_max_completion);
        for rates in [
            niu_storage::TokenRates {
                prompt: self.api_prompt_rate,
                completion: self.api_completion_rate,
            },
            niu_storage::TokenRates {
                prompt: self.cash_prompt_rate,
                completion: self.cash_completion_rate,
            },
        ] {
            rates
                .charge(self.max_input_tokens, effective_output)
                .map_err(|_| ConfigError::Invalid("invalid or overflowing route price".into()))?;
        }
        Ok(())
    }
}

impl AppConfig {
    pub fn load() -> Result<Self, ConfigError> {
        let path = env::var("NIU_CONFIG_FILE").unwrap_or_else(|_| "config/niu.toml".to_owned());
        let source = fs::read_to_string(&path).or_else(|_| {
            if env::var_os("NIU_CONFIG_FILE").is_some() {
                return Err(std::io::Error::other(format!("unable to read {path}")));
            }
            Ok(include_str!("../../../config/niu.example.toml").to_owned())
        })?;
        let config: Self = toml::from_str(&source)?;
        config.validate()?;
        Ok(config)
    }

    pub(crate) fn validate(&self) -> Result<(), ConfigError> {
        if !(1..=3600).contains(&self.server.request_body_timeout_seconds) {
            return Err(ConfigError::Invalid(
                "request_body_timeout_seconds must be between 1 and 3600".into(),
            ));
        }
        if self.server.request_timeout_seconds == 0 || self.server.request_timeout_seconds > 3600 {
            return Err(ConfigError::Invalid(
                "request_timeout_seconds must be between 1 and 3600".into(),
            ));
        }
        for seconds in [
            self.server.provider_connect_timeout_seconds,
            self.server.provider_dns_timeout_seconds,
        ] {
            if !(1..=3600).contains(&seconds) {
                return Err(ConfigError::Invalid(
                    "Provider connection and DNS budgets must be between 1 and 3600 seconds".into(),
                ));
            }
        }
        if self.server.image_source_origin.is_some() {
            self.server
                .image_source_url(&format!("nis_{}", "0".repeat(64)))?;
        }
        for (name, detector) in &self.image_detectors {
            if name.is_empty()
                || name.len() > 200
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            {
                return Err(ConfigError::Invalid("Invalid image detector name".into()));
            }
            detector
                .validate()
                .map_err(|_| ConfigError::Invalid("Invalid image detector configuration".into()))?;
        }
        for (name, detector) in &self.media_detectors {
            if name.is_empty()
                || name.len() > 200
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            {
                return Err(ConfigError::Invalid("Invalid media detector name".into()));
            }
            detector
                .validate()
                .map_err(|_| ConfigError::Invalid("Invalid media detector configuration".into()))?;
        }
        for detector in self.detectors.values() {
            detector.validate().map_err(|_| {
                ConfigError::Invalid("Invalid external detector configuration".into())
            })?;
        }
        for (name, model) in &self.models {
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._/-".contains(&byte))
            {
                return Err(ConfigError::Invalid(format!(
                    "invalid public model name: {name}"
                )));
            }
            if !model.catalog.valid()
                || model.provider.trim().is_empty()
                || model.upstream_model.trim().is_empty()
                || model.api_key_env.trim().is_empty()
            {
                return Err(ConfigError::Invalid(format!(
                    "model route {name} must set provider, upstream_model, and api_key_env"
                )));
            }
            if model.supports_messages_streaming_tools
                && !(model.supports_messages_tools && model.supports_messages_streaming)
            {
                return Err(ConfigError::Invalid(format!(
                    "Streaming Messages tools on route {name} require both native tools and streaming"
                )));
            }
            if (model.supports_generate_content || model.supports_generate_content_streaming)
                && model.provider != "gemini"
            {
                return Err(ConfigError::Invalid(format!(
                    "GenerateContent capability on route {name} requires a gemini adapter"
                )));
            }
            if model.supports_generate_content_streaming && !model.supports_generate_content {
                return Err(ConfigError::Invalid(format!(
                    "Streaming GenerateContent on route {name} requires supports_generate_content"
                )));
            }
            if (model.supports_messages_streaming || model.supports_messages_tools)
                && !model.supports_messages
            {
                return Err(ConfigError::Invalid(format!(
                    "Extended Messages capabilities on route {name} require supports_messages"
                )));
            }
            if model.supports_messages
                && !matches!(
                    model.provider.as_str(),
                    "openrouter" | "anthropic" | "openai"
                )
            {
                return Err(ConfigError::Invalid(format!(
                    "Messages capability on route {name} requires an openrouter, anthropic, or openai adapter"
                )));
            }
            if model.supports_embeddings && !model.protocol().is_openai_compatible() {
                return Err(ConfigError::Invalid(format!(
                    "embedding route {name} currently requires the openai-compatible provider"
                )));
            }
            if (model.supports_embedding_dimensions || model.supports_embedding_base64)
                && !model.supports_embeddings
            {
                return Err(ConfigError::Invalid(format!(
                    "embedding option capabilities on route {name} require supports_embeddings"
                )));
            }
            let gemini_native = model.provider == "gemini" && model.supports_generate_content;
            if (model.supports_tool_calls
                || model.supports_streaming_tool_calls
                || model.supports_structured_output)
                && !model.protocol().is_openai_compatible()
                && !gemini_native
            {
                return Err(ConfigError::Invalid(format!(
                    "tool-call and structured-output capabilities on route {name} require an OpenAI-compatible or GenerateContent-enabled Gemini provider"
                )));
            }
            if model.supports_responses && !model.protocol().is_openai_compatible() {
                return Err(ConfigError::Invalid(format!(
                    "Responses capability on route {name} requires an OpenAI-compatible provider"
                )));
            }
            if gemini_native
                && model.supports_streaming_tool_calls
                && !model.supports_generate_content_streaming
            {
                return Err(ConfigError::Invalid(format!(
                    "Streaming GenerateContent tools on route {name} require supports_generate_content_streaming"
                )));
            }
            if model.supports_streaming_tool_calls && !model.supports_tool_calls {
                return Err(ConfigError::Invalid(format!(
                    "streaming tool-call capability on route {name} requires supports_tool_calls"
                )));
            }
            if let Some(price) = &model.pricing {
                price.validate_with_catalog(model.catalog.max_completion_tokens)?;
                let native_token_usage = match model.provider.as_str() {
                    "anthropic" => model.supports_messages,
                    "gemini" => model.supports_generate_content,
                    _ => false,
                };
                if !model.protocol().is_openai_compatible() && !native_token_usage {
                    return Err(ConfigError::Invalid(
                        "priced routes require supported native or OpenAI-compatible token usage"
                            .into(),
                    ));
                }
            }
            if let Some(api_base) = &model.api_base {
                let parsed = url::Url::parse(api_base)
                    .map_err(|_| ConfigError::Invalid(format!("invalid api_base for {name}")))?;
                let host = parsed.host_str().unwrap_or_default();
                let local_http = parsed.scheme() == "http" && is_loopback_host(host);
                let private_literal =
                    host.trim_matches(['[', ']'])
                        .parse::<IpAddr>()
                        .is_ok_and(|address| {
                            !address.is_loopback() && !crate::upstream::is_public_address(address)
                        });
                if (parsed.scheme() != "https" && !local_http)
                    || host.is_empty()
                    || private_literal
                    || !parsed.username().is_empty()
                    || parsed.password().is_some()
                    || parsed.query().is_some()
                    || parsed.fragment().is_some()
                {
                    return Err(ConfigError::Invalid(format!("invalid api_base for {name}")));
                }
            }
        }
        Ok(())
    }
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

fn default_timeout() -> u64 {
    300
}

fn default_body_timeout() -> u64 {
    30
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("configuration file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid TOML configuration: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("invalid configuration: {0}")]
    Invalid(String),
}

#[cfg(test)]
mod tests {
    #[test]
    fn empty_file_routes_allow_database_vendor_configuration() {
        let config: super::AppConfig = toml::from_str("[models]").unwrap();
        assert!(config.models.is_empty());
        config.validate().unwrap();
    }

    use super::AppConfig;

    #[test]
    fn rejects_provider_endpoints_with_non_http_schemes() {
        let config: AppConfig = toml::from_str(
            r#"
                [models.fast]
                provider = "openai"
                upstream_model = "model-a"
                api_key_env = "PROVIDER_KEY"
                api_base = "file:///etc/passwd"
            "#,
        )
        .expect("configuration shape should parse");

        assert!(config.validate().is_err());
    }

    #[test]
    fn accepts_https_provider_endpoint_and_public_alias() {
        let config: AppConfig = toml::from_str(
            r#"
                [models.fast]
                provider = "openai"
                upstream_model = "model-a"
                api_key_env = "PROVIDER_KEY"
                api_base = "https://api.example.test/v1"
            "#,
        )
        .expect("configuration shape should parse");

        assert!(config.validate().is_ok());
    }

    #[test]
    fn openrouter_uses_openai_compatible_chat_with_conservative_optional_capabilities() {
        let config: AppConfig = toml::from_str(
            r#"
                [models.fast]
                provider = "openrouter"
                upstream_model = "openai/gpt-4.1-mini"
                api_key_env = "OPENROUTER_API_KEY"
            "#,
        )
        .expect("configuration shape should parse");
        let model = &config.models["fast"];

        assert!(config.validate().is_ok());
        assert_eq!(model.protocol(), super::ModelProtocol::OpenAiCompatible);
        assert_eq!(model.endpoint_base(), Some("https://openrouter.ai/api/v1"));
        assert!(!model.supports_embeddings);
        assert!(!model.supports_responses);
        assert!(!model.supports_tool_calls);
        assert!(!model.supports_streaming_tool_calls);
        assert!(!model.supports_structured_output);
    }

    #[test]
    fn openrouter_optional_features_require_explicit_route_qualification() {
        let config: AppConfig = toml::from_str(
            r#"
                [models.fast]
                provider = "openrouter"
                upstream_model = "openai/gpt-4.1-mini"
                api_key_env = "OPENROUTER_API_KEY"
                supports_embeddings = true
                supports_tool_calls = true
                supports_streaming_tool_calls = true
                supports_structured_output = true
                supports_responses = true
            "#,
        )
        .expect("configuration shape should parse");

        assert!(config.validate().is_ok());
    }

    #[test]
    fn rejects_insecure_remote_and_credential_bearing_provider_urls() {
        for api_base in [
            "http://provider.example.test/v1",
            "https://user:pass@api.example.test/v1",
            "https://10.0.0.10/v1",
            "https://169.254.169.254/latest/meta-data",
            "https://[fd00::1]/v1",
        ] {
            let config: AppConfig = toml::from_str(&format!(
                "[models.fast]\nprovider = \"openai\"\nupstream_model = \"model-a\"\napi_key_env = \"PROVIDER_KEY\"\napi_base = \"{api_base}\""
            ))
            .expect("configuration shape should parse");
            assert!(config.validate().is_err(), "accepted unsafe URL {api_base}");
        }
    }

    #[test]
    fn embedding_capabilities_require_an_openai_compatible_embedding_route() {
        for route in [
            "provider = \"anthropic\"\nsupports_embeddings = true",
            "provider = \"openai\"\nsupports_embedding_dimensions = true",
            "provider = \"openai\"\nsupports_embedding_base64 = true",
        ] {
            let config: AppConfig = toml::from_str(&format!(
                "[models.fast]\n{route}\nupstream_model = \"model-a\"\napi_key_env = \"PROVIDER_KEY\""
            ))
            .expect("configuration shape should parse");
            assert!(config.validate().is_err(), "accepted {route}");
        }

        let config: AppConfig = toml::from_str(
            r#"
                [models.embedding]
                provider = "openai"
                upstream_model = "embedding-model"
                api_key_env = "PROVIDER_KEY"
                supports_embeddings = true
                supports_embedding_dimensions = true
                supports_embedding_base64 = true
            "#,
        )
        .expect("configuration shape should parse");
        assert!(config.validate().is_ok());
    }

    #[test]
    fn tool_and_structured_output_capabilities_require_an_openai_compatible_route() {
        for route in [
            "provider = \"anthropic\"\nsupports_tool_calls = true",
            "provider = \"bedrock\"\nsupports_structured_output = true",
            "provider = \"openai\"\nsupports_streaming_tool_calls = true",
            "provider = \"anthropic\"\nsupports_responses = true",
        ] {
            let config: AppConfig = toml::from_str(&format!(
                "[models.fast]\n{route}\nupstream_model = \"model-a\"\napi_key_env = \"PROVIDER_KEY\""
            ))
            .expect("configuration shape should parse");
            assert!(config.validate().is_err(), "accepted {route}");
        }

        let config: AppConfig = toml::from_str(
            r#"
                [models.fast]
                provider = "openai"
                upstream_model = "model-a"
                api_key_env = "PROVIDER_KEY"
                supports_tool_calls = true
                supports_streaming_tool_calls = true
                supports_structured_output = true
                supports_responses = true
                supports_messages = true
                supports_messages_streaming = true
                supports_messages_tools = true
                supports_messages_streaming_tools = true
            "#,
        )
        .expect("configuration shape should parse");
        assert!(config.validate().is_ok());

        let invalid_messages: AppConfig = toml::from_str(
            r#"
                [models.bad]
                provider = "gemini"
                upstream_model = "gemini-2.5-flash"
                api_key_env = "PROVIDER_KEY"
                supports_messages = true
            "#,
        )
        .expect("configuration shape should parse");
        assert!(invalid_messages.validate().is_err());
    }
    #[test]
    fn image_detector_configuration_is_separate_and_validated() {
        let source = r#"
            [image_detectors.image_fixture]
            endpoint = "https://detector.example/inspect"
            api_key_env = "IMAGE_DETECTOR_KEY"
            detector_revision = "fixture-v2"
            recipient = "Fixture"
            region = "Fixture"
            retention = "None declared"
            authorized_workspaces = ["00000000-0000-4000-8000-000000000001"]
            declared_unmetered = true
            timeout_ms = 1000
            maximum_encoded_bytes = 4096
            maximum_width = 32
            maximum_height = 32
            maximum_decoded_bytes = 4096
            concurrency = 1
        "#;
        let config: AppConfig = toml::from_str(source).unwrap();
        assert!(config.detectors.is_empty());
        assert_eq!(config.image_detectors.len(), 1);
        assert!(config.validate().is_ok());
        for invalid in [
            source.replace(
                "https://detector.example/inspect",
                "http://public.example/inspect",
            ),
            source.replace("concurrency = 1", "concurrency = 5"),
            source.replace("image_fixture", "bad.name"),
        ] {
            let parsed = toml::from_str::<AppConfig>(&invalid);
            assert!(parsed.is_err() || parsed.unwrap().validate().is_err());
        }
        let legacy: AppConfig = toml::from_str("").unwrap();
        assert!(legacy.image_detectors.is_empty());
    }
}

#[test]
fn image_source_origin_is_fixed_public_https_without_request_overrides() {
    let token = format!("nis_{}", "a".repeat(64));
    let workspace_token = format!("nws_{}", "b".repeat(64));
    let configured = |origin: &str| ServerConfig {
        image_source_origin: Some(origin.into()),
        ..ServerConfig::default()
    };
    assert_eq!(
        configured("https://niu.example")
            .image_source_url(&token)
            .unwrap(),
        format!("https://niu.example/v1/media/sources/{token}")
    );
    assert_eq!(
        configured("https://niu.example")
            .image_source_url(&workspace_token)
            .unwrap(),
        format!("https://niu.example/v1/media/sources/{workspace_token}")
    );
    for origin in [
        "http://niu.example",
        "https://localhost",
        "https://127.0.0.1",
        "https://[::1]",
        "https://niu.example:8443",
        "https://user@niu.example",
        "https://niu.example/path",
        "https://niu.example?token=x",
        "https://niu.example#fragment",
        "https://x.local",
        "https://x.internal",
    ] {
        assert!(configured(origin).image_source_url(&token).is_err());
    }
    assert!(ServerConfig::default().image_source_url(&token).is_err());
    assert!(
        configured("https://niu.example")
            .image_source_url("../secret")
            .is_err()
    );
}

fn default_endpoint_timeout() -> u64 {
    3
}

#[cfg(test)]
mod routing_requirements_tests {
    use super::*;

    fn model() -> ModelConfig {
        toml::from_str(
            r#"
            provider = "openai"
            upstream_model = "example"
            api_key_env = "EXAMPLE_KEY"
            [catalog]
            context_length = 8192
            max_completion_tokens = 2048
            input_modalities = ["text", "image"]
            supported_parameters = ["reasoning"]
        "#,
        )
        .unwrap()
    }

    #[test]
    fn routing_allows_unknown_vision_and_reasoning_and_honors_explicit_declarations() {
        let mut model = model();
        let vision = ModelRequirements {
            vision: true,
            ..Default::default()
        };
        let reasoning = ModelRequirements {
            reasoning: true,
            ..Default::default()
        };
        // Explicit positive declarations match.
        assert!(vision.allows(&model));
        assert!(reasoning.allows(&model));
        // Explicit non-empty declarations that omit the optional capability are excluded.
        model.catalog.input_modalities = vec!["text".into()];
        model.catalog.supported_parameters = vec!["tools".into()];
        assert!(!vision.allows(&model));
        assert!(!reasoning.allows(&model));
        // Undeclared/empty catalog metadata defaults to pass-through so upstream decides.
        model.catalog = Default::default();
        assert!(vision.allows(&model));
        assert!(reasoning.allows(&model));
        assert!(ModelRequirements::default().allows(&model));
        // Hard protocol/capability flags (e.g. decisions) remain strictly enforced.
        assert!(
            !ModelRequirements {
                decisions: true,
                ..Default::default()
            }
            .allows(&model)
        );
    }

    #[test]
    fn routing_skips_incompatible_high_priority_model() {
        let candidates = [
            niu_storage::RoutePoolCandidate {
                alias: "text-only".into(),
                priority: 100,
                weight: 1,
                enabled: true,
            },
            niu_storage::RoutePoolCandidate {
                alias: "vision".into(),
                priority: 1,
                weight: 1,
                enabled: true,
            },
        ];
        let mut text_only = model();
        text_only.catalog.input_modalities = vec!["text".into()];
        let models = [text_only, model()];
        let requirements = ModelRequirements {
            vision: true,
            ..Default::default()
        };
        let eligible = candidates
            .iter()
            .zip(&models)
            .filter(|(_, model)| requirements.allows(model))
            .map(|(candidate, _)| (candidate, candidate.alias.as_str()))
            .collect();
        assert_eq!(crate::vendors::select_candidate(eligible), Some("vision"));
        let requirements = ModelRequirements {
            requested_output_tokens: Some(2049),
            ..Default::default()
        };
        let eligible = candidates
            .iter()
            .zip(&models)
            .filter(|(_, model)| requirements.allows(model))
            .map(|(candidate, _)| (candidate, candidate.alias.as_str()))
            .collect();
        assert_eq!(crate::vendors::select_candidate(eligible), None);
    }

    #[test]
    fn routing_filters_token_bounds_before_priority_selection() {
        let model = model();
        let requirements = |input, output| ModelRequirements {
            estimated_input_tokens: input,
            requested_output_tokens: output,
            ..Default::default()
        };
        assert!(requirements(Some(6144), Some(2048)).allows(&model));
        assert!(!requirements(Some(6145), Some(2048)).allows(&model));
        assert!(!requirements(Some(8193), None).allows(&model));
        assert!(!requirements(None, Some(2049)).allows(&model));
        assert!(!requirements(Some(u64::MAX), Some(1)).allows(&model));
        let mut unknown = model.clone();
        unknown.catalog = Default::default();
        // Undeclared token bounds remain unknown, not invented limits.
        assert!(requirements(Some(9000), Some(3000)).allows(&unknown));
        unknown.pricing = Some(RoutePricing {
            currency: "USD".into(),
            api_prompt_rate: 1,
            api_completion_rate: 1,
            cash_prompt_rate: 1,
            cash_completion_rate: 1,
            max_input_tokens: 1000,
            max_output_tokens: Some(500),
        });
        assert!(!requirements(Some(1001), None).allows(&unknown));
        assert!(!requirements(None, Some(501)).allows(&unknown));
        assert!(requirements(Some(1000), Some(500)).allows(&unknown));
    }
}
