//! Shared wire format for immutable text rates; authorization and ledgers remain separate.
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenRateInput {
    #[serde(default, deserialize_with = "minimum_field")]
    pub purchase_request_fee_nanos: Option<String>,
    #[serde(default, deserialize_with = "context_tiers_field")]
    pub context_tiers: Option<Vec<niu_storage::ContextPriceTier>>,
    pub model_alias: String,
    pub currency: String,
    pub prompt_rate: String,
    pub completion_rate: String,
    pub expected_revision: Option<Uuid>,
    #[serde(default, deserialize_with = "cache_rate_field")]
    pub cached_prompt_rate: Option<Option<String>>,
    #[serde(default, deserialize_with = "cache_rate_field")]
    pub reasoning_completion_rate: Option<Option<String>>,
    #[serde(default, deserialize_with = "cache_rate_field")]
    pub cache_write_prompt_rate: Option<Option<String>>,
    #[serde(default)]
    pub activate: bool,
}
fn cache_rate_field<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

/// Customer-only extensions must not be accepted by Provider rate publication.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomerTariffInput {
    pub discount_baseline_revision: Option<Uuid>,
    #[serde(default, deserialize_with = "context_tiers_field")]
    pub context_tiers: Option<Vec<niu_storage::ContextPriceTier>>,
    pub model_alias: String,
    pub currency: String,
    pub prompt_rate: String,
    pub completion_rate: String,
    pub expected_revision: Option<Uuid>,
    #[serde(default, deserialize_with = "cache_rate_field")]
    pub cached_prompt_rate: Option<Option<String>>,
    #[serde(default, deserialize_with = "cache_rate_field")]
    pub reasoning_completion_rate: Option<Option<String>>,
    #[serde(default, deserialize_with = "cache_rate_field")]
    pub cache_write_prompt_rate: Option<Option<String>>,
    #[serde(default, deserialize_with = "minimum_field")]
    pub minimum_charge_nanos: Option<String>,
    #[serde(default, deserialize_with = "minimum_field")]
    pub request_fee_nanos: Option<String>,
}

fn minimum_field<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

fn context_tiers_field<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<niu_storage::ContextPriceTier>>, D::Error> {
    Vec::<niu_storage::ContextPriceTier>::deserialize(deserializer).map(Some)
}
