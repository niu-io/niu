#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

//! Configured video validation and bounded query transport; no entitlement.
pub mod asset_create;
pub mod asset_group;
pub mod asset_group_delete;
pub mod asset_group_update;
pub mod asset_list;
pub mod asset_lookup;
pub mod asset_read;
pub mod asset_signing;
pub mod asset_transport;
pub mod babelark_video;
pub mod fastrouter_actions;
pub mod fastrouter_domain;
pub mod image_detector;
pub mod image_input;
pub mod image_inspection;
pub mod media_detector;
pub mod media_inspection;
pub mod media_reference_facts;
pub mod openrouter;
pub mod output;
pub mod providers;
pub mod query;
pub mod result;
pub mod submission;
pub mod transport;
pub mod workspace_asset_validation;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use url::Url;

const CONTROLS: &[&str] = &[
    "duration",
    "resolution",
    "ratio",
    "omni_reference_task_type",
    "seed",
    "watermark",
    "camera_fixed",
    "return_last_frame",
    "frames_per_second",
    "callback_url",
];
const INPUTS: &[&str] = &["text", "image_url", "video_url", "audio_url"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValidationError {
    InvalidSchema,
    BodyTooLarge,
    InvalidJson,
    ModelMismatch,
    UnsupportedParameter,
    InvalidControl,
    InvalidContent,
    IncompatibleControls,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    Integer {
        minimum: i64,
        maximum: i64,
        default: Option<i64>,
    },
    Choice {
        values: Vec<String>,
        default: Option<String>,
    },
    Boolean {
        default: Option<bool>,
    },
    HttpsUrl {
        maximum_bytes: usize,
    },
}

impl Control {
    fn default_value(&self) -> Option<Value> {
        match self {
            Self::Integer { default, .. } => default.map(Value::from),
            Self::Choice { default, .. } => default.clone().map(Value::from),
            Self::Boolean { default, .. } => default.map(Value::from),
            Self::HttpsUrl { .. } => None,
        }
    }
    fn accepts(&self, value: &Value) -> bool {
        match self {
            Self::Integer {
                minimum, maximum, ..
            } => value
                .as_i64()
                .is_some_and(|v| v >= *minimum && v <= *maximum),
            Self::Choice { values, .. } => value
                .as_str()
                .is_some_and(|v| values.iter().any(|item| item == v)),
            Self::Boolean { .. } => value.is_boolean(),
            Self::HttpsUrl { maximum_bytes } => value
                .as_str()
                .is_some_and(|v| public_https(v, *maximum_bytes)),
        }
    }
    fn valid(&self) -> bool {
        let valid = match self {
            Self::Integer {
                minimum, maximum, ..
            } => minimum <= maximum,
            Self::Choice { values, .. } => {
                !values.is_empty()
                    && values.len() <= 64
                    && values
                        .iter()
                        .enumerate()
                        .all(|(i, v)| valid_name(v) && !values[..i].contains(v))
            }
            Self::Boolean { .. } => true,
            Self::HttpsUrl { maximum_bytes } => (1..=8192).contains(maximum_bytes),
        };
        valid
            && self
                .default_value()
                .is_none_or(|value| self.accepts(&value))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputRule {
    pub maximum_items: usize,
    pub maximum_bytes: usize,
    pub https: bool,
    pub data_mime_types: Vec<String>,
    pub roles: Vec<String>,
    pub role_required: bool,
}

/// Every range/default is configuration for an exact model/channel, not a
/// universal Provider promise. Changing this schema requires new qualification.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VideoSchema {
    pub version: u8,
    pub revision: String,
    pub model_alias: String,
    pub upstream_model: String,
    pub channel: String,
    pub maximum_body_bytes: usize,
    pub maximum_content_items: usize,
    pub inputs: BTreeMap<String, InputRule>,
    pub controls: BTreeMap<String, Control>,
    pub required_controls: Vec<String>,
    pub exclusive_controls: Vec<[String; 2]>,
    pub callbacks_qualified: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<output::OutputSchema>,
}

fn valid_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value.trim() == value
        && !value.chars().any(char::is_control)
}

/// Syntactic URL guard only. DNS, redirect and network policy remain a transport
/// obligation; the result transport applies those checks before downloading.
fn public_https(value: &str, maximum_bytes: usize) -> bool {
    if value.len() > maximum_bytes || value.trim() != value || value.chars().any(char::is_control) {
        return false;
    }
    let Ok(url) = Url::parse(value) else {
        return false;
    };
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    match url.host() {
        Some(url::Host::Domain(host)) => {
            let host = host.trim_end_matches('.');
            host.contains('.')
                && host != "localhost"
                && !host.ends_with(".localhost")
                && !host.ends_with(".local")
        }
        // Literal addresses are unavailable until the transport qualifies them.
        _ => false,
    }
}

impl VideoSchema {
    pub fn validate(&self) -> Result<(), ValidationError> {
        if self.version != 1
            || [
                &self.revision,
                &self.model_alias,
                &self.upstream_model,
                &self.channel,
            ]
            .iter()
            .any(|v| !valid_name(v))
            || !(1..=16_777_216).contains(&self.maximum_body_bytes)
            || !(1..=32).contains(&self.maximum_content_items)
            || self.inputs.is_empty()
            || self.inputs.len() > 4
            || self.controls.len() > CONTROLS.len()
            || self.required_controls.len() > CONTROLS.len()
            || self.exclusive_controls.len() > 32
        {
            return Err(ValidationError::InvalidSchema);
        }
        for (kind, rule) in &self.inputs {
            if !INPUTS.contains(&kind.as_str())
                || rule.maximum_items == 0
                || rule.maximum_items > self.maximum_content_items
                || rule.maximum_bytes == 0
                || rule.maximum_bytes > self.maximum_body_bytes
                || rule.roles.len() > 16
                || rule
                    .roles
                    .iter()
                    .enumerate()
                    .any(|(i, v)| !valid_name(v) || rule.roles[..i].contains(v))
                || (rule.role_required && rule.roles.is_empty())
                || rule.data_mime_types.len() > 16
                || rule.data_mime_types.iter().enumerate().any(|(i, v)| {
                    !valid_name(v) || !v.contains('/') || rule.data_mime_types[..i].contains(v)
                })
                || (kind != "text" && !rule.https && rule.data_mime_types.is_empty())
            {
                return Err(ValidationError::InvalidSchema);
            }
        }
        for (name, rule) in &self.controls {
            let correct_type = matches!(
                (name.as_str(), rule),
                (
                    "duration" | "seed" | "frames_per_second",
                    Control::Integer { .. }
                ) | (
                    "resolution" | "ratio" | "omni_reference_task_type",
                    Control::Choice { .. }
                ) | (
                    "watermark" | "camera_fixed" | "return_last_frame",
                    Control::Boolean { .. }
                ) | ("callback_url", Control::HttpsUrl { .. })
            );
            if !CONTROLS.contains(&name.as_str())
                || !rule.valid()
                || !correct_type
                || (name == "callback_url"
                    && (!self.callbacks_qualified || !matches!(rule, Control::HttpsUrl { .. })))
                || (name != "callback_url" && matches!(rule, Control::HttpsUrl { .. }))
            {
                return Err(ValidationError::InvalidSchema);
            }
        }
        if self.required_controls.iter().enumerate().any(|(i, name)| {
            !self.controls.contains_key(name) || self.required_controls[..i].contains(name)
        }) || self.exclusive_controls.iter().any(|pair| {
            pair[0] == pair[1]
                || pair.iter().any(|name| !self.controls.contains_key(name))
                || pair.iter().all(|name| {
                    self.controls
                        .get(name)
                        .is_some_and(|rule| rule.default_value().is_some())
                })
        }) {
            return Err(ValidationError::InvalidSchema);
        }
        if let Some(output) = &self.output {
            output.validate(self)?;
        }
        Ok(())
    }

    pub fn validate_request(&self, bytes: &[u8]) -> Result<ValidatedVideoRequest, ValidationError> {
        self.validate_request_with_ingested_images(bytes, &[])
    }

    /// Gateway-only transport validation after resolving scoped ingestion IDs.
    /// The caller must revalidate the same private bindings atomically with its
    /// dispatch claim. This method grants no authorization and must never take
    /// a client-supplied allowlist. Ordinary request validation rejects asset URIs.
    pub fn validate_request_with_ingested_images(
        &self,
        bytes: &[u8],
        references: &[(usize, &str)],
    ) -> Result<ValidatedVideoRequest, ValidationError> {
        self.validate()?;
        if !references.is_empty()
            && (self.channel != "ark-direct-v1"
                || references.len() > self.maximum_content_items
                || references
                    .iter()
                    .enumerate()
                    .any(|(index, (position, uri))| {
                        *position >= self.maximum_content_items
                            || references[..index]
                                .iter()
                                .any(|(other, _)| other == position)
                            || !uri.strip_prefix("asset://asset-").is_some_and(|id| {
                                !id.is_empty()
                                    && id.len() <= 122
                                    && id.bytes().all(|byte| {
                                        byte.is_ascii_alphanumeric() || b"_-".contains(&byte)
                                    })
                            })
                    }))
        {
            return Err(ValidationError::InvalidContent);
        }
        let references: Vec<_> = references
            .iter()
            .map(|(position, uri)| (*position, "image_url", *uri))
            .collect();
        self.validate_request_with_trusted_asset_references(bytes, &references)
    }

    /// Gateway-only validation after resolving ACTIVE workspace-owned Provider
    /// assets. Tuples are the exact content position, declared wire kind and
    /// private URI returned by storage; never build them from HTTP input.
    /// This grants no authorization: the Gateway must revalidate the same
    /// scoped bindings atomically with its final dispatch claim.
    pub fn validate_request_with_provider_assets(
        &self,
        bytes: &[u8],
        references: &[(usize, &str, &str)],
    ) -> Result<ValidatedVideoRequest, ValidationError> {
        self.validate()?;
        self.validate_provider_asset_references(references)?;
        self.validate_request_with_trusted_asset_references(bytes, references)
    }

    fn validate_provider_asset_references(
        &self,
        references: &[(usize, &str, &str)],
    ) -> Result<(), ValidationError> {
        if !references.is_empty()
            && (self.channel != "ark-direct-v1"
                || references.len() > self.maximum_content_items
                || references
                    .iter()
                    .enumerate()
                    .any(|(index, (position, kind, uri))| {
                        *position >= self.maximum_content_items
                            || !matches!(*kind, "image_url" | "video_url" | "audio_url")
                            || references[..index]
                                .iter()
                                .any(|(other, _, _)| other == position)
                            || !valid_prepared_asset_uri(uri)
                    }))
        {
            return Err(ValidationError::InvalidContent);
        }
        Ok(())
    }

    /// Re-validate a prepared request value against this schema, preserving
    /// previously validated `asset://` references on `ark-direct-v1` channels.
    /// Never call this directly on untrusted client HTTP bytes; use
    /// `validate_request` for raw client payloads.
    pub fn validate_request_value(
        &self,
        value: Value,
    ) -> Result<ValidatedVideoRequest, ValidationError> {
        self.validate_request_value_allowing_prepared_assets(value)
    }

    /// Re-validate a prepared request JSON value while accepting `asset://`
    /// references that match `ark-direct-v1` provider/ingested asset rules.
    pub fn validate_request_value_allowing_prepared_assets(
        &self,
        value: Value,
    ) -> Result<ValidatedVideoRequest, ValidationError> {
        self.validate()?;
        let extracted: Vec<(usize, String, String)> = if self.channel == "ark-direct-v1" {
            value
                .get("content")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .enumerate()
                        .filter_map(|(position, item)| {
                            let kind = item.get("type").and_then(Value::as_str)?;
                            if !matches!(kind, "image_url" | "video_url" | "audio_url") {
                                return None;
                            }
                            let uri = item
                                .get(kind)
                                .and_then(Value::as_object)
                                .and_then(|obj| obj.get("url"))
                                .and_then(Value::as_str)?;
                            if uri.starts_with("asset://") && valid_prepared_asset_uri(uri) {
                                Some((position, kind.to_owned(), uri.to_owned()))
                            } else {
                                None
                            }
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let refs: Vec<(usize, &str, &str)> = extracted
            .iter()
            .map(|(pos, kind, uri)| (*pos, kind.as_str(), uri.as_str()))
            .collect();
        self.validate_provider_asset_references(&refs)?;
        self.validate_value_with_trusted_asset_references(value, &refs)
    }

    /// Re-validate a previously constructed `ValidatedVideoRequest` against
    /// this schema (including its pinned `trusted_asset_references`).
    pub fn validate_prepared_request(
        &self,
        request: &ValidatedVideoRequest,
    ) -> Result<ValidatedVideoRequest, ValidationError> {
        self.validate()?;
        if request.body().get("model").and_then(Value::as_str) != Some(self.upstream_model.as_str())
            || request.schema_revision() != self.revision
        {
            return Err(ValidationError::ModelMismatch);
        }
        let mut client_body = request.body().clone();
        if let Some(obj) = client_body.as_object_mut() {
            obj.insert("model".into(), Value::String(self.model_alias.clone()));
        }
        let refs: Vec<(usize, &str, &str)> = request
            .trusted_asset_references
            .iter()
            .map(|(pos, kind, uri)| (*pos, kind.as_str(), uri.as_str()))
            .collect();
        self.validate_provider_asset_references(&refs)?;
        self.validate_value_with_trusted_asset_references(client_body, &refs)
    }

    // Share parsing, schema roles/counts, ordinary URL rules and effective
    // controls. Only the closed, exact trusted tuple check permits asset URIs.
    fn validate_request_with_trusted_asset_references(
        &self,
        bytes: &[u8],
        references: &[(usize, &str, &str)],
    ) -> Result<ValidatedVideoRequest, ValidationError> {
        if bytes.len() > self.maximum_body_bytes {
            return Err(ValidationError::BodyTooLarge);
        }
        let value: Value =
            serde_json::from_slice(bytes).map_err(|_| ValidationError::InvalidJson)?;
        self.validate_value_with_trusted_asset_references(value, references)
    }

    fn validate_value_with_trusted_asset_references(
        &self,
        value: Value,
        references: &[(usize, &str, &str)],
    ) -> Result<ValidatedVideoRequest, ValidationError> {
        let Value::Object(mut body) = value else {
            return Err(ValidationError::InvalidJson);
        };
        if body.get("model").and_then(Value::as_str) != Some(self.model_alias.as_str()) {
            return Err(ValidationError::ModelMismatch);
        }
        if body
            .keys()
            .any(|key| key != "model" && key != "content" && !self.controls.contains_key(key))
        {
            return Err(ValidationError::UnsupportedParameter);
        }
        let content = body
            .get("content")
            .and_then(Value::as_array)
            .ok_or(ValidationError::InvalidContent)?;
        if content.is_empty() || content.len() > self.maximum_content_items {
            return Err(ValidationError::InvalidContent);
        }
        let mut counts = BTreeMap::<&str, usize>::new();
        for (position, item) in content.iter().enumerate() {
            let item = item.as_object().ok_or(ValidationError::InvalidContent)?;
            let kind = item
                .get("type")
                .and_then(Value::as_str)
                .ok_or(ValidationError::InvalidContent)?;
            let rule = self
                .inputs
                .get(kind)
                .ok_or(ValidationError::InvalidContent)?;
            let count = counts.entry(kind).or_default();
            *count += 1;
            if *count > rule.maximum_items
                || item.keys().any(|key| {
                    key != "type"
                        && key != "role"
                        && key != if kind == "text" { "text" } else { kind }
                })
            {
                return Err(ValidationError::InvalidContent);
            }
            match item.get("role") {
                None if !rule.role_required => (),
                Some(Value::String(role)) if rule.roles.contains(role) => (),
                _ => return Err(ValidationError::InvalidContent),
            }
            if kind == "text" {
                let text = item
                    .get("text")
                    .and_then(Value::as_str)
                    .ok_or(ValidationError::InvalidContent)?;
                if text.trim().is_empty() || text.len() > rule.maximum_bytes {
                    return Err(ValidationError::InvalidContent);
                }
            } else {
                let reference = item
                    .get(kind)
                    .and_then(Value::as_object)
                    .ok_or(ValidationError::InvalidContent)?;
                if reference.len() != 1 {
                    return Err(ValidationError::InvalidContent);
                }
                let url = reference
                    .get("url")
                    .and_then(Value::as_str)
                    .ok_or(ValidationError::InvalidContent)?;
                let trusted = url.len() <= rule.maximum_bytes
                    && references
                        .iter()
                        .any(|(approved_position, approved_kind, approved_uri)| {
                            *approved_position == position
                                && *approved_kind == kind
                                && *approved_uri == url
                        });
                if !(rule.https && public_https(url, rule.maximum_bytes))
                    && !valid_data_url(url, rule, kind)
                    && !trusted
                {
                    return Err(ValidationError::InvalidContent);
                }
            }
        }
        if references.iter().any(|(position, kind, uri)| {
            content.get(*position).is_none_or(|item| {
                item["type"] != *kind || item[*kind]["url"].as_str() != Some(*uri)
            })
        }) {
            return Err(ValidationError::InvalidContent);
        }
        let mut effective = Map::new();
        for (name, rule) in &self.controls {
            let value = body.get(name).cloned().or_else(|| rule.default_value());
            if let Some(value) = value {
                if !rule.accepts(&value) {
                    return Err(ValidationError::InvalidControl);
                }
                effective.insert(name.clone(), value.clone());
                body.insert(name.clone(), value);
            }
        }
        if self
            .required_controls
            .iter()
            .any(|name| !effective.contains_key(name))
        {
            return Err(ValidationError::InvalidControl);
        }
        if self
            .exclusive_controls
            .iter()
            .any(|pair| pair.iter().all(|name| effective.contains_key(name)))
        {
            return Err(ValidationError::IncompatibleControls);
        }
        body.insert("model".into(), self.upstream_model.clone().into());
        let body = Value::Object(body);
        let body_sha256 = hash_and_bound_json(&body, self.maximum_body_bytes)?;
        let effective_output = self
            .output
            .as_ref()
            .map(|output| output.resolve(&effective, &self.revision))
            .transpose()?
            .flatten();
        Ok(ValidatedVideoRequest {
            body,
            body_sha256,
            model_alias: self.model_alias.clone(),
            effective_controls: effective,
            effective_output,
            schema_revision: self.revision.clone(),
            trusted_asset_references: references
                .iter()
                .map(|(position, kind, uri)| (*position, (*kind).to_owned(), (*uri).to_owned()))
                .collect(),
        })
    }
}

fn valid_prepared_asset_uri(uri: &str) -> bool {
    uri.strip_prefix("asset://").is_some_and(|id| {
        !id.is_empty()
            && id.len() <= 256
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-.:".contains(&byte))
    })
}

fn hash_and_bound_json(value: &Value, max_bytes: usize) -> Result<String, ValidationError> {
    use sha2::{Digest, Sha256};

    struct BoundedHasher {
        len: usize,
        limit: usize,
        hasher: Sha256,
    }

    impl std::io::Write for BoundedHasher {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let next = self
                .len
                .checked_add(buf.len())
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "overflow"))?;
            if next > self.limit {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "limit exceeded",
                ));
            }
            self.len = next;
            self.hasher.update(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let mut writer = BoundedHasher {
        len: 0,
        limit: max_bytes,
        hasher: Sha256::new(),
    };
    if let Err(err) = serde_json::to_writer(&mut writer, value) {
        return if err.is_io() {
            Err(ValidationError::BodyTooLarge)
        } else {
            Err(ValidationError::InvalidJson)
        };
    }
    Ok(format!("{:x}", writer.hasher.finalize()))
}

fn valid_data_url(value: &str, rule: &InputRule, kind: &str) -> bool {
    if value.len() > rule.maximum_bytes.saturating_mul(4) / 3 + 1024 {
        return false;
    }
    let Some((header, encoded)) = value.split_once(',') else {
        return false;
    };
    let Some(mime) = header
        .strip_prefix("data:")
        .and_then(|v| v.strip_suffix(";base64"))
    else {
        return false;
    };
    if !rule.data_mime_types.iter().any(|v| v == mime) {
        return false;
    }
    let raw = encoded.as_bytes();
    if raw.len() < 4 || !raw.len().is_multiple_of(4) {
        return false;
    }
    let mut tail = [0u8; 3];
    let Ok(tail_len) =
        base64::engine::general_purpose::STANDARD.decode_slice(&raw[raw.len() - 4..], &mut tail)
    else {
        return false;
    };
    let decoded_len = (raw.len() / 4 - 1) * 3 + tail_len;
    if decoded_len == 0 || decoded_len > rule.maximum_bytes {
        return false;
    }
    let head_encoded_len = raw.len().min(32);
    let mut head = [0u8; 24];
    let Ok(head_len) =
        base64::engine::general_purpose::STANDARD.decode_slice(&raw[..head_encoded_len], &mut head)
    else {
        return false;
    };
    if kind == "image_url"
        && !inline_image_format_parts(mime, decoded_len, &head[..head_len], &tail[..tail_len])
    {
        return false;
    }
    raw[head_encoded_len..raw.len().saturating_sub(4)]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/')
}

// Container header checks are not image decoding, content inspection or a
// qualification of remote media. Unknown inline image formats fail closed.
pub(crate) fn inline_image_format(mime: &str, bytes: &[u8]) -> bool {
    let head_len = bytes.len().min(24);
    let tail_start = bytes.len().saturating_sub(3);
    inline_image_format_parts(mime, bytes.len(), &bytes[..head_len], &bytes[tail_start..])
}

fn inline_image_format_parts(mime: &str, total_len: usize, head: &[u8], tail: &[u8]) -> bool {
    match mime {
        "image/png" => {
            total_len >= 33
                && head.len() >= 24
                && head.starts_with(b"\x89PNG\r\n\x1a\n")
                && head[8..12] == 13u32.to_be_bytes()
                && &head[12..16] == b"IHDR"
                && head[16..20] != [0; 4]
                && head[20..24] != [0; 4]
        }
        "image/jpeg" => {
            let eoi = if tail.len() >= 2 {
                tail.ends_with(&[0xff, 0xd9])
            } else {
                head.len() >= 4 && head.ends_with(&[0xff, 0xd9])
            };
            total_len >= 4 && head.starts_with(&[0xff, 0xd8, 0xff]) && eoi
        }
        "image/webp" => {
            total_len >= 20
                && head.len() >= 16
                && head.starts_with(b"RIFF")
                && &head[8..12] == b"WEBP"
                && matches!(&head[12..16], b"VP8 " | b"VP8L" | b"VP8X")
                && u32::from_le_bytes(head[4..8].try_into().unwrap_or_default()) as usize
                    == total_len - 8
        }
        _ => false,
    }
}

/// Contains user content; deliberately has no Debug implementation.
pub struct ValidatedVideoRequest {
    body: Value,
    body_sha256: String,
    model_alias: String,
    effective_controls: Map<String, Value>,
    effective_output: Option<output::EffectiveVideoOutput>,
    schema_revision: String,
    trusted_asset_references: Vec<(usize, String, String)>,
}

impl ValidatedVideoRequest {
    pub fn model_alias(&self) -> &str {
        &self.model_alias
    }
    pub fn body(&self) -> &Value {
        &self.body
    }
    pub fn body_sha256(&self) -> &str {
        &self.body_sha256
    }
    pub fn effective_controls(&self) -> &Map<String, Value> {
        &self.effective_controls
    }
    pub fn effective_output(&self) -> Option<&output::EffectiveVideoOutput> {
        self.effective_output.as_ref()
    }
    pub fn schema_revision(&self) -> &str {
        &self.schema_revision
    }
    pub fn trusted_asset_references(&self) -> &[(usize, String, String)] {
        &self.trusted_asset_references
    }
    pub fn into_body(self) -> Value {
        self.body
    }
}

/// Recognize identifiers with an explicit image-generation model token when
/// catalog `output_modalities` metadata is absent.
pub fn has_image_generation_modality_token(identifier: &str) -> bool {
    let lower = identifier.to_ascii_lowercase();
    if lower.contains("gpt-image")
        || lower.contains("gpt-5-image")
        || (lower.contains("gpt-") && lower.contains("-image"))
        || lower.contains("dall-e")
        || lower.contains("image-preview")
        || lower.contains("image-generation")
        || lower.contains("qwen-image")
        || lower.contains("nano-banana")
        || (lower.contains("gemini-") && lower.contains("-image"))
    {
        return true;
    }
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|segment| !segment.is_empty())
        .any(|token| {
            matches!(
                token,
                "seedream"
                    | "flux"
                    | "imagen"
                    | "kolors"
                    | "dalle"
                    | "ideogram"
                    | "recraft"
                    | "cogview"
            )
        })
}

/// Recognize identifiers with an explicit non-chat modality when catalog metadata is absent.
pub fn has_non_chat_modality_token(identifier: &str) -> bool {
    identifier
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|segment| !segment.is_empty())
        .any(|token| {
            matches!(
                token.to_ascii_lowercase().as_str(),
                "video"
                    | "seedance"
                    | "wan2"
                    | "kling"
                    | "veo"
                    | "sora"
                    | "vidu"
                    | "hailuo"
                    | "luma"
                    | "runway"
                    | "seedream"
                    | "flux"
                    | "imagen"
                    | "kolors"
                    | "embedding"
                    | "embeddings"
                    | "embed"
                    | "rerank"
                    | "reranker"
                    | "whisper"
                    | "tts"
                    | "asr"
                    | "moderation"
            )
        })
}

pub fn has_embedding_modality_token(identifier: &str) -> bool {
    let mut has_embed = false;
    for token in identifier
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|segment| !segment.is_empty())
    {
        match token.to_ascii_lowercase().as_str() {
            "rerank" | "reranker" => return false,
            "embedding" | "embeddings" | "embed" => has_embed = true,
            _ => {}
        }
    }
    has_embed
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ark_schema_with_output() -> VideoSchema {
        serde_json::from_value(json!({
            "version": 1,
            "revision": "ark-output-v1",
            "model_alias": "seedance-2.0",
            "upstream_model": "doubao-seedance-2-0",
            "channel": "ark-direct-v1",
            "maximum_body_bytes": 16384,
            "maximum_content_items": 8,
            "inputs": {
                "text": {
                    "maximum_items": 2,
                    "maximum_bytes": 1024,
                    "https": false,
                    "data_mime_types": [],
                    "roles": [],
                    "role_required": false
                },
                "image_url": {
                    "maximum_items": 4,
                    "maximum_bytes": 512,
                    "https": true,
                    "data_mime_types": ["image/png"],
                    "roles": ["first_frame", "reference_image"],
                    "role_required": false
                },
                "video_url": {
                    "maximum_items": 2,
                    "maximum_bytes": 512,
                    "https": true,
                    "data_mime_types": [],
                    "roles": ["reference_video"],
                    "role_required": false
                },
                "audio_url": {
                    "maximum_items": 2,
                    "maximum_bytes": 512,
                    "https": true,
                    "data_mime_types": [],
                    "roles": ["reference_audio"],
                    "role_required": false
                }
            },
            "controls": {
                "resolution": {"kind": "choice", "values": ["720p"], "default": "720p"},
                "ratio": {"kind": "choice", "values": ["16:9"], "default": "16:9"},
                "duration": {"kind": "integer", "minimum": 1, "maximum": 10, "default": 5},
                "frames_per_second": {"kind": "integer", "minimum": 24, "maximum": 60, "default": 24}
            },
            "required_controls": [],
            "exclusive_controls": [],
            "callbacks_qualified": false,
            "output": {
                "specifications": [{"resolution": "720p", "ratio": "16:9", "width": 1280, "height": 720}],
                "estimator": "SeedancePixelsV1",
                "estimator_revision": "pixels-v1"
            }
        }))
        .unwrap()
    }

    #[test]
    fn prepared_request_revalidation_preserves_ingested_and_provider_assets_and_blocks_raw_asset_uris()
     {
        let schema = ark_schema_with_output();

        // 1. Raw client request with `asset://` must still be rejected by `validate_request`
        let raw_body = json!({
            "model": "seedance-2.0",
            "content": [
                {"type": "text", "text": "animate scene"},
                {"type": "image_url", "image_url": {"url": "asset://asset-ingested-123"}}
            ]
        });
        let raw_bytes = serde_json::to_vec(&raw_body).unwrap();
        assert_eq!(
            schema.validate_request(&raw_bytes).err(),
            Some(ValidationError::InvalidContent)
        );

        // 2. Ingested image request re-validates via both `validate_request_value` and `validate_prepared_request`
        let ingested = schema
            .validate_request_with_ingested_images(&raw_bytes, &[(1, "asset://asset-ingested-123")])
            .unwrap();
        assert_eq!(ingested.trusted_asset_references().len(), 1);
        let revalidated_ingested = schema.validate_prepared_request(&ingested).unwrap();
        assert_eq!(
            revalidated_ingested.effective_output(),
            ingested.effective_output()
        );
        let mut client_body = ingested.body().clone();
        client_body["model"] = Value::String(schema.model_alias.clone());
        let revalidated_from_value = schema.validate_request_value(client_body).unwrap();
        assert_eq!(
            revalidated_from_value.effective_output(),
            ingested.effective_output()
        );

        // 3. Provider assets with image_url, video_url, and audio_url re-validate seamlessly
        let multimodal_body = json!({
            "model": "seedance-2.0",
            "content": [
                {"type": "text", "text": "multimodal reference"},
                {"type": "image_url", "role": "reference_image", "image_url": {"url": "asset://asset-img-001"}},
                {"type": "video_url", "role": "reference_video", "video_url": {"url": "asset://asset-vid-002"}},
                {"type": "audio_url", "role": "reference_audio", "audio_url": {"url": "asset://asset-aud-003"}}
            ]
        });
        let multimodal_bytes = serde_json::to_vec(&multimodal_body).unwrap();
        let prepared = schema
            .validate_request_with_provider_assets(
                &multimodal_bytes,
                &[
                    (1, "image_url", "asset://asset-img-001"),
                    (2, "video_url", "asset://asset-vid-002"),
                    (3, "audio_url", "asset://asset-aud-003"),
                ],
            )
            .unwrap();
        assert_eq!(prepared.trusted_asset_references().len(), 3);

        let revalidated_prepared = schema.validate_prepared_request(&prepared).unwrap();
        assert_eq!(
            revalidated_prepared.effective_output(),
            prepared.effective_output()
        );
        assert_eq!(
            revalidated_prepared.effective_controls(),
            prepared.effective_controls()
        );

        let mut multimodal_client_body = prepared.body().clone();
        multimodal_client_body["model"] = Value::String(schema.model_alias.clone());
        let revalidated_multimodal_value = schema
            .validate_request_value(multimodal_client_body)
            .unwrap();
        assert_eq!(
            revalidated_multimodal_value.effective_output(),
            prepared.effective_output()
        );
        assert_eq!(
            revalidated_multimodal_value.effective_controls(),
            prepared.effective_controls()
        );
    }

    #[test]
    fn recognizes_gemini_nano_banana_and_gpt_image_generation_tokens() {
        for image_model in [
            "google/gemini-2.5-flash-image",
            "google/gemini-3.1-flash-lite-image",
            "google/gemini-3.1-flash-image",
            "google/gemini-nano-banana-3",
            "google/nano-banana-pro-preview",
            "openai/gpt-5.4-image-2",
            "gpt-image-1",
            "imagen-4.0-generate-001",
        ] {
            assert!(
                has_image_generation_modality_token(image_model),
                "expected image token match for {image_model}"
            );
        }
        for non_image_model in [
            "google/gemini-4-neon",
            "google/gemini-2.5-flash-lite",
            "openai/gpt-5.4",
            "deepseek/deepseek-v4.1-flash",
            "qwen/qwen3.8-flash",
        ] {
            assert!(
                !has_image_generation_modality_token(non_image_model),
                "unexpected image token match for {non_image_model}"
            );
        }
    }
}
