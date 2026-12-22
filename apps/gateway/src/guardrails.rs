//! Gateway guardrails module: re-exports pure `niu-guardrails` engine and
//! retains the HTTP external-detector transport runtime.
pub(crate) mod detector;
#[allow(unused_imports)]
pub use niu_guardrails::{
    AccessRule, EffectiveAccess, OutputMode, OutputPolicy, PolicyDraft, PolicyValidationError,
    basic, image, input, media, output, redact, secrets, streaming_restore,
};
