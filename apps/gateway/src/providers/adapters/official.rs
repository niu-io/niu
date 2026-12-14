use super::{ProviderAdapter, types::*};
use serde_json::Value;

/// First-party model Providers that publish prices only on human-readable
/// pages (or per-region consoles). They share one explicit rule: Niu never
/// fetches, scrapes or infers a tariff from these services. Inference and model
/// discovery use the documented wire protocol; purchase rates are entered by an
/// administrator, and `pricing` always reports why no quote is available.
pub struct Official {
    id: &'static str,
    name: &'static str,
    protocol: &'static str,
    api_base: &'static str,
    website: &'static str,
    api_key_url: Option<&'static str>,
    api_key_url_kind: Option<ApiKeyHelpKind>,
    model_families: &'static [&'static str],
    price_source: &'static str,
    capabilities: &'static [&'static str],
}

impl ProviderAdapter for Official {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: self.id,
            name: self.name,
            protocol: self.protocol,
            api_base: self.api_base,
            website: self.website,
            api_key_url: self.api_key_url,
            api_key_url_kind: self.api_key_url_kind,
            model_families: self.model_families,
            known_model_names: Vec::new(),
            // Not fetched: `pricing()` is answered without a source read.
            price_support: PriceSupport::OfficialCatalog,
            price_source: self.price_source,
            adapter_version: ADAPTER_VERSION,
            capabilities: self.capabilities,
            price_currency: None,
        }
    }
    fn pricing(&self, _document: &Value) -> Pricing {
        Pricing::unavailable_with_recovery(
            self.price_source,
            "official_price_feed_not_machine_readable",
            recovery::QUALIFY_MONETARY_BASIS,
        )
    }
}

const CAPS: &[&str] = &[
    "official_endpoint",
    "model_catalog_discovery",
    "no_machine_readable_prices",
];

pub static GOOGLE: Official = Official {
    id: "google",
    name: "Google AI Studio",
    protocol: "gemini",
    api_base: "https://generativelanguage.googleapis.com/v1beta",
    website: "https://aistudio.google.com/apikey",
    api_key_url: Some("https://aistudio.google.com/apikey"),
    api_key_url_kind: Some(ApiKeyHelpKind::Direct),
    model_families: &["google", "gemini", "gemma", "imagen", "veo"],
    price_source: "https://ai.google.dev/gemini-api/docs/pricing",
    capabilities: CAPS,
};
pub static OPENAI: Official = Official {
    id: "openai",
    name: "OpenAI",
    protocol: "openai",
    api_base: "https://api.openai.com/v1",
    website: "https://platform.openai.com/api-keys",
    api_key_url: Some("https://platform.openai.com/api-keys"),
    api_key_url_kind: Some(ApiKeyHelpKind::Direct),
    model_families: &[
        "openai", "gpt", "chatgpt", "o1", "o3", "o4", "sora", "dall-e", "whisper",
    ],
    price_source: "https://platform.openai.com/docs/pricing",
    capabilities: CAPS,
};
pub static ANTHROPIC: Official = Official {
    id: "anthropic",
    name: "Anthropic",
    protocol: "anthropic",
    api_base: "https://api.anthropic.com/v1",
    website: "https://console.anthropic.com/settings/keys",
    api_key_url: Some("https://console.anthropic.com/settings/keys"),
    api_key_url_kind: Some(ApiKeyHelpKind::Direct),
    model_families: &["anthropic", "claude"],
    price_source: "https://docs.anthropic.com/en/docs/about-claude/pricing",
    capabilities: CAPS,
};
/// Alibaba Cloud Model Studio (DashScope), China (Beijing) region OpenAI-compatible endpoint.
/// International accounts replace the host with `dashscope-intl.aliyuncs.com`.
pub static QWEN: Official = Official {
    id: "qwen",
    name: "Qwen (Alibaba Cloud Model Studio)",
    protocol: "openai",
    api_base: "https://dashscope.aliyuncs.com/compatible-mode/v1",
    website: "https://bailian.console.aliyun.com/?tab=model#/api-key",
    api_key_url: Some("https://bailian.console.aliyun.com/?tab=model#/api-key"),
    api_key_url_kind: Some(ApiKeyHelpKind::Direct),
    model_families: &["qwen", "qwq", "qvq", "wan", "wanx", "dashscope", "alibaba"],
    price_source: "https://help.aliyun.com/zh/model-studio/models",
    capabilities: CAPS,
};
/// Zhipu AI (Z.ai) open platform, mainland endpoint. International accounts use `https://api.z.ai/api/paas/v4`.
pub static GLM: Official = Official {
    id: "glm",
    name: "GLM (Zhipu AI)",
    protocol: "openai",
    api_base: "https://open.bigmodel.cn/api/paas/v4",
    website: "https://open.bigmodel.cn/usercenter/proj-mgmt/apikeys",
    api_key_url: Some("https://open.bigmodel.cn/usercenter/proj-mgmt/apikeys"),
    api_key_url_kind: Some(ApiKeyHelpKind::Direct),
    model_families: &[
        "glm", "chatglm", "zhipu", "zai", "z-ai", "cogview", "cogvideo",
    ],
    price_source: "https://open.bigmodel.cn/pricing",
    capabilities: CAPS,
};
/// Volcengine Ark (Doubao, Seedance), China (Beijing) region.
pub static VOLCENGINE: Official = Official {
    id: "volcengine",
    name: "Volcengine Ark",
    protocol: "ark",
    api_base: "https://ark.cn-beijing.volces.com/api/v3",
    website: "https://console.volcengine.com/ark/region:ark+cn-beijing/apikey",
    api_key_url: Some("https://console.volcengine.com/ark/region:ark+cn-beijing/apikey"),
    api_key_url_kind: Some(ApiKeyHelpKind::Direct),
    model_families: &[
        "volcengine",
        "doubao",
        "seedance",
        "seedream",
        "ark",
        "bytedance",
    ],
    price_source: "https://www.volcengine.com/docs/82379",
    capabilities: CAPS,
};
pub static MINIMAX: Official = Official {
    id: "minimax",
    name: "MiniMax (minimax.io)",
    protocol: "openai",
    api_base: "https://api.minimax.io/v1",
    website: "https://platform.minimax.io/user-center/basic-information/interface-key",
    api_key_url: Some("https://platform.minimax.io/user-center/basic-information/interface-key"),
    api_key_url_kind: Some(ApiKeyHelpKind::Direct),
    model_families: &["minimax", "abab", "hailuo"],
    price_source: "https://platform.minimax.io/docs/pricing/overview",
    capabilities: CAPS,
};
pub static MINIMAX_CN: Official = Official {
    id: "minimax-cn",
    name: "MiniMax (minimax.cn)",
    protocol: "openai",
    api_base: "https://api.minimax.cn/v1",
    website: "https://platform.minimax.cn/user-center/basic-information/interface-key",
    api_key_url: Some("https://platform.minimax.cn/user-center/basic-information/interface-key"),
    api_key_url_kind: Some(ApiKeyHelpKind::Direct),
    model_families: &["minimax", "abab", "hailuo"],
    price_source: "https://platform.minimax.cn/docs/pricing/overview",
    capabilities: CAPS,
};

pub static TYPESAFE: Official = Official {
    id: "typesafe",
    name: "TypeSafe",
    protocol: "openai",
    api_base: crate::typesafe::BASE,
    website: "https://console.typesafe.ai/keys",
    api_key_url: Some("https://console.typesafe.ai/keys"),
    api_key_url_kind: Some(ApiKeyHelpKind::Direct),
    model_families: &["typesafe", "jev", "systemone", "system one"],
    price_source: "https://typesafe.ai/pricing",
    capabilities: CAPS,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_endpoints_never_infer_prices() {
        for adapter in [
            &GOOGLE,
            &OPENAI,
            &ANTHROPIC,
            &QWEN,
            &GLM,
            &VOLCENGINE,
            &MINIMAX,
            &MINIMAX_CN,
            &TYPESAFE,
        ] {
            let descriptor = adapter.descriptor();
            assert!(
                descriptor.api_base.starts_with("https://"),
                "{}",
                descriptor.id
            );
            assert_eq!(descriptor.price_currency, None, "{}", descriptor.id);
            let quote = adapter.pricing(&Value::Null);
            assert_eq!(quote.status, "unavailable", "{}", descriptor.id);
            assert_eq!(
                quote.reason,
                Some("official_price_feed_not_machine_readable")
            );
            assert_eq!(quote.recovery, Some("qualify_monetary_basis"));
            assert!(quote.prices.is_empty());
        }
        assert_eq!(GOOGLE.descriptor().protocol, "gemini");
        assert_eq!(ANTHROPIC.descriptor().protocol, "anthropic");
        assert_eq!(VOLCENGINE.descriptor().protocol, "ark");
    }
}
