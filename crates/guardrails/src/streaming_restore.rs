//! Zero-TTFT-penalty sliding-window streaming placeholder restorer.
//!
//! Ordinary text flushes immediately with zero buffering. Only when a trailing
//! suffix could be the prefix of a known `[PLACEHOLDER-N]` token (or configured
//! literal/numeric substitute) is that minimal suffix held back in `pending`
//! until the next chunk either completes the match or rules it out.
//! Memory is bounded by `O(max_candidate_len)` rather than the full response.

use crate::redact::{at_boundary, is_placeholder, number_digits, number_separator, reshape};
use std::collections::BTreeMap;

struct NumericEntry {
    digits: Vec<char>,
    original: String,
    max_len: usize,
}

/// Stateful per-stream restorer over a single exchange's stateless `restore_map`.
pub struct StreamingRestorer {
    placeholders: BTreeMap<String, String>,
    literals: Vec<(String, String)>,
    numerics: Vec<NumericEntry>,
    pending: String,
    prev_char: Option<char>,
    max_window_bytes: usize,
}

impl StreamingRestorer {
    /// Build a restorer from the exchange's `restore_map`.
    /// When `mapping` is empty, `push` is a zero-allocation pass-through.
    pub fn new(mapping: &BTreeMap<String, String>) -> Self {
        let mut placeholders = BTreeMap::new();
        let mut literals = Vec::new();
        let mut numerics = Vec::new();
        let mut max_window = 0usize;

        for (k, v) in mapping {
            if is_placeholder(k) {
                let token_len = k.len() + 2; // `[` + key + `]`
                max_window = max_window.max(token_len);
                placeholders.insert(format!("[{k}]"), v.clone());
            } else if !k.is_empty() {
                max_window = max_window.max(k.len());
                if let Some(digits) = number_digits(k) {
                    // Allow separators like `(`, `)`, `-`, spaces, `+` between digits.
                    let num_cap = digits.len().saturating_mul(2).saturating_add(4);
                    max_window = max_window.max(num_cap);
                    numerics.push(NumericEntry {
                        digits,
                        original: v.clone(),
                        max_len: num_cap,
                    });
                }
                literals.push((k.clone(), v.clone()));
            }
        }
        literals.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));

        Self {
            placeholders,
            literals,
            numerics,
            pending: String::new(),
            prev_char: None,
            max_window_bytes: max_window.clamp(0, 512),
        }
    }

    pub fn is_noop(&self) -> bool {
        self.placeholders.is_empty() && self.literals.is_empty() && self.numerics.is_empty()
    }

    /// Feed the next UTF-8 text delta and immediately receive all safe output.
    pub fn push(&mut self, delta: &str) -> String {
        if delta.is_empty() {
            return String::new();
        }
        if self.is_noop() {
            return delta.to_owned();
        }
        self.pending.push_str(delta);
        self.drain(false)
    }

    /// Flush all remaining bytes at end-of-stream (resolving any final match).
    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        self.drain(true)
    }

    fn drain(&mut self, eof: bool) -> String {
        let buf = std::mem::take(&mut self.pending);
        let mut out = String::with_capacity(buf.len());
        let mut i = 0usize;

        while i < buf.len() {
            let rest = &buf[i..];

            // 1. Complete placeholder match `[ENTITY-N]`.
            if rest.starts_with('[') {
                if let Some((token, original)) =
                    self.placeholders.iter().find(|(t, _)| rest.starts_with(t.as_str()))
                {
                    out.push_str(original);
                    self.prev_char = original.chars().next_back().or(self.prev_char);
                    i += token.len();
                    continue;
                }
                if !eof && self.placeholders.keys().any(|t| t.starts_with(rest)) {
                    // Could still complete on the next chunk.
                    self.pending.push_str(rest);
                    break;
                }
            }

            // 2. Complete literal substitute match (longest first).
            let prev = if i > 0 {
                buf[..i].chars().next_back()
            } else {
                self.prev_char
            };
            let mut matched_literal = false;
            let mut hold_for_literal = false;
            for (lit, original) in &self.literals {
                if rest.starts_with(lit.as_str()) {
                    let after_idx = i + lit.len();
                    let next_char = buf[after_idx..].chars().next();
                    let word_start = lit.chars().next().is_some_and(char::is_alphanumeric);
                    let word_end = lit.chars().next_back().is_some_and(char::is_alphanumeric);
                    let left_ok = !(word_start && prev.is_some_and(char::is_alphanumeric));
                    if word_end && next_char.is_none() && !eof {
                        // Need one more char to verify trailing word boundary.
                        hold_for_literal = true;
                        break;
                    }
                    let right_ok = !(word_end && next_char.is_some_and(char::is_alphanumeric));
                    if left_ok && right_ok {
                        out.push_str(original);
                        self.prev_char = original.chars().next_back().or(self.prev_char);
                        i = after_idx;
                        matched_literal = true;
                        break;
                    }
                    // Fallback check via shared helper when inside buffer.
                    if next_char.is_some() && at_boundary(&buf, i, after_idx) && left_ok {
                        out.push_str(original);
                        self.prev_char = original.chars().next_back().or(self.prev_char);
                        i = after_idx;
                        matched_literal = true;
                        break;
                    }
                } else if !eof && lit.starts_with(rest) {
                    let word_start = lit.chars().next().is_some_and(char::is_alphanumeric);
                    if !(word_start && prev.is_some_and(char::is_alphanumeric)) {
                        hold_for_literal = true;
                    }
                }
            }
            if matched_literal {
                continue;
            }
            if hold_for_literal && rest.len() <= self.max_window_bytes {
                self.pending.push_str(rest);
                break;
            }

            // 3. Digit-layout-agnostic numeric substitute match.
            let prev_is_digit = prev.is_some_and(|c| c.is_ascii_digit());
            let mut matched_num = false;
            let mut hold_for_num = false;
            if !prev_is_digit {
                for entry in &self.numerics {
                    match numeric_prefix_state(rest, &entry.digits, eof) {
                        NumState::Complete(end_off) => {
                            let matched_slice = &rest[..end_off];
                            let reshaped = reshape(matched_slice, &entry.original);
                            out.push_str(&reshaped);
                            self.prev_char = reshaped.chars().next_back().or(self.prev_char);
                            i += end_off;
                            matched_num = true;
                            break;
                        }
                        NumState::Incomplete if rest.len() <= entry.max_len => {
                            hold_for_num = true;
                        }
                        _ => {}
                    }
                }
            }
            if matched_num {
                continue;
            }
            if hold_for_num {
                self.pending.push_str(rest);
                break;
            }

            // 4. Safe character: emit immediately with zero buffering delay.
            let Some(c) = rest.chars().next() else {
                break;
            };
            out.push(c);
            self.prev_char = Some(c);
            i += c.len_utf8();
        }

        out
    }
}

enum NumState {
    NoMatch,
    Incomplete,
    Complete(usize),
}

fn numeric_prefix_state(text: &str, digits: &[char], eof: bool) -> NumState {
    let mut want = digits.iter().peekable();
    let mut end = 0usize;
    let mut first = true;
    for (off, c) in text.char_indices() {
        if want.peek().is_none() {
            // Trailing digit means this is a longer unrelated number.
            return if c.is_ascii_digit() {
                NumState::NoMatch
            } else {
                NumState::Complete(end)
            };
        }
        if c.is_ascii_digit() {
            if Some(&&c) != want.peek() {
                return NumState::NoMatch;
            }
            want.next();
            end = off + 1;
        } else if !first && number_separator(c) && c != '+' {
            continue;
        } else if first && (c == '+' || c == '(') {
            continue;
        } else {
            return NumState::NoMatch;
        }
        first = false;
    }
    if want.peek().is_some() {
        if first && text.is_empty() {
            NumState::NoMatch
        } else if eof {
            NumState::NoMatch
        } else {
            NumState::Incomplete
        }
    } else if eof {
        NumState::Complete(end)
    } else {
        // Wait for one trailing byte to confirm the number didn't continue with another digit.
        NumState::Incomplete
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream_through(chunks: &[&str], map: &BTreeMap<String, String>) -> String {
        let mut r = StreamingRestorer::new(map);
        let mut out = String::new();
        for c in chunks {
            out.push_str(&r.push(c));
        }
        out.push_str(&r.finish());
        out
    }

    #[test]
    fn restores_placeholder_across_arbitrary_byte_and_token_splits() {
        let mut map = BTreeMap::new();
        map.insert("API_KEY-1".into(), "sk-live-secret999".into());
        map.insert("EMAIL-1".into(), "alice@example.org".into());

        let expected = "你好，密钥是 sk-live-secret999，邮箱 alice@example.org，保留 [UNKNOWN-1]。";
        assert_eq!(
            stream_through(
                &[
                    "你好，密钥是 [API_",
                    "KEY-1]，邮箱 [E",
                    "MAIL-",
                    "1]，保留 [UNKNOWN-1]。"
                ],
                &map
            ),
            expected
        );

        // Extreme 1-char streaming splits including multibyte CJK characters.
        let full = "你好，密钥是 [API_KEY-1]，邮箱 [EMAIL-1]，保留 [UNKNOWN-1]。";
        let singles: Vec<String> = full.chars().map(|c| c.to_string()).collect();
        let refs: Vec<&str> = singles.iter().map(String::as_str).collect();
        assert_eq!(stream_through(&refs, &map), expected);
    }

    #[test]
    fn flushes_ordinary_text_immediately_with_zero_buffering() {
        let mut map = BTreeMap::new();
        map.insert("API_KEY-1".into(), "sk-secret".into());
        let mut r = StreamingRestorer::new(&map);
        assert_eq!(r.push("Hello world! "), "Hello world! ");
        assert_eq!(r.push("Price is $12.34 "), "Price is $12.34 ");
        assert_eq!(r.push("[API_"), ""); // Held minimally while prefix matches.
        assert_eq!(r.push("NOPE] "), "[API_NOPE] "); // Immediately released on mismatch.
        assert_eq!(r.finish(), "");
    }

    #[test]
    fn restores_digit_and_literal_substitutes_across_chunks() {
        let mut map = BTreeMap::new();
        map.insert("202-555-0143".into(), "415-555-2671".into());
        map.insert("Project Heron".into(), "Project Falcon".into());
        assert_eq!(
            stream_through(
                &[
                    "Call (202) ",
                    "555 0143 for ",
                    "Project He",
                    "ron; ignore 12025550143."
                ],
                &map
            ),
            "Call (415) 555 2671 for Project Falcon; ignore 12025550143."
        );
    }
}
