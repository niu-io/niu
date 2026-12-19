//! Public, descriptive model metadata. Advertised prices never configure billing.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CatalogMetadata {
    pub name: Option<String>,
    /// Storage-managed. Excluded from customer-facing catalog metadata.
    #[serde(skip_serializing)]
    pub name_pinned: bool,
    pub description: Option<String>,
    pub context_length: Option<u64>,
    pub max_completion_tokens: Option<u64>,
    pub input_modalities: Vec<String>,
    pub output_modalities: Vec<String>,
    /// Explicitly advertised request parameters; absence means unknown.
    pub supported_parameters: Vec<String>,
    /// Provider-advertised USD per token, preserved separately from settlement rates.
    pub input_price: Option<String>,
    pub output_price: Option<String>,
    /// Optional provider-advertised Unix creation timestamp in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<i64>,
}

impl CatalogMetadata {
    /// Catalog descriptions are safe for customer surfaces. Provider-advertised
    /// rates are neither Niu retail tariffs nor evidence of customer charges.
    pub fn customer_metadata(&self) -> Value {
        serde_json::json!({
            "name": self.name,
            "description": self.description,
            "context_length": self.context_length,
            "max_completion_tokens": self.max_completion_tokens,
            "input_modalities": self.input_modalities,
            "output_modalities": self.output_modalities,
            "supported_parameters": self.supported_parameters,
        })
    }

    pub fn valid(&self) -> bool {
        self.name.as_ref().is_none_or(|s| s.len() <= 300)
            && self.description.as_ref().is_none_or(|s| s.len() <= 12000)
            && self.context_length.is_none_or(|v| v > 0)
            && self.max_completion_tokens.is_none_or(|v| v > 0)
            && [&self.input_modalities, &self.output_modalities]
                .iter()
                .all(|items| {
                    items.len() <= 16 && items.iter().all(|s| !s.is_empty() && s.len() <= 40)
                })
            && self.supported_parameters.len() <= 64
            && self
                .supported_parameters
                .iter()
                .all(|s| !s.is_empty() && s.len() <= 80)
            && [&self.input_price, &self.output_price].iter().all(|price| {
                price.as_ref().is_none_or(|s| {
                    s.len() <= 64 && s.parse::<f64>().is_ok_and(|v| v.is_finite() && v >= 0.0)
                })
            })
    }

    pub fn from_provider(model: &Value) -> Self {
        fn text(value: &Value, max: usize) -> Option<String> {
            value
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= max)
                .map(str::to_owned)
        }
        fn modalities(value: &Value) -> Vec<String> {
            value
                .as_array()
                .into_iter()
                .flatten()
                .take(16)
                .filter_map(|v| text(v, 40))
                .collect()
        }
        fn price(value: &Value) -> Option<String> {
            let raw = value
                .as_str()
                .map(str::to_owned)
                .or_else(|| value.as_f64().map(|v| v.to_string()))?;
            let number = raw.parse::<f64>().ok()?;
            (raw.len() <= 64 && number.is_finite() && number >= 0.0).then_some(raw)
        }
        Self {
            name: text(&model["name"], 300),
            name_pinned: false,
            description: text(&model["description"], 12000),
            context_length: model["context_length"]
                .as_u64()
                .or_else(|| model["context_window"].as_u64())
                .filter(|n| *n > 0),
            max_completion_tokens: model["top_provider"]["max_completion_tokens"]
                .as_u64()
                .or_else(|| model["max_output_tokens"].as_u64())
                .filter(|n| *n > 0),
            input_modalities: modalities(
                model["architecture"]
                    .get("input_modalities")
                    .unwrap_or(&model["input_modalities"]),
            ),
            output_modalities: modalities(
                model["architecture"]
                    .get("output_modalities")
                    .unwrap_or(&model["output_modalities"]),
            ),
            supported_parameters: model["supported_parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .take(64)
                .filter_map(|value| text(value, 80))
                .collect(),
            input_price: price(&model["pricing"]["prompt"]),
            output_price: price(&model["pricing"]["completion"]),
            created: model["created"].as_i64().filter(|ts| *ts >= 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn direct_deepseek_catalog_preserves_native_limits_and_modalities() {
        let metadata = CatalogMetadata::from_provider(&json!({
            "id":"deepseek-flash", "context_window":1048576, "max_output_tokens":393216,
            "input_modalities":["text","image"], "output_modalities":["text"]
        }));
        assert_eq!(metadata.context_length, Some(1048576));
        assert_eq!(metadata.max_completion_tokens, Some(393216));
        assert_eq!(metadata.input_modalities, vec!["text", "image"]);
        assert_eq!(metadata.output_modalities, vec!["text"]);
        assert!(metadata.valid());
    }

    #[test]
    fn customer_metadata_excludes_provider_prices_without_losing_descriptions() {
        let metadata = CatalogMetadata::from_provider(&json!({
            "name":"Example model", "description":"Model description", "context_length":8192,
            "pricing":{"prompt":"0.12345","completion":"0.54321"}
        }));
        let customer = metadata.customer_metadata();
        assert_eq!(customer["name"], "Example model");
        assert_eq!(customer["description"], "Model description");
        assert_eq!(customer["context_length"], 8192);
        assert!(customer.get("input_price").is_none());
        assert!(customer.get("output_price").is_none());
        assert!(!customer.to_string().contains("0.12345"));
        assert_eq!(metadata.input_price.as_deref(), Some("0.12345"));
    }

    #[test]
    fn advertised_parameters_survive_storage_and_customer_serialization() {
        let metadata = CatalogMetadata::from_provider(&json!({
            "supported_parameters": ["tools", "structured_outputs", "reasoning", 1, ""],
            "pricing": {"prompt": "0.12345"}
        }));
        assert!(metadata.valid());
        let saved = serde_json::to_value(&metadata).unwrap();
        let restored: CatalogMetadata = serde_json::from_value(saved).unwrap();
        assert_eq!(
            restored.customer_metadata()["supported_parameters"],
            json!(["tools", "structured_outputs", "reasoning"])
        );
        assert!(restored.customer_metadata().get("input_price").is_none());
        let legacy: CatalogMetadata = serde_json::from_value(json!({"name": "Legacy"})).unwrap();
        assert!(legacy.supported_parameters.is_empty());
        let oversized: CatalogMetadata = serde_json::from_value(json!({
            "supported_parameters": vec!["tools"; 65]
        }))
        .unwrap();
        assert!(!oversized.valid());
    }

    #[test]
    fn preserves_zero_prices_and_real_metadata_without_guessing_missing_fields() {
        let metadata = CatalogMetadata::from_provider(
            &json!({"name":"Example", "description":"A model", "context_length":128000,"architecture":{"input_modalities":["text","image"],"output_modalities":["text"]},"pricing":{"prompt":"0","completion":"0.000002"}}),
        );
        assert_eq!(metadata.input_price.as_deref(), Some("0"));
        assert_eq!(metadata.output_price.as_deref(), Some("0.000002"));
        assert_eq!(metadata.input_modalities, ["text", "image"]);
        assert_eq!(metadata.max_completion_tokens, None);
        let invalid = CatalogMetadata::from_provider(
            &json!({"pricing":{"prompt":"NaN","completion":"-1"},"context_length":-1}),
        );
        assert!(
            invalid.input_price.is_none()
                && invalid.output_price.is_none()
                && invalid.context_length.is_none()
        );
    }
}
