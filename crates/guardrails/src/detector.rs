//! Pure external-detector configuration, consent binding, and versioned
//! processing-fingerprint contracts. Network transport lives in the gateway.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub authorized_workspaces: Vec<uuid::Uuid>,
    #[serde(default)]
    pub cost_mode: CostMode,
    pub endpoint: String,
    pub api_key_env: String,
    pub revision: String,
    pub recipient: String,
    pub region: String,
    pub retention: String,
    pub timeout_ms: u64,
    pub concurrency: usize,
    pub max_text_bytes: usize,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CostMode {
    #[default]
    Unknown,
    DeclaredUnmetered,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub detector: String,
    pub configuration_fingerprint: String,
    pub consent_to_external_processing: bool,
}

impl Binding {
    pub fn valid(&self) -> bool {
        self.consent_to_external_processing
            && !self.detector.is_empty()
            && self.detector.len() <= 200
            && self
                .detector
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            && self.configuration_fingerprint.len() == 64
            && self
                .configuration_fingerprint
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }
}

/// Increment when extraction, payload shape, or transport processing semantics change.
/// Existing bindings must then require renewed consent, even with unchanged service settings.
pub const PROCESSING_REVISION: &str = "niu-required-input-text-v1";

impl Config {
    pub fn fingerprint(&self) -> String {
        self.processing_fingerprint(PROCESSING_REVISION)
    }

    pub fn processing_fingerprint(&self, revision: &str) -> String {
        let bytes =
            serde_json::to_vec(&(revision, self)).unwrap_or_else(|_| revision.as_bytes().to_vec());
        format!("{:x}", Sha256::digest(bytes))
    }

    #[allow(clippy::result_unit_err)]
    pub fn validate(&self) -> Result<(), ()> {
        let url = url::Url::parse(&self.endpoint).map_err(|_| ())?;
        let host = url.host_str().ok_or(())?;
        let loopback = host.eq_ignore_ascii_case("localhost")
            || host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback());
        if (url.scheme() != "https" && !(url.scheme() == "http" && loopback))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
            || [
                &self.api_key_env,
                &self.revision,
                &self.recipient,
                &self.region,
                &self.retention,
            ]
            .iter()
            .any(|v| v.trim().is_empty() || v.len() > 256 || v.chars().any(char::is_control))
            || !(1..=30_000).contains(&self.timeout_ms)
            || !(1..=16).contains(&self.concurrency)
            || !(1..=65_536).contains(&self.max_text_bytes)
        {
            return Err(());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Clear,
    Matched,
    Indeterminate,
}

#[derive(Debug, Serialize)]
pub struct InspectionResult {
    pub outcome: Outcome,
    pub reason: &'static str,
}
