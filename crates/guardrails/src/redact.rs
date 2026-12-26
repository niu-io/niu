//! Stateless redaction and restoration (`redact` + `restore`).
//!
//! Adapted from OpenGuardrails `guardrails/src/redact.rs` (Apache-2.0) to support
//! numbered placeholders (`[EMAIL-1]`), `replace`/`mask`/`hash` strategies,
//! overlap resolution, and digit-layout-preserving substitution without keeping
//! any server-side vault state.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RedactionStrategy {
    /// `[EMAIL]` or `[EMAIL-1]` (when reversible)
    #[default]
    Replace,
    /// `[EMAIL:******]`
    Mask,
    /// `[EMAIL:8c7dd922ad47494f]`
    Hash,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RedactionMode {
    /// Replace live content with non-reversible placeholders.
    #[default]
    Runtime,
    /// Leave live content untouched; emit metadata findings only.
    ObserveOnly,
    /// Replace live content with numbered placeholders (`[EMAIL-1]`) or custom
    /// substitutes and emit a stateless `restore_map` for the current exchange.
    RuntimeRestore,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpanFinding {
    pub start: usize,
    pub end: usize,
    pub entity_type: String,
    pub strategy: RedactionStrategy,
    pub mode: RedactionMode,
    /// Optional stand-in text (e.g., synthetic phone number) instead of `[ENTITY-N]`.
    pub substitute: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RedactionReport {
    pub changed: bool,
    /// Placeholder key (without brackets, e.g. `EMAIL-1`) or literal substitute -> original value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub restore_map: BTreeMap<String, String>,
    pub findings_count: usize,
}

/// Assigns deterministic per-exchange placeholder numbers, reusing the same
/// placeholder for identical `(entity_type, raw_value)` pairs.
#[derive(Default)]
pub struct Placeholders {
    counters: HashMap<String, usize>,
    by_value: HashMap<(String, String), String>,
}

impl Placeholders {
    pub fn assign(&mut self, entity: &str, raw: &str) -> String {
        let key = (entity.to_owned(), raw.to_owned());
        if let Some(existing) = self.by_value.get(&key) {
            return existing.clone();
        }
        let next = self.counters.entry(entity.to_owned()).or_insert(0);
        *next += 1;
        let label = format!("{entity}-{next}");
        self.by_value.insert(key, label.clone());
        label
    }
}

pub fn format_replacement(entity: &str, raw: &str, strategy: RedactionStrategy) -> String {
    match strategy {
        RedactionStrategy::Replace => format!("[{entity}]"),
        RedactionStrategy::Mask => format!("[{entity}:{}]", "*".repeat(raw.chars().count())),
        RedactionStrategy::Hash => {
            let digest = Sha256::digest(raw.as_bytes());
            let mut hex = String::with_capacity(16);
            for b in &digest[..8] {
                hex.push(nibble(b >> 4));
                hex.push(nibble(b & 0x0f));
            }
            format!("[{entity}:{hex}]")
        }
    }
}

fn nibble(v: u8) -> char {
    match v {
        0..=9 => (b'0' + v) as char,
        _ => (b'a' + (v - 10)) as char,
    }
}

/// Resolve overlapping spans deterministically: earliest start wins; on ties, longest span wins.
pub fn resolve_overlaps(mut findings: Vec<SpanFinding>) -> Vec<SpanFinding> {
    findings.sort_by(|a, b| {
        (a.start, std::cmp::Reverse(a.end)).cmp(&(b.start, std::cmp::Reverse(b.end)))
    });
    let mut out: Vec<SpanFinding> = Vec::with_capacity(findings.len());
    for f in findings {
        if f.start >= f.end {
            continue;
        }
        if let Some(last) = out.last()
            && f.start < last.end
        {
            continue;
        }
        out.push(f);
    }
    out
}

/// Apply findings to `text`, returning the transformed text and stateless report.
pub fn apply_text(
    text: &str,
    findings: Vec<SpanFinding>,
    placeholders: &mut Placeholders,
) -> (String, RedactionReport) {
    let resolved = resolve_overlaps(findings);
    let mut report = RedactionReport {
        findings_count: resolved.len(),
        ..Default::default()
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for f in resolved {
        let Some(raw) = text.get(f.start..f.end) else {
            continue;
        };
        match f.mode {
            RedactionMode::ObserveOnly => {}
            RedactionMode::Runtime => {
                let rep = f
                    .substitute
                    .unwrap_or_else(|| format_replacement(&f.entity_type, raw, f.strategy));
                edits.push((f.start, f.end, rep));
            }
            RedactionMode::RuntimeRestore => {
                if let Some(sub) = f.substitute {
                    report.restore_map.insert(sub.clone(), raw.to_owned());
                    edits.push((f.start, f.end, sub));
                } else {
                    let placeholder = placeholders.assign(&f.entity_type, raw);
                    report
                        .restore_map
                        .insert(placeholder.clone(), raw.to_owned());
                    edits.push((f.start, f.end, format!("[{placeholder}]")));
                }
            }
        }
    }
    if edits.is_empty() {
        return (text.to_owned(), report);
    }
    let mut out = text.to_owned();
    for (start, end, replacement) in edits.into_iter().rev() {
        out.replace_range(start..end, &replacement);
    }
    report.changed = true;
    (out, report)
}

/// Restore `[PLACEHOLDER-N]` entries and literal/numeric substitutes from `restore_map`.
pub fn restore(text: &str, mapping: &BTreeMap<String, String>) -> String {
    if mapping.is_empty() {
        return text.to_owned();
    }
    let mut literal: Vec<(&str, &str)> = mapping
        .iter()
        .filter(|(k, _)| !is_placeholder(k))
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    literal.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    let numbers: Vec<(Vec<char>, &str)> = literal
        .iter()
        .filter_map(|(k, v)| number_digits(k).map(|d| (d, *v)))
        .collect();

    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'outer: while i < text.len() {
        let rest = &text[i..];
        if let Some(after) = rest.strip_prefix('[')
            && let Some(close) = after.find(']')
            && let Some(value) = mapping
                .get(&after[..close])
                .filter(|_| is_placeholder(&after[..close]))
        {
            out.push_str(value);
            i += close + 2;
            continue;
        }
        for (k, v) in &literal {
            if !k.is_empty() && rest.starts_with(k) && at_boundary(text, i, i + k.len()) {
                out.push_str(v);
                i += k.len();
                continue 'outer;
            }
        }
        if !number_starts(text, i) {
            for (digits, v) in &numbers {
                if let Some(end) = match_digits(text, i, digits) {
                    out.push_str(&reshape(&text[i..end], v));
                    i = end;
                    continue 'outer;
                }
            }
        }
        let Some(c) = rest.chars().next() else {
            break;
        };
        out.push(c);
        i += c.len_utf8();
    }
    out
}

pub(crate) fn is_placeholder(k: &str) -> bool {
    k.rsplit_once('-').is_some_and(|(entity, num)| {
        !entity.is_empty()
            && entity
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            && !num.is_empty()
            && num.bytes().all(|b| b.is_ascii_digit())
    })
}

pub(crate) fn number_separator(c: char) -> bool {
    matches!(c, ' ' | '-' | '.' | '(' | ')' | '/' | '+')
}

pub(crate) fn number_digits(v: &str) -> Option<Vec<char>> {
    let digits: Vec<char> = v.chars().filter(char::is_ascii_digit).collect();
    (digits.len() >= 6 && v.chars().all(|c| c.is_ascii_digit() || number_separator(c)))
        .then_some(digits)
}

pub(crate) fn number_starts(text: &str, i: usize) -> bool {
    text[..i]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_ascii_digit())
}

pub(crate) fn at_boundary(text: &str, start: usize, end: usize) -> bool {
    let word = char::is_alphanumeric;
    let first = text[start..end].chars().next().is_some_and(word);
    let last = text[start..end].chars().next_back().is_some_and(word);
    !(first && text[..start].chars().next_back().is_some_and(word))
        && !(last && text[end..].chars().next().is_some_and(word))
}

pub(crate) fn match_digits(text: &str, start: usize, digits: &[char]) -> Option<usize> {
    let mut want = digits.iter().peekable();
    let mut end = start;
    let mut first = true;
    for (off, c) in text[start..].char_indices() {
        if want.peek().is_none() {
            break;
        }
        if c.is_ascii_digit() {
            if Some(&&c) != want.peek() {
                return None;
            }
            want.next();
            end = start + off + 1;
        } else if (!first && number_separator(c) && c != '+') || (first && (c == '+' || c == '(')) {
            continue;
        } else {
            return None;
        }
        first = false;
    }
    if want.peek().is_some()
        || text[end..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some(end)
}

pub(crate) fn reshape(layout: &str, value: &str) -> String {
    let digits: Vec<char> = value.chars().filter(char::is_ascii_digit).collect();
    if digits.len() != layout.chars().filter(char::is_ascii_digit).count() {
        return value.to_owned();
    }
    let mut d = digits.into_iter();
    layout
        .chars()
        .map(|c| {
            if c.is_ascii_digit() {
                d.next().unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding(start: usize, end: usize, entity: &str, mode: RedactionMode) -> SpanFinding {
        SpanFinding {
            start,
            end,
            entity_type: entity.into(),
            strategy: RedactionStrategy::Replace,
            mode,
            substitute: None,
        }
    }

    #[test]
    fn numbered_placeholders_reuse_and_restore_cleanly() {
        let mut ph = Placeholders::default();
        let text = "send a@b.co and c@d.io and a@b.co again";
        let (redacted, report) = apply_text(
            text,
            vec![
                finding(5, 11, "EMAIL", RedactionMode::RuntimeRestore),
                finding(16, 22, "EMAIL", RedactionMode::RuntimeRestore),
                finding(27, 33, "EMAIL", RedactionMode::RuntimeRestore),
            ],
            &mut ph,
        );
        assert!(report.changed);
        assert_eq!(redacted, "send [EMAIL-1] and [EMAIL-2] and [EMAIL-1] again");
        assert_eq!(
            restore(
                "Sent to [EMAIL-2], cc [EMAIL-1], keep [OTHER-1] and [[EMAIL-1]]",
                &report.restore_map
            ),
            "Sent to c@d.io, cc a@b.co, keep [OTHER-1] and [a@b.co]"
        );
    }

    #[test]
    fn strategies_overlap_resolution_and_digit_reshaping() {
        assert_eq!(
            format_replacement("EMAIL", "a@b.co", RedactionStrategy::Mask),
            "[EMAIL:******]"
        );
        assert_eq!(
            format_replacement("EMAIL", "a@b.co", RedactionStrategy::Hash).len(),
            "[EMAIL:]".len() + 16
        );

        let resolved = resolve_overlaps(vec![
            finding(0, 5, "A", RedactionMode::Runtime),
            finding(0, 10, "B", RedactionMode::Runtime),
            finding(8, 12, "C", RedactionMode::Runtime),
            finding(12, 14, "D", RedactionMode::Runtime),
        ]);
        assert_eq!(
            resolved
                .iter()
                .map(|f| f.entity_type.as_str())
                .collect::<Vec<_>>(),
            vec!["B", "D"]
        );

        let mut map = BTreeMap::new();
        map.insert("202-555-0143".into(), "415-555-2671".into());
        assert_eq!(
            restore("Call (202) 555 0143 or 2025550143, not 12025550143.", &map),
            "Call (415) 555 2671 or 4155552671, not 12025550143."
        );
    }

    #[test]
    fn observe_only_never_mutates_text() {
        let mut ph = Placeholders::default();
        let (out, report) = apply_text(
            "secret=value",
            vec![finding(7, 12, "SECRET", RedactionMode::ObserveOnly)],
            &mut ph,
        );
        assert!(!report.changed);
        assert_eq!(report.findings_count, 1);
        assert!(report.restore_map.is_empty());
        assert_eq!(out, "secret=value");
    }
}
