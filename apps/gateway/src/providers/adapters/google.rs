use super::{ProviderAdapter, types::*};
use serde_json::Value;

/// Google AI Studio (Gemini API). Inference and model discovery use the native
/// Gemini protocol (`x-goog-api-key`, `models/*` resources). Google publishes
/// prices only in an HTML page, so there is no machine-readable source: the
/// adapter never fetches or infers a tariff and purchase rates are entered by
/// an administrator.
pub struct Google;
pub static ADAPTER: Google = Google;

impl ProviderAdapter for Google {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "google",
            name: "Google AI Studio",
            protocol: "gemini",
            api_base: "https://generativelanguage.googleapis.com/v1beta",
            website: "https://aistudio.google.com/apikey",
            price_support: PriceSupport::OfficialCatalog,
            price_source: "https://ai.google.dev/gemini-api/docs/pricing",
            adapter_version: ADAPTER_VERSION,
            capabilities: &[
                "native_gemini_protocol",
                "model_catalog_discovery",
                "no_machine_readable_prices",
            ],
            price_currency: None,
        }
    }
    fn pricing(&self, _document: &Value) -> Pricing {
        Pricing::unavailable_with_recovery(
            self.descriptor().price_source,
            "official_price_feed_not_machine_readable",
            recovery::QUALIFY_MONETARY_BASIS,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_are_never_inferred_and_use_the_native_protocol() {
        let descriptor = ADAPTER.descriptor();
        assert_eq!(descriptor.protocol, "gemini");
        assert_eq!(descriptor.price_currency, None);
        let quote = ADAPTER.pricing(&Value::Null);
        assert_eq!(quote.status, "unavailable");
        assert_eq!(
            quote.reason,
            Some("official_price_feed_not_machine_readable")
        );
        assert_eq!(quote.recovery, Some("qualify_monetary_basis"));
        assert!(quote.prices.is_empty());
    }
}
