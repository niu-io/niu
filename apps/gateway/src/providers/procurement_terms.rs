//! Server-side account-level procurement terms parsing, preview, authorization,
//! and read-only history (I1 .45 / N1 150–151 / P1 158–163 / .64 / AB1 .89 / AC1 .90–.91).
//!
//! Security & commercial invariants:
//! - Private contract clauses are parsed strictly locally on the Niu server;
//!   never sent to any external parser.
//! - Exact integer basis-point arithmetic (10000 bps = 100.00%) across Chinese
//!   and English clauses; zero floating-point rounding drift.
//! - Direction-aware semantics (AB1 .89):
//!   * `八折`, `下浮20%`, `减免20%`, `优惠20%`, `比官方价便宜20%`, `20% off` -> 8000 bps (pay 80%).
//!   * `官方价的20%`, `原价的20%`, `20% of official` -> 2000 bps (pay 20%).
//!   * `上浮20%`, `高于官方价20%`, `20% above official` -> 12000 bps (120%, retained for review,
//!     excluded from automatic activation, NEVER coerced to a smaller number).
//!   * Ranges (`七到八折`, `7-8折`, `20%-30%`) and add-on fees (`八折另收5%手续费`) are NEVER
//!     truncated or silently dropped; explicit fee bases compute exact combined payable bps,
//!     and ambiguous/missing facts surface one concise clarifying question.
//! - Discount clauses save independently as valid versioned terms even before an official
//!   reference sheet has been fetched; missing official references are looked up automatically.
//! - Procurement basis is strictly separated from customer retail selling rates:
//!   no default retail markup is ever invented and operators are never asked to
//!   enter selling prices inside procurement terms.
//! - Net quotes / fixed net rates are NEVER discounted a second time.
//! - Account identity is derived strictly on the server from persisted credential
//!   evidence (`key_ordinal`, `credential_effective_revision`, `created_at`) — NEVER from
//!   client-supplied positions, enabled counts, masked suffixes, or `discovered.first()`.
//! - Preview and commit share the exact same parser, validation, target credential revision,
//!   prior agreement version, and SHA-256 preview digest; stale or ambiguous writes are rejected.

use std::collections::BTreeSet;

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use niu_storage::{
    NewCommercialSellingPolicy, NewProviderProcurementTerms, ProviderDiscoveredModelForTerms,
    ProviderKeyAccountRow, vendor_account_scope_key,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    error::ApiError,
    state::{AdminAuthorization, AppState},
};

fn actor_label(auth: &AdminAuthorization) -> String {
    match auth {
        AdminAuthorization::Installation => "installation".to_owned(),
        AdminAuthorization::Operator(op) => format!("operator:{}", op.id),
    }
}

/// Exact decimal string (e.g. `"0.50"`, `"0.042"`, `"12"`) to integer currency
/// nanounits per 1M tokens (`1.0` = `1_000_000_000`). Rejects negatives and > 9 decimals.
pub(crate) fn parse_decimal_to_nanos_per_million(raw: &str) -> Option<i64> {
    let trimmed = raw.trim().trim_start_matches(['$', '¥', '￥', '€', '£']);
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }
    let mut parts = trimmed.split('.');
    let whole_str = parts.next()?;
    let frac_str = parts.next();
    if parts.next().is_some() {
        return None;
    }
    if whole_str.is_empty() && frac_str.is_none_or(str::is_empty) {
        return None;
    }
    if !whole_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let whole: i128 = if whole_str.is_empty() {
        0
    } else {
        whole_str.parse().ok()?
    };
    let frac: i128 = match frac_str {
        None | Some("") => 0,
        Some(f) => {
            if f.len() > 9 || !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let padded = format!("{f:0<9}");
            padded.parse().ok()?
        }
    };
    let total = whole.checked_mul(1_000_000_000)?.checked_add(frac)?;
    if !(0..=1_000_000_000_000_000).contains(&total) {
        return None;
    }
    i64::try_from(total).ok()
}

pub(crate) fn format_nanos_per_million(nanos: i64) -> String {
    let whole = nanos / 1_000_000_000;
    let frac = (nanos % 1_000_000_000).unsigned_abs();
    if frac == 0 {
        return whole.to_string();
    }
    let frac_str = format!("{frac:09}");
    let trimmed = frac_str.trim_end_matches('0');
    format!("{whole}.{trimmed}")
}

/// Parse an exact non-negative percentage string (`"20"`, `"6.5"`, `"12.25"`) into integer
/// basis points (`1%` = `100` bps, `0.01%` = `1` bp). Supports up to 2 decimal places without `f64`.
pub(crate) fn parse_exact_percent_bps(raw: &str) -> Option<i32> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }
    let mut parts = trimmed.split('.');
    let whole_str = parts.next()?;
    let frac_str = parts.next();
    if parts.next().is_some() {
        return None;
    }
    if whole_str.is_empty() && frac_str.is_none_or(str::is_empty) {
        return None;
    }
    if !whole_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let whole: i32 = if whole_str.is_empty() {
        0
    } else {
        whole_str.parse().ok()?
    };
    let frac: i32 = match frac_str {
        None | Some("") => 0,
        Some(f) => {
            if f.len() > 2 || !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let padded = format!("{f:0<2}");
            padded.parse().ok()?
        }
    };
    let total = whole.checked_mul(100)?.checked_add(frac)?;
    if !(0..=100_000).contains(&total) {
        return None;
    }
    Some(total)
}

/// Format integer basis points as exact percentage string without trailing zeroes:
/// `8000` -> `"80"`, `6500` -> `"65"`, `6550` -> `"65.5"`, `12000` -> `"120"`, `8425` -> `"84.25"`.
pub(crate) fn format_bps_percent(bps: i32) -> String {
    let whole = bps / 100;
    let frac = (bps % 100).unsigned_abs();
    if frac == 0 {
        return whole.to_string();
    }
    let frac_str = format!("{frac:02}");
    let trimmed = frac_str.trim_end_matches('0');
    format!("{whole}.{trimmed}")
}

/// Convert a payable basis-point ratio `< 10000` into a natural Chinese `折` label when exact
/// to 0.1 折 (`8000 -> "八折"`, `6500 -> "六五折"`, `2000 -> "两折"`).
pub(crate) fn format_bps_zhe_zh(bps: i32) -> Option<String> {
    if !(100..10000).contains(&bps) {
        return None;
    }
    if bps % 1000 == 0 {
        let d = bps / 1000;
        let word = match d {
            1 => "一",
            2 => "两",
            3 => "三",
            4 => "四",
            5 => "五",
            6 => "六",
            7 => "七",
            8 => "八",
            9 => "九",
            _ => return None,
        };
        return Some(format!("{word}折"));
    }
    if bps % 100 == 0 {
        let tens = bps / 1000;
        let ones = (bps % 1000) / 100;
        let digit = |v: i32| match v {
            0 => Some('零'),
            1 => Some('一'),
            2 => Some('二'),
            3 => Some('三'),
            4 => Some('四'),
            5 => Some('五'),
            6 => Some('六'),
            7 => Some('七'),
            8 => Some('八'),
            9 => Some('九'),
            _ => None,
        };
        if tens == 0 {
            return Some(format!("0.{ones}折"));
        }
        return digit(tens)
            .zip(digit(ones))
            .map(|(a, b)| format!("{a}{b}折"));
    }
    let whole_zhe = bps / 1000;
    let rem = bps % 1000;
    let rem_str = format!("{rem:03}");
    let trimmed = rem_str.trim_end_matches('0');
    Some(format!("{whole_zhe}.{trimmed}折"))
}

fn parse_single_zhe_token_bps(raw: &str) -> Result<Option<i32>, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.starts_with('-') || trimmed.contains('负') {
        return Err("negative_discount_invalid");
    }
    if trimmed.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        let mut parts = trimmed.split('.');
        let whole_str = parts.next().unwrap_or("");
        let frac_str = parts.next();
        if parts.next().is_some() {
            return Err("discount_out_of_range");
        }
        let whole: i32 = if whole_str.is_empty() {
            0
        } else {
            whole_str.parse().map_err(|_| "discount_out_of_range")?
        };
        let bps = if frac_str.is_none() && (11..=99).contains(&whole) {
            // Classic two-digit Chinese shorthand: "85折" = 85% (8500 bps), "65折" = 65%.
            whole * 100
        } else if whole <= 10 {
            let frac_bps: i32 = match frac_str {
                None | Some("") => 0,
                Some(f) => {
                    if f.len() > 3 || !f.bytes().all(|b| b.is_ascii_digit()) {
                        return Err("discount_out_of_range");
                    }
                    let padded = format!("{f:0<3}");
                    padded.parse().map_err(|_| "discount_out_of_range")?
                }
            };
            whole * 1000 + frac_bps
        } else {
            return Err("discount_out_of_range");
        };
        if (1..=10000).contains(&bps) {
            return Ok(Some(bps));
        }
        return Err("discount_out_of_range");
    }
    let digit = |c: char| -> Option<i32> {
        match c {
            '零' => Some(0),
            '一' => Some(1),
            '二' | '两' => Some(2),
            '三' => Some(3),
            '四' => Some(4),
            '五' => Some(5),
            '六' => Some(6),
            '七' => Some(7),
            '八' => Some(8),
            '九' => Some(9),
            _ => None,
        }
    };
    let chars: Vec<char> = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    let bps = match chars.as_slice() {
        [a] => digit(*a).map(|d| d * 1000),
        [a, b] => digit(*a).zip(digit(*b)).map(|(x, y)| x * 1000 + y * 100),
        [a, '点', b] => digit(*a).zip(digit(*b)).map(|(x, y)| x * 1000 + y * 100),
        [a, '点', b, c] => digit(*a)
            .zip(digit(*b))
            .zip(digit(*c))
            .map(|((x, y), z)| x * 1000 + y * 100 + z * 10),
        _ => None,
    };
    match bps {
        Some(v) if (1..=10000).contains(&v) => Ok(Some(v)),
        Some(_) => Err("discount_out_of_range"),
        None => Ok(None),
    }
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct ClauseIssue {
    pub code: &'static str,
    pub message_en: String,
    pub message_zh: String,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct AddonFeeBreakdown {
    pub base_bps: i32,
    pub fee_bps: i32,
    pub fee_base: &'static str,
    pub combined_bps: i32,
    pub fee_example_amount: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) enum StartScheduleHint {
    /// Relative start at first day of next calendar month (`下个月起`, `下月起`, `次月起`, `next month`).
    NextMonthStart,
    /// Explicit calendar start date (`YYYY-MM-DD`, `YYYY年M月D日起`).
    ExplicitDate(String),
    /// Unresolvable future start (`下季度`, `明年`, etc.) that must NOT silently start now.
    AmbiguousFuture,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) enum EndScheduleHint {
    /// End of current calendar month inclusive (`本月底结束`, `end of this month`).
    ThisMonthEndInclusive,
    /// End of next calendar month inclusive (`下月底结束`, `下个月底结束`, `end of next month`).
    NextMonthEndInclusive,
    /// Explicit calendar end date (`至 2027-01-31` inclusive or `2027-02-01前` exclusive).
    ExplicitDate { date: String, inclusive: bool },
    /// Unresolvable end boundary (`到期`, `截止`, `结束` without resolvable calendar date).
    AmbiguousEnd,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct MonthRangeHint {
    pub year: i32,
    pub start_month: i32,
    pub end_month: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RelativeDurationHint {
    pub count: u32,
    pub unit: &'static str,
    pub label_zh: String,
    pub label_en: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct MonthlyMinimumHint {
    pub amount_nanos: i64,
    pub amount_display: String,
    pub currency: Option<String>,
    pub charge_amount_nanos: Option<i64>,
    pub charge_amount_display: Option<String>,
    pub charge_currency: Option<String>,
    pub threshold_charge_mismatch: bool,
    pub has_account_scope: bool,
    pub has_post_discount_basis: bool,
    #[serde(skip_serializing)]
    pub matched_spans: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub(crate) struct ClauseSchedule {
    pub start: Option<StartScheduleHint>,
    pub end: Option<EndScheduleHint>,
    pub month_range: Option<MonthRangeHint>,
    pub relative_duration: Option<RelativeDurationHint>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct DimensionRateReadback {
    /// `"input"`, `"output"`, `"cached_input"`, or `"reasoning_output"`.
    pub dimension: &'static str,
    pub payable_bps: Option<i32>,
    pub payable_percent: Option<String>,
    pub zhe_label_zh: Option<String>,
    pub is_official_list: bool,
    pub is_free: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RebateHint {
    pub rate_bps: Option<i32>,
    pub rate_percent: Option<String>,
    /// `"quarterly"`, `"monthly"`, `"annual"`, or `"post_period"`.
    pub period: &'static str,
    /// `"official_list"`, `"discounted_net"`, or `"unspecified"`.
    pub basis: &'static str,
}

#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct ParsedClause {
    pub basis_kind: Option<String>,
    pub currency: Option<String>,
    pub discount_bps: Option<i32>,
    /// Preview payable ratio in basis points even when auto-activation is blocked
    /// (for example `12000` for `上浮20%` so read-back faithfully displays 120% rather than 20%).
    pub payable_bps_preview: Option<i32>,
    /// Explicit base + add-on fee breakdown when automatically computed (AF1 256).
    pub addon_fee_breakdown: Option<AddonFeeBreakdown>,
    /// Explicit per-dimension rates read back separately (AN1 289: e.g. input 80%, output list price).
    pub dimension_rates: Vec<DimensionRateReadback>,
    /// Later rebate / post-period credit preserved separately from live per-request rate (AN1 290).
    pub rebate_hint: Option<RebateHint>,
    /// Non-binding epistemic or temporal guard (`"historical_current_unknown"`, `"historical_only"`,
    /// `"estimate_or_unconfirmed"`, `"negated_terms"`, AN1 287–288).
    pub non_binding_kind: Option<&'static str>,
    pub historical_rate_bps: Option<i32>,
    pub historical_period_zh: Option<String>,
    pub historical_period_en: Option<String>,
    /// Grammatical start/end schedule hints extracted from the clause (AF1 253–254 & End dates / AH1 262–265).
    pub schedule: ClauseSchedule,
    /// Detected quota/cap tier label when a limited-quantity clause is missing excess pricing (AF1 255).
    pub limited_tier_label: Option<String>,
    /// Detected monthly minimum commitment when present in clause text (AH1 262–265).
    pub monthly_minimum: Option<MonthlyMinimumHint>,
    /// Residual unrecognized restriction sub-clauses captured by fail-closed coverage guard.
    pub unresolved_qualifiers: Vec<String>,
    pub fixed_prompt_rate: Option<i64>,
    pub fixed_completion_rate: Option<i64>,
    pub fixed_cached_prompt_rate: Option<i64>,
    /// Explicitly stated pricing mode (`"floating"` or `"fixed"`), or `None` ("unspecified").
    pub pricing_mode: Option<String>,
    /// Explicitly recognized modality/contract scope (`"standard_text"`, `"all_discovered_account"`, etc.).
    pub scope_kind: Option<String>,
    /// True when the operator explicitly stated they do not yet know the purchase cost
    /// with no other pricing terms (AL1 277 / AN1 287: valid state, close cleanly with no forced draft).
    pub unknown_cost_acknowledged: bool,
    pub exclude_clauses: Vec<String>,
    /// Blocking ambiguities or unsupported compound clauses that must be clarified
    /// rather than guessing, truncating, or dropping unmatched clauses.
    pub clause_issues: Vec<ClauseIssue>,
}

fn extract_numbers_after(haystack: &str, keywords: &[&str]) -> Vec<String> {
    let lower = haystack.to_ascii_lowercase();
    let mut found: Vec<((usize, usize), String)> = Vec::new();
    for kw in keywords {
        let kw_lower = kw.to_ascii_lowercase();
        let mut search_from = 0usize;
        while let Some(pos) = lower[search_from..].find(&kw_lower) {
            let start = search_from + pos + kw_lower.len();
            let rest = &haystack[start..];
            let mut started = false;
            let mut num_start = 0usize;
            let mut num_end = 0usize;
            for (idx, ch) in rest.char_indices() {
                if !started {
                    if idx > 28 || matches!(ch, '，' | ',' | '。' | ';' | '；' | '\n') {
                        break;
                    }
                    if ch == '-' || ch.is_ascii_digit() {
                        started = true;
                        num_start = idx;
                        num_end = idx + ch.len_utf8();
                    }
                } else if ch.is_ascii_digit() || ch == '.' {
                    num_end = idx + ch.len_utf8();
                } else {
                    break;
                }
            }
            if started {
                let candidate = &rest[num_start..num_end];
                // Do not treat percentages/fractions (e.g. "输入优惠20%", "八成") as per-1M currency rates!
                let after_num = rest[num_end..].trim_start();
                if candidate != "-"
                    && !after_num.starts_with('%')
                    && !after_num.starts_with('折')
                    && !after_num.starts_with('成')
                {
                    let abs_span = (start + num_start, start + num_end);
                    if !found.iter().any(|(s, _)| *s == abs_span) {
                        found.push((abs_span, candidate.to_owned()));
                    }
                }
            }
            search_from = start;
        }
    }
    found.sort_by_key(|(span, _)| *span);
    found.into_iter().map(|(_, v)| v).collect()
}

fn is_zhe_num_char(c: char) -> bool {
    c.is_ascii_digit()
        || c == '.'
        || c == '-'
        || c.is_whitespace()
        || matches!(
            c,
            '一' | '二' | '两' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '零' | '点' | '负'
        )
}

fn is_range_connector_char(c: char) -> bool {
    matches!(c, '到' | '至' | '或' | '~' | '～' | '-' | '—' | '–')
}

#[derive(Debug, Clone)]
enum ZheMatch {
    Single(i32),
    Range(i32, i32),
    Err(&'static str),
}

fn scan_chinese_zhe_tokens(text: &str) -> Vec<ZheMatch> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while let Some(rel) = text[offset..].find('折') {
        let zhe_pos = offset + rel;
        offset = zhe_pos + '折'.len_utf8();
        let before = &text[..zhe_pos];

        // Extract the full immediate numeric/range suffix before `折`, stopping at clause delimiters.
        // Handles both `七折` / `6.5折` AND ranges like `七到八折`, `7-8折`, `7~8折`, `七至八折`, `6.5-7.5折`,
        // AND `七折到八折` (where an earlier `折` immediately precedes `到`/`至`/`-`/`~`/`或`).
        let right_token: String = before
            .chars()
            .rev()
            .take_while(|c| is_zhe_num_char(*c) && *c != '-')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let right_trimmed = right_token.trim();

        // Check for negative sign immediately before `right_token` (only when preceded by non-digit/non-zhe)
        let before_right_len = before.len().saturating_sub(right_token.len());
        let before_right = &before[..before_right_len];
        let trimmed_before_right = before_right.trim_end();

        if let Some(last_ch) = trimmed_before_right.chars().next_back()
            && is_range_connector_char(last_ch)
            && !right_trimmed.is_empty()
        {
            let before_conn = trimmed_before_right[..trimmed_before_right.len() - last_ch.len_utf8()]
                .trim_end();
            // Handle `七折到八折` (strip optional trailing `折` from left side)
            let left_src = before_conn.strip_suffix('折').unwrap_or(before_conn);
            let left_token: String = left_src
                .chars()
                .rev()
                .take_while(|c| is_zhe_num_char(*c) && *c != '-')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let left_trimmed = left_token.trim();
            if !left_trimmed.is_empty()
                && let (Ok(Some(l_bps)), Ok(Some(r_bps))) = (
                    parse_single_zhe_token_bps(left_trimmed),
                    parse_single_zhe_token_bps(right_trimmed),
                )
            {
                if before_conn.ends_with('折') {
                    // Replace the previously emitted single match for the left `折` with the range!
                    out.pop();
                }
                out.push(ZheMatch::Range(l_bps, r_bps));
                continue;
            }
            // If `last_ch == '-'` and left side was NOT a number, treat as negative number!
            if last_ch == '-' && left_trimmed.is_empty() {
                out.push(ZheMatch::Err("negative_discount_invalid"));
                continue;
            }
        }

        if right_trimmed.is_empty() {
            continue;
        }
        match parse_single_zhe_token_bps(right_trimmed) {
            Ok(Some(bps)) => out.push(ZheMatch::Single(bps)),
            Ok(None) => {}
            Err(code) => out.push(ZheMatch::Err(code)),
        }
    }
    out
}

fn clause_window_before(text: &str, byte_end: usize, max_chars: usize) -> &str {
    let slice = &text[..byte_end];
    let mut boundary = 0usize;
    let mut taken = 0usize;
    for (idx, ch) in slice.char_indices().rev() {
        if matches!(ch, '。' | '；' | ';' | '\n') {
            boundary = idx + ch.len_utf8();
            break;
        }
        taken += 1;
        boundary = idx;
        if taken >= max_chars {
            break;
        }
    }
    &slice[boundary..]
}

fn subclause_before(text: &str, byte_end: usize) -> &str {
    let slice = &text[..byte_end];
    let mut boundary = 0usize;
    for (idx, ch) in slice.char_indices().rev() {
        if matches!(ch, '，' | ',' | '。' | '；' | ';' | '\n' | '、') {
            boundary = idx + ch.len_utf8();
            break;
        }
    }
    &slice[boundary..]
}

fn subclause_after(text: &str, byte_start: usize) -> &str {
    let slice = &text[byte_start..];
    for (idx, ch) in slice.char_indices() {
        if matches!(ch, '，' | ',' | '。' | '；' | ';' | '\n' | '、') {
            return &slice[..idx];
        }
    }
    slice
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AddonFeeBase {
    Official,
    Discounted,
    Unspecified,
}

#[derive(Debug, Clone)]
enum PercentToken {
    /// Payable ratio directly (e.g. `下浮20%` -> 8000, `官方价的20%` -> 2000).
    PayableBps(i32),
    /// Surcharge above official list (e.g. `上浮20%` -> 12000). Never coerced downward!
    SurchargePayableBps(i32),
    /// Additional fee/service charge/tax on top of a base rate (`另收5%手续费`).
    AddonFee { pct_bps: i32, base: AddonFeeBase },
    /// Range of percentages (`20%-30%`, `70% to 80%`).
    Range(i32, i32),
    /// Ambiguous percentage direction (e.g. bare `"折扣20%"` without `下浮`/`减免`/`的`).
    AmbiguousDirection(i32),
    /// Negative or out-of-range percentage.
    Invalid(&'static str),
    /// Unclassified percentage token (never silently dropped!).
    Unmatched(i32),
}

/// Parse a Chinese or ASCII number (`"二十"` -> `"20"`, `"八十"` -> `"80"`, `"六十五"` -> `"65"`,
/// `"十二点五"` -> `"12.5"`, `"20"` -> `"20"`, `"7.5"` -> `"7.5"`) for spelled-out `百分之<num>`.
fn parse_zh_or_ascii_percent_num(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.bytes().all(|b| b.is_ascii_digit() || b == b'.') && s.bytes().any(|b| b.is_ascii_digit()) {
        return Some(s.to_owned());
    }
    let digit = |c: char| -> Option<u32> {
        match c {
            '零' | '〇' => Some(0),
            '一' => Some(1),
            '二' | '两' => Some(2),
            '三' => Some(3),
            '四' => Some(4),
            '五' => Some(5),
            '六' => Some(6),
            '七' => Some(7),
            '八' => Some(8),
            '九' => Some(9),
            _ => None,
        }
    };
    let (int_part, frac_part) = match s.split_once('点') {
        Some((i, f)) => (i, Some(f)),
        None => (s, None),
    };
    let int_val: u32 = if int_part.is_empty() {
        0
    } else if int_part.bytes().all(|b| b.is_ascii_digit()) {
        int_part.parse().ok()?
    } else {
        let mut total = 0u32;
        let mut current = 0u32;
        let mut saw_any = false;
        for ch in int_part.chars() {
            if let Some(d) = digit(ch) {
                current = d;
                saw_any = true;
            } else if ch == '十' {
                total = total.checked_add(if current == 0 && !saw_any { 10 } else { current * 10 })?;
                current = 0;
                saw_any = true;
            } else if ch == '百' {
                total = total.checked_add(if current == 0 && !saw_any { 100 } else { current * 100 })?;
                current = 0;
                saw_any = true;
            } else {
                return None;
            }
        }
        if !saw_any {
            return None;
        }
        total.checked_add(current)?
    };
    if let Some(fp) = frac_part {
        if fp.is_empty() {
            return None;
        }
        let mut frac_digits = String::new();
        for ch in fp.chars() {
            if ch.is_ascii_digit() {
                frac_digits.push(ch);
            } else {
                let d = digit(ch)?;
                frac_digits.push(char::from_digit(d, 10)?);
            }
        }
        Some(format!("{int_val}.{frac_digits}"))
    } else {
        Some(int_val.to_string())
    }
}

/// Normalize spelled-out Chinese percentages (`百分之二十` -> `20%`, `百分之八十` -> `80%`,
/// `百分之十二点五` -> `12.5%`, `百分之二十到三十` -> `20%到30%`) purely for scanning so
/// ordinary Chinese prose works identically to `%` without mutating stored `clause_text` (AL1 278).
fn normalize_spelled_chinese_percents(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0usize;
    let is_zh_pct_char = |c: char| {
        c.is_ascii_digit()
            || c == '.'
            || matches!(
                c,
                '零' | '〇' | '一' | '二' | '两' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十' | '百' | '点'
            )
    };
    while let Some(rel) = text[cursor..].find("百分之") {
        let start = cursor + rel;
        out.push_str(&text[cursor..start]);
        let after = &text[start + "百分之".len()..];
        let ws_len = after.len() - after.trim_start().len();
        let after_ws = &after[ws_len..];
        let num_len: usize = after_ws
            .char_indices()
            .take_while(|(_, c)| is_zh_pct_char(*c))
            .last()
            .map(|(idx, c)| idx + c.len_utf8())
            .unwrap_or(0);
        if num_len > 0
            && let Some(ascii_num) = parse_zh_or_ascii_percent_num(&after_ws[..num_len])
        {
            out.push_str(&ascii_num);
            out.push('%');
            let mut next_pos = start + "百分之".len() + ws_len + num_len;
            // Handle range shorthand like "百分之二十到三十" -> "20%到30%"
            let rem = &text[next_pos..];
            let rem_ws = rem.len() - rem.trim_start().len();
            let rem_after_ws = &rem[rem_ws..];
            if let Some(conn) = rem_after_ws.chars().next().filter(|c| is_range_connector_char(*c)) {
                let after_conn = &rem_after_ws[conn.len_utf8()..];
                let after_conn_ws = after_conn.len() - after_conn.trim_start().len();
                let right_src = &after_conn[after_conn_ws..];
                let r_len: usize = right_src
                    .char_indices()
                    .take_while(|(_, c)| is_zh_pct_char(*c))
                    .last()
                    .map(|(idx, c)| idx + c.len_utf8())
                    .unwrap_or(0);
                if r_len > 0
                    && !right_src[r_len..].starts_with('%')
                    && let Some(r_ascii) = parse_zh_or_ascii_percent_num(&right_src[..r_len])
                {
                    out.push(conn);
                    out.push_str(&r_ascii);
                    out.push('%');
                    next_pos += rem_ws + conn.len_utf8() + after_conn_ws + r_len;
                }
            }
            cursor = next_pos;
        } else {
            out.push_str("百分之");
            cursor = start + "百分之".len();
        }
    }
    out.push_str(&text[cursor..]);
    out
}

fn parse_single_cheng_bps(raw: &str, trailing_after_cheng: &str) -> Result<Option<i32>, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let base_opt = parse_single_zhe_token_bps(trimmed)?;
    let Some(mut bps) = base_opt else {
        return Ok(None);
    };
    if bps % 1000 == 0 {
        let next_ch = trailing_after_cheng.chars().next();
        if next_ch == Some('半') {
            bps += 500;
        } else if let Some(d) = next_ch.and_then(|c| match c {
            '一' => Some(1),
            '二' | '两' => Some(2),
            '三' => Some(3),
            '四' => Some(4),
            '五' => Some(5),
            '六' => Some(6),
            '七' => Some(7),
            '八' => Some(8),
            '九' => Some(9),
            _ => None,
        }) {
            // e.g. "六成五" = 65% = 6500 bps (only when not followed by another unit like "元"/"月")
            let after_d = &trailing_after_cheng[next_ch.unwrap().len_utf8()..];
            if !after_d.starts_with(['元', '美', '月', '天', '年', '万', '千']) {
                bps += d * 100;
            }
        }
    }
    Ok(Some(bps))
}

/// Scan Chinese `成` fractions (`官网价的八成` -> 8000 bps, `比官网便宜两成` -> 8000 bps,
/// `七成半` -> 7500 bps, `比官网贵两成` -> Surcharge 12000 bps, `七到八成` -> Range).
/// Strictly requires a preceding numeric token so ordinary words (`完成`/`成本`/`生成`) never trigger.
fn scan_chinese_cheng_tokens(text: &str) -> Vec<PercentToken> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while let Some(rel) = text[offset..].find('成') {
        let pos = offset + rel;
        offset = pos + '成'.len_utf8();
        let before = &text[..pos];
        let after = &text[offset..];

        let right_token: String = before
            .chars()
            .rev()
            .take_while(|c| is_zhe_num_char(*c) && *c != '-')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let right_trimmed = right_token.trim();
        if right_trimmed.is_empty() {
            continue;
        }
        let num_start = before.len().saturating_sub(right_token.len());
        let before_right = before[..num_start].trim_end();

        // Detect range like `七到八成`, `七成到八成`, `2-3成`
        if let Some(last_ch) = before_right.chars().next_back()
            && is_range_connector_char(last_ch)
        {
            let before_conn = before_right[..before_right.len() - last_ch.len_utf8()].trim_end();
            let left_src = before_conn.strip_suffix('成').unwrap_or(before_conn);
            let left_token: String = left_src
                .chars()
                .rev()
                .take_while(|c| is_zhe_num_char(*c) && *c != '-')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let left_trimmed = left_token.trim();
            if !left_trimmed.is_empty()
                && let (Ok(Some(l_bps)), Ok(Some(r_bps))) = (
                    parse_single_cheng_bps(left_trimmed, ""),
                    parse_single_cheng_bps(right_trimmed, after),
                )
            {
                if before_conn.ends_with('成') {
                    out.pop();
                }
                out.push(PercentToken::Range(l_bps, r_bps));
                continue;
            }
            if last_ch == '-' && left_trimmed.is_empty() {
                out.push(PercentToken::Invalid("negative_discount_invalid"));
                continue;
            }
        }

        let cheng_bps = match parse_single_cheng_bps(right_trimmed, after) {
            Ok(Some(bps)) => bps,
            Ok(None) => continue,
            Err(code) => {
                out.push(PercentToken::Invalid(code));
                continue;
            }
        };

        let local_before = subclause_before(text, num_start);
        let local_after = subclause_after(text, offset);
        let sentence_before = clause_window_before(text, num_start, 36);

        let is_upward = local_before.contains("上浮")
            || local_before.contains("加价")
            || local_before.contains("涨价")
            || local_before.contains("上调")
            || local_before.contains("高于")
            || local_before.contains("贵")
            || local_before.contains("多收")
            || local_before.contains("高");
        if is_upward {
            out.push(PercentToken::SurchargePayableBps(10000 + cheng_bps));
            continue;
        }

        let is_downward = local_before.contains("下浮")
            || local_before.contains("减免")
            || local_before.contains("优惠")
            || local_before.contains("便宜")
            || local_before.contains("降价")
            || local_before.contains("直降")
            || local_before.contains("少收")
            || local_before.contains("立减")
            || local_before.contains("让利")
            || local_before.contains("扣减")
            || local_before.contains("减去")
            || local_before.contains("减")
            || local_before.contains("省")
            || local_before.contains("低于")
            || local_before.contains("低");
        if is_downward {
            if cheng_bps > 10000 {
                out.push(PercentToken::Invalid("discount_out_of_range"));
            } else {
                out.push(PercentToken::PayableBps(10000 - cheng_bps));
            }
            continue;
        }

        if (local_before.contains("折扣") || local_after.contains("折扣")) && !local_before.contains("的") {
            out.push(PercentToken::AmbiguousDirection(cheng_bps));
            continue;
        }

        let is_direct_pay = local_before.contains("的")
            || local_before.contains("按")
            || local_before.contains("付")
            || sentence_before.contains("官方")
            || sentence_before.contains("官网")
            || sentence_before.contains("原厂")
            || sentence_before.contains("厂商")
            || sentence_before.contains("原价")
            || sentence_before.contains("公开价")
            || sentence_before.contains("报价");
        if is_direct_pay {
            if cheng_bps == 0 {
                out.push(PercentToken::Invalid("discount_out_of_range"));
            } else if cheng_bps > 10000 {
                out.push(PercentToken::SurchargePayableBps(cheng_bps));
            } else {
                out.push(PercentToken::PayableBps(cheng_bps));
            }
        } else {
            out.push(PercentToken::Unmatched(cheng_bps));
        }
    }
    out
}

fn scan_percent_tokens(raw_text: &str) -> Vec<PercentToken> {
    let normalized = normalize_spelled_chinese_percents(raw_text);
    let text = normalized.as_str();
    let mut out = Vec::new();
    let mut search = 0usize;
    while let Some(rel) = text[search..].find('%') {
        let pct_pos = search + rel;
        search = pct_pos + 1;

        let before = &text[..pct_pos];
        let num_raw: String = before
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if num_raw.is_empty() {
            continue;
        }
        let num_start = pct_pos - num_raw.len();
        let before_num = &text[..num_start];
        let trimmed_before_num = before_num.trim_end();

        // Check negative sign (not range connector!)
        let is_negative = trimmed_before_num.ends_with('-')
            && !trimmed_before_num[..trimmed_before_num.len() - 1]
                .trim_end()
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_digit() || c == '%');
        if is_negative {
            out.push(PercentToken::Invalid("negative_discount_invalid"));
            continue;
        }

        let Some(pct_bps) = parse_exact_percent_bps(&num_raw) else {
            out.push(PercentToken::Invalid("discount_out_of_range"));
            continue;
        };

        // Detect percentage ranges: `20%-30%`, `20%到30%`, `20% to 30%`, `20-30%`, `20 to 30%`, `between 20% and 30%`.
        let mut range_left_bps: Option<(i32, bool)> = None;
        let lower_before_num = trimmed_before_num.to_ascii_lowercase();
        for conn in ["到", "至", "或", "~", "～", "-", "—", "–", " to", " and"] {
            if let Some(stripped) = lower_before_num.strip_suffix(conn) {
                let orig_left = &trimmed_before_num[..stripped.len()].trim_end();
                let had_pct = orig_left.ends_with('%');
                let left_digits_src = orig_left.strip_suffix('%').unwrap_or(orig_left);
                let left_num: String = left_digits_src
                    .chars()
                    .rev()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                if !left_num.is_empty()
                    && let Some(l_bps) = parse_exact_percent_bps(&left_num)
                {
                    if conn == " and" && !orig_left.to_ascii_lowercase().contains("between") {
                        break;
                    }
                    range_left_bps = Some((l_bps, had_pct));
                    break;
                }
            }
        }
        if let Some((l_bps, had_pct)) = range_left_bps {
            if had_pct {
                // Replace the earlier token emitted for the left `%` with the unified Range!
                out.pop();
            }
            out.push(PercentToken::Range(l_bps, pct_bps));
            continue;
        }

        let local_before = subclause_before(text, num_start);
        let local_after = subclause_after(text, pct_pos + 1);
        let local_before_lower = local_before.to_ascii_lowercase();
        let local_after_lower = local_after.to_ascii_lowercase();
        let sentence_before = clause_window_before(text, num_start, 36);
        let sentence_before_lower = sentence_before.to_ascii_lowercase();

        // 0. Post-period rebate percentage (`季度末再返2%`, `2% quarterly rebate`) is captured by
        //    `detect_rebate_hint` so it is read back separately and never merged into live rate.
        let is_rebate_pct = local_before.contains("返点")
            || local_before.contains("返佣")
            || local_before.contains("返现")
            || local_before.contains("返利")
            || local_before.contains("返还")
            || local_before.contains("再返")
            || local_before.contains("另返")
            || local_before.contains("回扣")
            || local_before.contains("退返")
            || local_after.contains("返点")
            || local_after.contains("返利")
            || local_after.contains("返现")
            || local_after.contains("返还")
            || local_before_lower.contains("rebate")
            || local_before_lower.contains("cashback")
            || local_before_lower.contains("cash back")
            || local_before_lower.contains("credit back")
            || local_after_lower.contains("rebate")
            || local_after_lower.contains("cashback")
            || local_after_lower.contains("cash back")
            || local_after_lower.contains("credit back");
        if is_rebate_pct {
            continue;
        }

        // 1. Add-on / additional fee / surcharge / tax (`另收5%手续费`, `加收3%服务费`, `plus 5% fee`).
        let is_addon_fee = local_before.contains("另收")
            || local_before.contains("加收")
            || local_before.contains("额外收")
            || local_before.contains("另加")
            || local_before.contains("再收")
            || local_before.contains("另按")
            || local_before.contains("手续费")
            || local_before.contains("服务费")
            || local_before.contains("平台费")
            || local_before.contains("通道费")
            || local_before.contains("税费")
            || local_after.contains("手续费")
            || local_after.contains("服务费")
            || local_after.contains("平台费")
            || local_after.contains("通道费")
            || local_after.contains("税费")
            || local_after.contains("增值税")
            || local_before_lower.contains("plus")
            || local_before_lower.contains("additional")
            || local_before_lower.contains("extra")
            || local_before_lower.contains("handling")
            || local_after_lower.contains("fee")
            || local_after_lower.contains("service charge")
            || local_after_lower.contains("handling")
            || local_after_lower.contains("tax")
            || local_after_lower.contains("vat");

        if is_addon_fee {
            let base = if local_before.contains("折后")
                || local_after.contains("折后")
                || local_before_lower.contains("discounted")
                || local_after_lower.contains("discounted")
                || local_after_lower.contains("after discount")
            {
                AddonFeeBase::Discounted
            } else if local_before.contains("原价")
                || local_before.contains("官方")
                || local_before.contains("官网")
                || local_after.contains("原价")
                || local_after.contains("官方")
                || local_after.contains("官网")
                || local_before_lower.contains("official")
                || local_after_lower.contains("of official")
                || local_after_lower.contains("on official")
                || local_after_lower.contains("original list")
                || local_after_lower.contains("of list")
            {
                AddonFeeBase::Official
            } else {
                AddonFeeBase::Unspecified
            };
            out.push(PercentToken::AddonFee { pct_bps, base });
            continue;
        }

        // 2. Upward surcharge above official list (`上浮20%`, `加价20%`, `高于官方价20%`, `比官网贵20%`, `20% above official`).
        let is_upward_surcharge = local_before.contains("上浮")
            || local_before.contains("加价")
            || local_before.contains("涨价")
            || local_before.contains("上调")
            || local_before.contains("高于")
            || local_before.contains("比官方价高")
            || local_before.contains("比官方高")
            || local_before.contains("比官网高")
            || local_before.contains("比官网价高")
            || local_before.contains("比官网贵")
            || local_before.contains("比官方贵")
            || local_before.contains("比原价高")
            || local_before.contains("多收")
            || local_before_lower.contains("markup")
            || local_before_lower.contains("mark up")
            || local_before_lower.contains("surcharge")
            || local_after_lower.contains("above official")
            || local_after_lower.contains("above list")
            || local_after_lower.contains("higher than")
            || local_after_lower.contains("more than")
            || local_after_lower.contains("markup")
            || local_after_lower.contains("surcharge");

        if is_upward_surcharge {
            out.push(PercentToken::SurchargePayableBps(10000 + pct_bps));
            continue;
        }

        // 3. Downward reduction / off (`下浮20%`, `减免20%`, `优惠20%`, `比官网便宜20%`, `20% off`).
        let is_downward_off = local_before.contains("下浮")
            || local_before.contains("减免")
            || local_before.contains("优惠")
            || local_before.contains("便宜")
            || local_before.contains("降价")
            || local_before.contains("直降")
            || local_before.contains("少收")
            || local_before.contains("立减")
            || local_before.contains("让利")
            || local_before.contains("扣减")
            || local_before.contains("减去")
            || local_before.contains("低于")
            || local_before.contains("比官方价低")
            || local_before.contains("比官方低")
            || local_before.contains("比官网价低")
            || local_before.contains("比官网低")
            || local_before.contains("比原价低")
            || local_after_lower.trim_start().starts_with("off")
            || local_after_lower.contains("off official")
            || local_after_lower.contains("off list")
            || local_after_lower.contains("below official")
            || local_after_lower.contains("below list")
            || local_after_lower.contains("cheaper than")
            || local_after_lower.contains("less than")
            || local_after_lower.contains("discount")
            || local_before_lower.contains("discount of");

        if is_downward_off {
            if pct_bps > 10000 {
                out.push(PercentToken::Invalid("discount_out_of_range"));
            } else {
                out.push(PercentToken::PayableBps(10000 - pct_bps));
            }
            continue;
        }

        // 4. Ambiguous bare `"折扣20%"` / `"20%折扣"` (no `下浮`/`减免`/`的` direction cue).
        if (local_before.contains("折扣") || local_after.contains("折扣"))
            && !local_before.contains("的")
        {
            out.push(PercentToken::AmbiguousDirection(pct_bps));
            continue;
        }

        // 5. Direct pay-rate (`官方价的20%`, `官网报价的 80%`, `原价的20%`, `20% of official`, `pay 20%`).
        let is_direct_pay_rate = local_before.contains("官方价的")
            || local_before.contains("官方原价的")
            || local_before.contains("官方价格的")
            || local_before.contains("官方报价的")
            || local_before.contains("官方的")
            || local_before.contains("官网价的")
            || local_before.contains("官网报价的")
            || local_before.contains("官网原价的")
            || local_before.contains("官网价格的")
            || local_before.contains("官网的")
            || local_before.contains("原厂价的")
            || local_before.contains("原厂报价的")
            || local_before.contains("原厂价格的")
            || local_before.contains("原厂的")
            || local_before.contains("厂商原价的")
            || local_before.contains("厂商价的")
            || local_before.contains("公开价的")
            || local_before.contains("原价的")
            || local_before.contains("结算比例")
            || local_after_lower.contains("of official")
            || local_after_lower.contains("of list")
            || local_after_lower.contains("of published")
            || local_after_lower.contains("of manufacturer")
            || local_after_lower.contains("of origin")
            || local_before_lower.contains("pay ")
            || local_before_lower.contains("paying ")
            || sentence_before.contains("官方")
            || sentence_before.contains("官网")
            || sentence_before.contains("原厂")
            || sentence_before.contains("厂商")
            || sentence_before.contains("原价")
            || sentence_before.contains("公开价")
            || sentence_before.contains("挂牌价")
            || sentence_before.contains("目录价")
            || sentence_before_lower.contains("official")
            || sentence_before_lower.contains("manufacturer")
            || sentence_before_lower.contains("list price")
            || sentence_before_lower.contains("published price");

        if is_direct_pay_rate {
            if pct_bps == 0 {
                out.push(PercentToken::Invalid("discount_out_of_range"));
            } else if pct_bps > 10000 {
                out.push(PercentToken::SurchargePayableBps(pct_bps));
            } else {
                out.push(PercentToken::PayableBps(pct_bps));
            }
            continue;
        }

        out.push(PercentToken::Unmatched(pct_bps));
    }
    out
}

/// Split a contract text into semantic clauses along punctuation without breaking decimals (`6.5`).
fn split_semantic_clauses(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0usize;
    for (idx, ch) in text.char_indices() {
        let is_sep = matches!(ch, '，' | ',' | '。' | '；' | ';' | '\n' | '、')
            || (ch == '.' && {
                let prev_digit = idx > 0 && bytes[idx - 1].is_ascii_digit();
                let next_digit = bytes.get(idx + 1).is_some_and(u8::is_ascii_digit);
                !(prev_digit && next_digit)
            });
        if is_sep {
            let seg = text[start..idx].trim();
            if !seg.is_empty() {
                parts.push(seg);
            }
            start = idx + ch.len_utf8();
        }
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn segment_first_payable_bps(seg: &str) -> Option<i32> {
    for m in scan_chinese_zhe_tokens(seg) {
        if let ZheMatch::Single(bps) = m {
            return Some(bps);
        }
    }
    for t in scan_percent_tokens(seg)
        .into_iter()
        .chain(scan_chinese_cheng_tokens(seg))
    {
        if let PercentToken::PayableBps(bps) | PercentToken::SurchargePayableBps(bps) = t {
            return Some(bps);
        }
    }
    None
}

fn segment_has_past_anchor(seg: &str, seg_lower: &str) -> Option<(&'static str, &'static str)> {
    const PAST_MARKERS: &[(&str, &str, &str)] = &[
        ("上个月", "上个月", "last month"),
        ("上月", "上个月", "last month"),
        ("上个季度", "上个季度", "last quarter"),
        ("上季度", "上季度", "last quarter"),
        ("上季", "上季度", "last quarter"),
        ("去年", "去年", "last year"),
        ("前年", "前年", "the prior year"),
        ("老合同", "旧合同", "the prior contract"),
        ("旧合同", "旧合同", "the prior contract"),
        ("以前", "以前", "previously"),
        ("此前", "此前", "previously"),
        ("之前", "之前", "previously"),
        ("原先", "原先", "previously"),
        ("原本", "原本", "previously"),
        ("原来是", "原来", "previously"),
        ("曾经", "曾经", "previously"),
        ("早先", "早先", "previously"),
        ("先前", "先前", "previously"),
        ("过去", "过去", "in the past"),
        ("last month", "上个月", "last month"),
        ("previous month", "上个月", "the previous month"),
        ("prior month", "上个月", "the prior month"),
        ("last quarter", "上季度", "last quarter"),
        ("previous quarter", "上季度", "the previous quarter"),
        ("last year", "去年", "last year"),
        ("previously", "此前", "previously"),
        ("formerly", "此前", "formerly"),
        ("used to", "以前", "previously"),
        ("in the past", "过去", "in the past"),
        ("old contract", "旧合同", "the old contract"),
        ("prior contract", "旧合同", "the prior contract"),
        (" was ", "此前", "previously"),
        (" were ", "此前", "previously"),
    ];
    for (needle, zh, en) in PAST_MARKERS {
        if seg.contains(needle) || seg_lower.contains(needle) {
            return Some((zh, en));
        }
    }
    if seg_lower.starts_with("was ") || seg_lower.starts_with("were ") {
        return Some(("此前", "previously"));
    }
    None
}

fn segment_has_current_or_future_anchor(seg: &str, seg_lower: &str) -> bool {
    const CURRENT_FUTURE_MARKERS: &[&str] = &[
        "现在", "目前", "当前", "如今", "本月", "这个月", "今月", "本季度", "今年",
        "今天", "即日起", "下个月", "下月", "次月", "下季度", "明年", "新合同",
        "以后", "之后", "往后", "接下来",
        "now", "currently", "at present", "this month", "current month", "today",
        "effective", "next month", "from now", "going forward", "new contract", "starting",
    ];
    CURRENT_FUTURE_MARKERS
        .iter()
        .any(|m| seg.contains(m) || seg_lower.contains(m))
}

fn segment_has_uncertainty_cue(seg: &str, seg_lower: &str) -> bool {
    const UNCERTAINTY_MARKERS: &[&str] = &[
        "不知道", "不清楚", "不确定", "未确定", "没确定", "还没确定", "尚未确定",
        "还没定", "未定", "待定", "待确认", "未知", "不明", "不明确",
        "没拿到", "还没拿到", "没收到", "暂无报价", "暂无价格", "没报价", "还没报价",
        "没有报价", "没有价格", "还没价格", "待报价", "未报价", "还没谈好",
        "不太清楚", "说不准", "拿不准",
        "don't know", "do not know", "not sure", "unsure", "unknown", "uncertain",
        "unclear", "tbd", "to be confirmed", "unconfirmed", "not confirmed",
        "haven't received", "no price yet", "no quote", "waiting for quote", "pending quote", "don't have",
    ];
    UNCERTAINTY_MARKERS
        .iter()
        .any(|m| seg.contains(m) || seg_lower.contains(m))
}

fn segment_has_estimate_or_unconfirmed_cue(seg: &str, seg_lower: &str) -> bool {
    const ESTIMATE_MARKERS: &[&str] = &[
        "估算", "暂估", "预估", "估计", "暂按", "先按", "暂时按", "大约", "大概", "大致",
        "约按", "左右", "以账单为准", "以实际账单为准", "以发票为准", "以结算单为准",
        "以最终账单为准", "以月结账单为准", "待账单", "未确认", "尚未确认", "未正式确认",
        "未签约", "尚未签约", "未盖章", "口头", "据说", "听说", "可能", "也许", "或许",
        "预计", "预期", "假设", "假定", "暂定", "试算", "测算", "仅供参考", "参考价",
        "estimate", "estimated", "approx", "approximately", "roughly", "tentative",
        "tentatively", "provisional", "provisionally", "unconfirmed", "not confirmed",
        "subject to invoice", "subject to billing", "subject to final bill", "per invoice",
        "assuming", "assume", "suppose", "supposedly", "maybe", "probably", "possibly",
        "might be", "expected to be", "verbal", "informal", "for reference only", "placeholder",
    ];
    ESTIMATE_MARKERS
        .iter()
        .any(|m| seg.contains(m) || seg_lower.contains(m))
}

fn segment_has_rate_negation_cue(seg: &str, seg_lower: &str) -> bool {
    // Do NOT confuse zero-fee (`不收费`/`no charge`), exclusions (`不含`), minimum thresholds (`不足`),
    // or list-price statements (`不打折`) with rate negations.
    let safe_non_negation = seg.contains("不收取费用")
        || seg.contains("不收费")
        || seg.contains("不计费")
        || seg.contains("无上游费用")
        || seg.contains("不打折")
        || seg_lower.contains("does not charge")
        || seg_lower.contains("no charge");
    if safe_non_negation {
        return false;
    }
    const NEGATION_MARKERS: &[&str] = &[
        "不是", "并非", "不再", "不按", "不适用", "没有打", "没打", "没有优惠",
        "已经取消", "已取消", "取消了", "取消折扣", "取消优惠", "取消打折", "取消",
        "已作废", "作废", "废止", "撤销", "已失效", "失效了", "失效",
        "已到期", "到期了", "已过期", "过期了", "暂停打折", "停止打折", "已停止",
        "停止按", "不再享受", "不再享有", "不再执行", "不再有效", "不再生效", "无此优惠",
        "isn't", "aren't", "no longer", "never ", "do not apply", "does not apply",
        "doesn't apply", "cancelled", "canceled", "revoked", "withdrawn", "expired",
        "discontinued", "terminated", "void", "suspended", "not applicable", "no discount",
    ];
    if NEGATION_MARKERS
        .iter()
        .any(|m| seg.contains(m) || seg_lower.contains(m))
    {
        return true;
    }
    // Check English "not " avoiding "not included" / "not charging"
    if (seg_lower.contains(" not ") || seg_lower.starts_with("not "))
        && !seg_lower.contains("not included")
        && !seg_lower.contains("not charging")
    {
        return true;
    }
    false
}

/// Detect explicit per-dimension ratio/list-price statements across clauses (AN1 .106 / 289),
/// e.g. `"输入八折，输出按官方价收取"`, `"input 20% off, output list price"`, `"缓存五折，输入八折，输出原价"`.
fn detect_dimension_rates(text: &str, has_fixed_rates: bool) -> Vec<DimensionRateReadback> {
    if has_fixed_rates {
        return Vec::new();
    }
    let lower_all = text.to_ascii_lowercase();
    let mentions_any_dim = text.contains("输入")
        || text.contains("输出")
        || text.contains("缓存")
        || text.contains("推理")
        || text.contains("图片")
        || text.contains("图像")
        || text.contains("生图")
        || text.contains("音频")
        || text.contains("语音")
        || text.contains("视频")
        || text.contains("向量")
        || text.contains("嵌入")
        || lower_all.contains("input")
        || lower_all.contains("output")
        || lower_all.contains("prompt")
        || lower_all.contains("completion")
        || lower_all.contains("cached")
        || lower_all.contains("reasoning")
        || lower_all.contains("image")
        || lower_all.contains("audio")
        || lower_all.contains("video")
        || lower_all.contains("embedding");
    if !mentions_any_dim {
        return Vec::new();
    }

    let mut out: Vec<DimensionRateReadback> = Vec::new();
    let mut push_dim = |dim: &'static str, item: DimensionRateReadback| {
        if !out.iter().any(|existing| existing.dimension == dim) {
            out.push(item);
        }
    };

    // Split both on punctuation AND before a subsequent dimension label in comma-less phrases
    // such as `"输入八折输出原价"` or `"input 20% off output list price"` (unless explicitly joined
    // by a shared-rate conjunction like `"输入和输出均八折"` / `"both input and output 80%"`).
    let mut dim_segments: Vec<&str> = Vec::new();
    for seg in split_semantic_clauses(text) {
        let seg_lower = seg.to_ascii_lowercase();
        let shared_conj = seg.contains("和输出")
            || seg.contains("与输出")
            || seg.contains("及输出")
            || seg.contains("输入输出")
            || seg.contains("和输入")
            || seg.contains("与输入")
            || seg_lower.contains("and output")
            || seg_lower.contains("and input")
            || seg_lower.contains("both input");
        if !shared_conj {
            let split_at = if let Some(in_pos) = seg.find("输入")
                && let Some(out_pos) = seg.find("输出")
            {
                let second = in_pos.max(out_pos);
                (second > 0).then_some(second)
            } else if let Some(in_pos) = seg_lower.find("input")
                && let Some(out_pos) = seg_lower.find("output")
            {
                let second = in_pos.max(out_pos);
                (second > 0).then_some(second)
            } else {
                None
            };
            if let Some(pos) = split_at {
                let left = seg[..pos].trim();
                let right = seg[pos..].trim();
                if !left.is_empty() && !right.is_empty() {
                    dim_segments.push(left);
                    dim_segments.push(right);
                    continue;
                }
            }
        }
        dim_segments.push(seg);
    }

    let mut unlabeled_base_bps: Option<i32> = None;
    for seg in dim_segments {
        let seg_lower = seg.to_ascii_lowercase();
        let has_cached = seg.contains("缓存输入")
            || seg.contains("缓存读取")
            || seg.contains("缓存")
            || seg_lower.contains("cached input")
            || seg_lower.contains("cache read")
            || seg_lower.contains("cached");
        let has_reasoning = seg.contains("推理输出")
            || seg.contains("思考输出")
            || seg_lower.contains("reasoning output")
            || seg_lower.contains("reasoning");
        let has_input = (seg.contains("输入") && !seg.contains("缓存输入"))
            || (seg_lower.contains("input") && !seg_lower.contains("cached input"))
            || seg_lower.contains("prompt");
        let has_output = (seg.contains("输出") && !seg.contains("推理输出") && !seg.contains("思考输出"))
            || (seg_lower.contains("output") && !seg_lower.contains("reasoning output"))
            || seg_lower.contains("completion");
        let has_image = seg.contains("图片")
            || seg.contains("图像")
            || seg.contains("生图")
            || seg.contains("画图")
            || seg_lower.contains("image");
        let has_audio = seg.contains("音频") || seg.contains("语音") || seg_lower.contains("audio");
        let has_video = seg.contains("视频") || seg_lower.contains("video");
        let has_embedding = seg.contains("向量") || seg.contains("嵌入") || seg_lower.contains("embedding");
        let has_text_modality = (seg.contains("文本") || seg.contains("文字") || seg_lower.contains("text"))
            && !has_input
            && !has_output;

        let mut dims: Vec<&'static str> = Vec::new();
        if has_input {
            dims.push("input");
        }
        if has_output {
            dims.push("output");
        }
        if has_cached {
            dims.push("cached_input");
        }
        if has_reasoning {
            dims.push("reasoning_output");
        }
        if has_text_modality {
            dims.push("text");
        }
        if has_image {
            dims.push("image");
        }
        if has_audio {
            dims.push("audio");
        }
        if has_video {
            dims.push("video");
        }
        if has_embedding {
            dims.push("embedding");
        }
        let ratio_bps = segment_first_payable_bps(seg);
        if dims.is_empty() {
            if let Some(bps) = ratio_bps {
                unlabeled_base_bps = Some(bps);
            }
            continue;
        }
        let is_free = seg.contains("免费")
            || seg.contains("不计费")
            || seg.contains("不收费")
            || seg.contains("零费用")
            || seg_lower.contains("free")
            || seg_lower.contains("no charge");
        let is_list = ratio_bps.is_none()
            && !is_free
            && (seg.contains("官方价")
                || seg.contains("官方原价")
                || seg.contains("官网价")
                || seg.contains("官网原价")
                || seg.contains("官方价格")
                || seg.contains("官网价格")
                || seg.contains("官网报价")
                || seg.contains("官方报价")
                || seg.contains("原价")
                || seg.contains("公开价")
                || seg.contains("挂牌价")
                || seg.contains("全价")
                || seg.contains("不打折")
                || seg.contains("无折扣")
                || seg.contains("按官方")
                || seg.contains("按官网")
                || seg_lower.contains("list price")
                || seg_lower.contains("official price")
                || seg_lower.contains("official list")
                || seg_lower.contains("full price")
                || seg_lower.contains("standard rate")
                || seg_lower.contains("unchanged"));

        for dim in dims {
            if let Some(bps) = ratio_bps {
                push_dim(
                    dim,
                    DimensionRateReadback {
                        dimension: dim,
                        payable_bps: Some(bps),
                        payable_percent: Some(format_bps_percent(bps)),
                        zhe_label_zh: format_bps_zhe_zh(bps),
                        is_official_list: bps == 10000,
                        is_free: false,
                    },
                );
            } else if is_list {
                push_dim(
                    dim,
                    DimensionRateReadback {
                        dimension: dim,
                        payable_bps: Some(10000),
                        payable_percent: Some("100".to_owned()),
                        zhe_label_zh: None,
                        is_official_list: true,
                        is_free: false,
                    },
                );
            } else if is_free {
                push_dim(
                    dim,
                    DimensionRateReadback {
                        dimension: dim,
                        payable_bps: Some(0),
                        payable_percent: Some("0".to_owned()),
                        zhe_label_zh: None,
                        is_official_list: false,
                        is_free: true,
                    },
                );
            }
        }
    }
    // AR1 .118 (318): If a non-text modality exception (e.g. "图片按原价") is paired with an
    // unlabeled base rate (e.g. "按官方价打八折，图片按原价"), preserve the text base rate
    // alongside the modality exception so BOTH dimensions appear clearly in readback & draft!
    let has_media_modality = out
        .iter()
        .any(|d| matches!(d.dimension, "image" | "audio" | "video" | "embedding"));
    if has_media_modality
        && !out.iter().any(|d| d.dimension == "text")
        && let Some(bps) = unlabeled_base_bps
    {
        out.insert(
            0,
            DimensionRateReadback {
                dimension: "text",
                payable_bps: Some(bps),
                payable_percent: Some(format_bps_percent(bps)),
                zhe_label_zh: format_bps_zhe_zh(bps),
                is_official_list: bps == 10000,
                is_free: false,
            },
        );
    }
    out
}

/// Parse a Chinese/ASCII percentage-point count (`两个点` -> 200, `2个点` -> 200, `半个点` -> 50,
/// `2.5%` -> 250, `百分之三` -> 300) inside a rebate segment (AN1 290).
fn extract_rebate_rate_bps(seg: &str) -> Option<i32> {
    let normalized = normalize_spelled_chinese_percents(seg);
    let s = normalized.as_str();
    if let Some(pct_pos) = s.find('%') {
        let num_raw: String = s[..pct_pos]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if let Some(bps) = parse_exact_percent_bps(&num_raw)
            && bps > 0
        {
            return Some(bps);
        }
    }
    // Check `半个点` / `半点` -> 0.5% = 50 bps
    if s.contains("半个点") || s.contains("半点") {
        return Some(50);
    }
    // Check `<num>个点` or `<num>点` (`两个点`, `2个点`, `2.5个点`, `三个点`, `两点`)
    for suffix in ["个点", "点"] {
        let mut search = 0usize;
        while let Some(rel) = s[search..].find(suffix) {
            let pos = search + rel;
            search = pos + suffix.len();
            // Skip decimal point inside `2.5` or `两点五` where `点` is followed by a digit/Chinese digit
            if suffix == "点"
                && s[pos + suffix.len()..]
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit() || matches!(c, '零' | '一' | '二' | '两' | '三' | '四' | '五' | '六' | '七' | '八' | '九'))
            {
                continue;
            }
            let num_raw: String = s[..pos]
                .chars()
                .rev()
                .take_while(|c| {
                    c.is_ascii_digit()
                        || *c == '.'
                        || matches!(
                            c,
                            '零' | '一' | '二' | '两' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十' | '点'
                        )
                })
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let normalized_num = num_raw.replace('两', "二");
            if let Some(ascii_num) = parse_zh_or_ascii_percent_num(&normalized_num)
                && let Some(bps) = parse_exact_percent_bps(&ascii_num)
                && bps > 0
                && bps <= 10000
            {
                return Some(bps);
            }
        }
    }
    // Check English `<num> points` / `<num> percentage points`
    let lower = s.to_ascii_lowercase();
    for suffix in ["percentage points", "percentage point", "points", "point"] {
        if let Some(pos) = lower.find(suffix) {
            let before = lower[..pos].trim_end();
            let num_raw: String = before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            if let Some(bps) = parse_exact_percent_bps(&num_raw)
                && bps > 0
            {
                return Some(bps);
            }
        }
    }
    None
}

/// Detect post-period rebate / cashback / credit-back clauses across ZH and EN (AN1 290).
fn detect_rebate_hint(text: &str) -> Option<RebateHint> {
    // Split both on punctuation AND before a subsequent dimension label in comma-less phrases
    // such as `"输入八折输出原价"` or `"input 20% off output list price"` (unless explicitly joined
    // by a shared-rate conjunction like `"输入和输出均八折"` / `"both input and output 80%"`).
    let mut dim_segments: Vec<&str> = Vec::new();
    for seg in split_semantic_clauses(text) {
        let seg_lower = seg.to_ascii_lowercase();
        let shared_conj = seg.contains("和输出")
            || seg.contains("与输出")
            || seg.contains("及输出")
            || seg.contains("输入输出")
            || seg.contains("和输入")
            || seg.contains("与输入")
            || seg_lower.contains("and output")
            || seg_lower.contains("and input")
            || seg_lower.contains("both input");
        if !shared_conj {
            let split_at = if let Some(in_pos) = seg.find("输入")
                && let Some(out_pos) = seg.find("输出")
            {
                let second = in_pos.max(out_pos);
                (second > 0).then_some(second)
            } else if let Some(in_pos) = seg_lower.find("input")
                && let Some(out_pos) = seg_lower.find("output")
            {
                let second = in_pos.max(out_pos);
                (second > 0).then_some(second)
            } else {
                None
            };
            if let Some(pos) = split_at {
                let left = seg[..pos].trim();
                let right = seg[pos..].trim();
                if !left.is_empty() && !right.is_empty() {
                    dim_segments.push(left);
                    dim_segments.push(right);
                    continue;
                }
            }
        }
        dim_segments.push(seg);
    }

    for seg in dim_segments {
        let seg_lower = seg.to_ascii_lowercase();
        let has_explicit_rebate = seg.contains("返点")
            || seg.contains("返佣")
            || seg.contains("返现")
            || seg.contains("返利")
            || seg.contains("返还")
            || seg.contains("再返")
            || seg.contains("另返")
            || seg.contains("回扣")
            || seg.contains("退返")
            || seg.contains("事后返")
            || seg.contains("后返")
            || seg_lower.contains("rebate")
            || seg_lower.contains("cashback")
            || seg_lower.contains("cash back")
            || seg_lower.contains("credit back")
            || seg_lower.contains("retroactive credit")
            || seg_lower.contains("post-period credit")
            || (seg.contains('返')
                && (seg.contains('点')
                    || seg.contains('%')
                    || seg.contains("百分之")
                    || seg.contains('季')
                    || seg.contains('月')
                    || seg.contains('年')
                    || seg.contains('满')));
        if !has_explicit_rebate {
            continue;
        }
        let period = if seg.contains("季度")
            || seg.contains("季末")
            || seg.contains("每季")
            || seg.contains("按季")
            || seg_lower.contains("quarter")
        {
            "quarterly"
        } else if seg.contains("月底")
            || seg.contains("月末")
            || seg.contains("次月")
            || seg.contains("每月")
            || seg.contains("按月")
            || seg_lower.contains("month")
        {
            "monthly"
        } else if seg.contains("年底")
            || seg.contains("年末")
            || seg.contains("每年")
            || seg.contains("按年")
            || seg.contains("年度")
            || seg_lower.contains("year")
            || seg_lower.contains("annual")
        {
            "annual"
        } else {
            "post_period"
        };
        let basis = if seg.contains("折后")
            || seg.contains("实付")
            || seg.contains("净消费")
            || seg.contains("实际支出")
            || seg.contains("实际消费")
            || seg_lower.contains("after discount")
            || seg_lower.contains("discounted")
            || seg_lower.contains("net spend")
            || seg_lower.contains("actual spend")
        {
            "discounted_net"
        } else if seg.contains("原价")
            || seg.contains("官方价")
            || seg.contains("官网价")
            || seg.contains("挂牌价")
            || seg.contains("目录价")
            || seg_lower.contains("list price")
            || seg_lower.contains("official price")
            || seg_lower.contains("gross")
        {
            "official_list"
        } else {
            "unspecified"
        };
        let rate_bps = extract_rebate_rate_bps(seg);
        return Some(RebateHint {
            rate_bps,
            rate_percent: rate_bps.map(format_bps_percent),
            period,
            basis,
        });
    }
    None
}

/// Pure-local deterministic parser for natural-language or clause-based procurement
/// statements (EN + zh-CN). Never calls external parsers, never guesses unstated terms,
/// never silently collapses ranges/add-ons/multi-period/per-dimension/negative clauses,
/// and never coerces surcharges into smaller discounts (AB1 .89 / I1 .45 / P1 .64 / AN1 .105–.106).
pub(crate) fn parse_procurement_clause(clause_text: &str) -> ParsedClause {
    let mut parsed = ParsedClause::default();
    let trimmed = clause_text.trim();
    if trimmed.is_empty() {
        return parsed;
    }
    let lower = trimmed.to_ascii_lowercase();

    // 1. Detect explicit currency.
    if lower.contains("usd")
        || trimmed.contains('$')
        || trimmed.contains("美元")
        || trimmed.contains("美金")
    {
        parsed.currency = Some("USD".to_owned());
    } else if lower.contains("cny")
        || lower.contains("rmb")
        || trimmed.contains('¥')
        || trimmed.contains('￥')
        || trimmed.contains("人民币")
        || trimmed.contains("元")
    {
        parsed.currency = Some("CNY".to_owned());
    } else if lower.contains("eur") || trimmed.contains('€') {
        parsed.currency = Some("EUR".to_owned());
    }

    // 2. Detect explicit pricing mode ONLY when stated (never silently assume `floating`).
    if lower.contains("fixed edition")
        || lower.contains("pinned")
        || trimmed.contains("固定版本")
        || trimmed.contains("锁定价格")
        || trimmed.contains("固定价")
    {
        parsed.pricing_mode = Some("fixed".to_owned());
    } else if lower.contains("floating")
        || lower.contains("follows official")
        || trimmed.contains("随官方")
        || trimmed.contains("浮动")
    {
        parsed.pricing_mode = Some("floating".to_owned());
    }

    // 3. Detect explicit modality/contract scope (never replace "标准文本" with all discovered models).
    if trimmed.contains("标准文本")
        || lower.contains("standard text")
        || (trimmed.contains("文本") && !trimmed.contains("图像") && !trimmed.contains("视频"))
    {
        parsed.scope_kind = Some("standard_text".to_owned());
    }

    // 4. Detect negative / exclusion mentions (record explicitly so they are never silently dropped).
    for marker in ["不含", "不包含", "除外", "excluding", "except"] {
        if let Some(pos) = lower.find(marker) {
            let excerpt = trimmed[pos..].chars().take(60).collect::<String>();
            parsed.exclude_clauses.push(excerpt);
        }
    }

    // 5. Reject/flag customer retail-selling statements inside procurement clauses (keep boundaries distinct).
    if trimmed.contains("客户售价")
        || trimmed.contains("对外售价")
        || trimmed.contains("零售价")
        || lower.contains("customer price")
        || lower.contains("retail price")
    {
        parsed.clause_issues.push(ClauseIssue {
            code: "retail_mixed_with_procurement",
            message_en: "Customer selling prices are managed separately from provider procurement terms.".to_owned(),
            message_zh: "客户售价与供应商采购条款分开管理，请仅描述本账户的采购约定。".to_owned(),
        });
    }

    // 6. Check net quote vs secondary discount contradiction (I1: never discount a net quote twice).
    let mentions_net = trimmed.contains("净价")
        || trimmed.contains("净报价")
        || trimmed.contains("含折扣净价")
        || lower.contains("net quote")
        || lower.contains("net rate");

    // 7. Detect rebates / volume tiers / spend thresholds (AB1 241–242 / AN1 290: never silently drop!).
    parsed.rebate_hint = detect_rebate_hint(trimmed);
    if let Some(ref rebate) = parsed.rebate_hint {
        if rebate.basis == "unspecified" {
            parsed.clause_issues.push(ClauseIssue {
                code: "rebate_basis_unspecified",
                message_en: "Is the rebate calculated on the official list price or the discounted spend? You can paste the relevant clause.".to_owned(),
                message_zh: "返还金额按原价还是折后价计算？可以直接粘贴相关条款。".to_owned(),
            });
        } else {
            parsed.clause_issues.push(ClauseIssue {
                code: "post_period_rebate_requires_evidence",
                message_en: "A later rebate is tracked separately from per-request billing and recognized only with settlement evidence. Saving as a draft preserves the current agreement unchanged.".to_owned(),
                message_zh: "事后返还不直接抵扣单次请求费用，需在周期结束后凭账单核销。保存草稿后，现行约定不变。".to_owned(),
            });
        }
    } else if trimmed.contains("阶梯")
        || trimmed.contains("满减")
        || trimmed.contains("消费满")
        || trimmed.contains("月消费")
        || lower.contains("tiered")
        || lower.contains("volume tier")
    {
        parsed.clause_issues.push(ClauseIssue {
            code: "rebate_or_tier_requires_clarification",
            message_en: "Rebates or tiered discounts cannot be collapsed into one flat percentage automatically. Clarify the exact applicable rate or paste the original clause for review.".to_owned(),
            message_zh: "返点或阶梯条款不能自动折算为单一比例，请说明当前适用的明确费率或保留原文供核对。".to_owned(),
        });
    }

    // 7a. AN1 .105 (287–288): Whole-clause temporal & epistemic guard BEFORE activating any rate!
    //     Historical observations ("上个月是八折，现在不知道"), estimates ("暂按八折估算，以账单为准"),
    //     unconfirmed quotes, assumptions, and negations NEVER activate or truncate existing agreements.
    {
        let segments = split_semantic_clauses(trimmed);
        let mut past_seg_info: Option<(&'static str, &'static str, Option<i32>)> = None;
        let mut has_any_uncertainty = false;
        let mut has_current_or_future_binding_rate = false;
        let mut has_estimate_or_unconfirmed = false;
        let mut has_rate_negation = false;
        let mut non_past_rate_found = false;

        for seg in &segments {
            let seg_lower = seg.to_ascii_lowercase();
            let past_anchor = segment_has_past_anchor(seg, &seg_lower);
            let curr_future_anchor = segment_has_current_or_future_anchor(seg, &seg_lower);
            let uncertain = segment_has_uncertainty_cue(seg, &seg_lower);
            let estimate = segment_has_estimate_or_unconfirmed_cue(seg, &seg_lower);
            let negated = segment_has_rate_negation_cue(seg, &seg_lower);
            let seg_bps = segment_first_payable_bps(seg);

            if uncertain {
                has_any_uncertainty = true;
            }
            if estimate {
                has_estimate_or_unconfirmed = true;
            }
            if let Some((zh, en)) = past_anchor
                && !curr_future_anchor
            {
                if past_seg_info.is_none() || seg_bps.is_some() {
                    past_seg_info = Some((zh, en, seg_bps));
                }
                continue;
            }
            if negated {
                has_rate_negation = true;
            }
            if seg_bps.is_some() && !uncertain && !estimate && !negated {
                non_past_rate_found = true;
                if curr_future_anchor {
                    has_current_or_future_binding_rate = true;
                }
            }
        }

        if let Some((period_zh, period_en, hist_bps)) = past_seg_info
            && !has_current_or_future_binding_rate
            && !non_past_rate_found
        {
            parsed.historical_rate_bps = hist_bps;
            parsed.historical_period_zh = Some(period_zh.to_owned());
            parsed.historical_period_en = Some(period_en.to_owned());
            if has_any_uncertainty {
                // AN1 287: Historical observation with current uncertainty gives NO authority to
                // apply a new rate or truncate current/expired agreements. Acknowledge calmly and allow Close.
                parsed.unknown_cost_acknowledged = true;
                parsed.non_binding_kind = Some("historical_current_unknown");
                return parsed;
            }
            // Past-only statement without any current/future terms (e.g. "上个月是八折").
            parsed.non_binding_kind = Some("historical_only");
            let zh_rate = hist_bps
                .and_then(format_bps_zhe_zh)
                .or_else(|| hist_bps.map(|b| format!("{}%", format_bps_percent(b))));
            let zh_msg = match zh_rate {
                Some(r) => format!("{r}是{period_zh}的价格，不会改变当前生效的约定。"),
                None => format!("这是{period_zh}的历史价格记录，不会改变当前生效的约定。"),
            };
            let en_msg = match hist_bps {
                Some(b) => format!(
                    "{}% was {}'s rate and does not authorize changing the current agreement.",
                    format_bps_percent(b),
                    period_en
                ),
                None => format!(
                    "This describes {period_en}'s historical pricing and does not authorize changing the current agreement."
                ),
            };
            parsed.clause_issues.push(ClauseIssue {
                code: "historical_observation_not_current",
                message_en: en_msg,
                message_zh: zh_msg,
            });
        } else if has_estimate_or_unconfirmed {
            // AN1 288: Estimates, provisional quotes, assumptions, or subject-to-invoice notes
            // cannot become active terms; optionally save as draft without changing billing.
            parsed.non_binding_kind = Some("estimate_or_unconfirmed");
            let est_bps = segment_first_payable_bps(trimmed);
            parsed.payable_bps_preview = est_bps;
            let zh_rate = est_bps
                .and_then(format_bps_zhe_zh)
                .or_else(|| est_bps.map(|b| format!("官方价 {}%", format_bps_percent(b))));
            let zh_msg = match zh_rate {
                Some(r) => format!("{r}只是估算。保存草稿不会改变结算金额。"),
                None => "暂估或未确认的报价不能直接生效。保存草稿不会改变结算金额。".to_owned(),
            };
            let en_msg = match est_bps {
                Some(b) => format!(
                    "{}% of official list is only an estimate. Saving a draft will not change billed amounts.",
                    format_bps_percent(b)
                ),
                None => "Estimates or unconfirmed quotes cannot become active terms. Saving a draft will not change billed amounts.".to_owned(),
            };
            parsed.clause_issues.push(ClauseIssue {
                code: "non_binding_estimate_or_unconfirmed",
                message_en: en_msg,
                message_zh: zh_msg,
            });
        } else if has_rate_negation && !has_current_or_future_binding_rate {
            // AN1 288 & AR1 .116 (316): Negated, revoked, or cancelled rates ("八折已经取消",
            // "不是八折", "不再打八折", "20% off expired") MUST NEVER create or preview an active discount!
            parsed.non_binding_kind = Some("negated_terms");
            parsed.payable_bps_preview = None;
            parsed.clause_issues.push(ClauseIssue {
                code: "negated_procurement_terms",
                message_en: "This statement revokes or negates a discount and does not create a new rate. Existing active and scheduled agreements remain unchanged.".to_owned(),
                message_zh: "该表述用于说明折扣取消或失效，不会创建新的折扣约定；现行及已排期约定保持不变。".to_owned(),
            });
            return parsed;
        } else if has_any_uncertainty && segment_first_payable_bps(trimmed).is_some() && !has_current_or_future_binding_rate {
            // Uncertainty paired with an unconfirmed rate ("不确定是不是八折", "not sure if it's 80%").
            parsed.non_binding_kind = Some("estimate_or_unconfirmed");
            parsed.payable_bps_preview = segment_first_payable_bps(trimmed);
            parsed.clause_issues.push(ClauseIssue {
                code: "non_binding_estimate_or_unconfirmed",
                message_en: "Unconfirmed terms cannot become active automatically. Saving a draft will not change billed amounts.".to_owned(),
                message_zh: "尚未确认的报价不能直接生效。保存草稿不会改变结算金额。".to_owned(),
            });
        }
    }

    // 7b. Detect explicit/relative start, end, bounded month ranges ("2027年1月至3月"), and
    //     relative durations ("限前三个月") grammatically (AF1 253–254 & AH1 262–265).
    parsed.schedule = detect_clause_schedule(trimmed);

    // 7b-2. Detect monthly minimum spend commitments (AH1 .98 / 262–265) BEFORE the generic
    //       residual-clause guard so known facts (amount, currency, scope, basis) are preserved
    //       and incomplete or mismatched commitments fail closed as draft-only.
    parsed.monthly_minimum = detect_monthly_minimum_commitment(trimmed);
    if let Some(ref mm) = parsed.monthly_minimum
        && mm.has_account_scope
        && !mm.threshold_charge_mismatch
        && parsed.scope_kind.is_none()
    {
        parsed.scope_kind = Some("all_discovered_account".to_owned());
    }

    // 7b-3. Fail closed when:
    //       (a) a threshold/payable charge mismatch exists ("不足1000美元按500美元收取" — NEVER
    //           collapse threshold 1000 into payable minimum 1000 or ignore 500!),
    //       (b) a relative duration ("限前三个月") lacks an explicit calendar start, or
    //       (c) a monthly minimum lacks explicit account scope or post-discount basis (AH1 262).
    if let Some(ref mm) = parsed.monthly_minimum
        && mm.threshold_charge_mismatch
    {
        let th_ccy = mm
            .currency
            .as_deref()
            .or(parsed.currency.as_deref())
            .unwrap_or("");
        let ch_ccy = mm
            .charge_currency
            .as_deref()
            .or(mm.currency.as_deref())
            .or(parsed.currency.as_deref())
            .unwrap_or("");
        let th_str = format_currency_amount_label(&mm.amount_display, th_ccy);
        let ch_str = mm
            .charge_amount_display
            .as_deref()
            .map(|d| format_currency_amount_label(d, ch_ccy))
            .unwrap_or_else(|| "?".to_owned());
        parsed.unresolved_qualifiers.push(format!(
            "threshold {th_str} != payable charge {ch_str}"
        ));
        parsed.clause_issues.push(ClauseIssue {
            code: "minimum_threshold_charge_mismatch",
            message_en: "This conditional charge cannot be settled automatically yet. Saving as a draft preserves the current agreement unchanged.".to_owned(),
            message_zh: "暂时无法自动结算这项收费。保存草稿后，现行约定保持不变。".to_owned(),
        });
    }
    let missing_rel_duration_start = parsed.schedule.relative_duration.is_some()
        && parsed.schedule.start.is_none()
        && parsed.schedule.month_range.is_none();
    let missing_min_details = parsed
        .monthly_minimum
        .as_ref()
        .is_some_and(|m| !m.threshold_charge_mismatch && (!m.has_account_scope || !m.has_post_discount_basis));
    if missing_rel_duration_start && missing_min_details {
        parsed.clause_issues.push(ClauseIssue {
            code: "missing_start_date_and_minimum_terms",
            message_en: "Paste the start date and the applicable terms for the monthly minimum.".to_owned(),
            message_zh: "请粘贴起算日期和最低消费的相关条款。".to_owned(),
        });
    } else if missing_rel_duration_start {
        parsed.clause_issues.push(ClauseIssue {
            code: "missing_effective_start_date",
            message_en: "Paste the exact start date for this temporary period so it does not activate indefinitely.".to_owned(),
            message_zh: "请粘贴该临时优惠的起算日期与结束边界，系统不会按无期限立即生效。".to_owned(),
        });
    } else if missing_min_details {
        parsed.clause_issues.push(ClauseIssue {
            code: "missing_minimum_spend_terms",
            message_en: "Paste the clauses stating the account scope and whether the monthly minimum applies to discounted spend.".to_owned(),
            message_zh: "请粘贴最低消费的适用范围（如全账户合并）及是否按折后金额计算的相关条款。".to_owned(),
        });
    }

    // 7c. Detect usage caps, quotas, cumulative quantities, and limited-tier qualifiers
    //     (AF1 255: e.g. "只对前100万Token按官方价八折", "first 1M tokens at 20% off",
    //      "每月前500万Token...", "限额...", "封顶..."). NEVER apply a capped introductory
    //     rate to unrestricted usage!
    if let Some(limit_label) = detect_usage_cap_or_quota_qualifier(trimmed) {
        parsed.limited_tier_label = Some(limit_label.clone());
        let qty_label = limit_label
            .trim_start_matches("只对")
            .trim_start_matches("仅对")
            .trim_start_matches("前")
            .trim_start_matches("首")
            .trim();
        let zh_prompt = if !qty_label.is_empty() && qty_label.len() <= 32 {
            format!("超过 {qty_label} 后怎么计价？可粘贴原文。")
        } else {
            "超出限定额度后如何计价，以及累计周期是什么？可粘贴原文。".to_owned()
        };
        let en_prompt = if !qty_label.is_empty() && qty_label.len() <= 32 {
            format!("How is usage priced after {qty_label}? You can paste the original clause.")
        } else {
            "How is usage priced beyond this limit, and what is the reset period? You can paste the original clause.".to_owned()
        };
        parsed.clause_issues.push(ClauseIssue {
            code: "limited_quota_or_excess_rate_missing",
            message_en: en_prompt,
            message_zh: zh_prompt,
        });
    }

    // 7d. Structural fail-closed residual-clause guard (AB1 241–242 / AH1 .98):
    //     ANY sub-clause containing a restriction, condition, tax, commitment, or
    //     unrecognized qualifier that is NOT already represented in parsed structures
    //     blocks automatic activation and can only be saved as a draft.
    let residual = detect_unresolved_clause_restrictions(trimmed, &parsed);
    if !residual.is_empty() {
        parsed.unresolved_qualifiers = residual;
        if parsed.clause_issues.is_empty() {
            parsed.clause_issues.push(ClauseIssue {
                code: "unresolved_clause_restriction",
                message_en: "This clause includes conditions that cannot be settled automatically yet. Saving as a draft preserves the current agreement unchanged.".to_owned(),
                message_zh: "条款中包含暂时无法自动结算的附加条件。保存草稿后，现行约定保持不变。".to_owned(),
            });
        }
    }

    // 8. Scan ALL Chinese `折` tokens AND ALL `%` tokens without ever skipping `%` after `折`!
    let mut base_payables: Vec<i32> = Vec::new();
    let mut surcharge_payables: Vec<i32> = Vec::new();
    let mut addon_fees: Vec<(i32, AddonFeeBase)> = Vec::new();

    for m in scan_chinese_zhe_tokens(trimmed) {
        match m {
            ZheMatch::Single(bps) => base_payables.push(bps),
            ZheMatch::Range(lo, hi) => {
                let lo_label = format_bps_zhe_zh(lo)
                    .unwrap_or_else(|| format!("{}%", format_bps_percent(lo)));
                let hi_label = format_bps_zhe_zh(hi)
                    .unwrap_or_else(|| format!("{}%", format_bps_percent(hi)));
                parsed.clause_issues.push(ClauseIssue {
                    code: "ambiguous_rate_range",
                    message_en: format!(
                        "When does {}% vs {}% apply? You can paste the original clause.",
                        format_bps_percent(lo),
                        format_bps_percent(hi)
                    ),
                    message_zh: format!(
                        "{lo_label}和{hi_label}分别在什么情况下适用？可粘贴原文。"
                    ),
                });
            }
            ZheMatch::Err(code) => parsed.clause_issues.push(ClauseIssue {
                code,
                message_en: "Discount value must be between 0% and 100%.".to_owned(),
                message_zh: "折扣比例需在有效范围内且不能为负。".to_owned(),
            }),
        }
    }

    for tok in scan_percent_tokens(trimmed)
        .into_iter()
        .chain(scan_chinese_cheng_tokens(trimmed))
    {
        match tok {
            PercentToken::PayableBps(bps) => base_payables.push(bps),
            PercentToken::SurchargePayableBps(bps) => surcharge_payables.push(bps),
            PercentToken::AddonFee { pct_bps, base } => addon_fees.push((pct_bps, base)),
            PercentToken::Range(lo, hi) => {
                parsed.clause_issues.push(ClauseIssue {
                    code: "ambiguous_rate_range",
                    message_en: format!(
                        "When does {}% vs {}% apply? You can paste the original clause.",
                        format_bps_percent(lo),
                        format_bps_percent(hi)
                    ),
                    message_zh: format!(
                        "{}% 和 {}% 分别在什么情况下适用？可粘贴原文。",
                        format_bps_percent(lo),
                        format_bps_percent(hi)
                    ),
                });
            }
            PercentToken::AmbiguousDirection(pct_bps) => {
                let off_pct = format_bps_percent(10000 - pct_bps.min(10000));
                let pay_pct = format_bps_percent(pct_bps);
                parsed.clause_issues.push(ClauseIssue {
                    code: "ambiguous_percentage_direction",
                    message_en: format!(
                        "Does this mean paying {off_pct}% ({pay_pct}% off) or paying {pay_pct}% of the official list price? Please clarify."
                    ),
                    message_zh: format!(
                        "“折扣 {pay_pct}%”是指按官方价的 {off_pct}%（下浮 {pay_pct}%）还是按官方价的 {pay_pct}% 结算？请写明。"
                    ),
                });
            }
            PercentToken::Invalid(code) => parsed.clause_issues.push(ClauseIssue {
                code,
                message_en: "Percentage must be valid and non-negative.".to_owned(),
                message_zh: "比例数值无效或不能为负，请核对后重新输入。".to_owned(),
            }),
            PercentToken::Unmatched(pct_bps) => parsed.clause_issues.push(ClauseIssue {
                code: "unmatched_clause_detail",
                message_en: format!(
                    "Please clarify how {}% applies to the purchase price.",
                    format_bps_percent(pct_bps)
                ),
                message_zh: format!(
                    "请说明 {}% 具体如何作用于采购价（如官方价下浮、官方价的固定比例或另收费用）。",
                    format_bps_percent(pct_bps)
                ),
            }),
        }
    }

    // Handle surcharges above official list price: NEVER coerce to a smaller number!
    if let Some(&surcharge_bps) = surcharge_payables.first() {
        parsed.payable_bps_preview = Some(surcharge_bps);
        let pct_str = format_bps_percent(surcharge_bps);
        parsed.clause_issues.push(ClauseIssue {
            code: "surcharge_above_official_unsupported",
            message_en: format!(
                "This reads as {pct_str}% of official list price ({pct_str} per 100), which is above list price and cannot be auto-activated yet."
            ),
            message_zh: format!(
                "按官方价的 {pct_str}% 计算（每 100 元计为 {pct_str} 元），高于官方价的条款暂不支持自动启用，请保留原文或核对具体单价。"
            ),
        });
    }

    // Resolve unique base discounts + add-on fees cleanly without silently dropping add-ons!
    let unique_bases: BTreeSet<i32> = base_payables.iter().copied().collect();
    if unique_bases.len() > 1 {
        parsed.clause_issues.push(ClauseIssue {
            code: "multi_rate_or_multi_period_clause",
            message_en: "This statement contains multiple distinct rates (such as separate periods or input/output dimensions). Clarify which rate applies now.".to_owned(),
            message_zh: "检测到多个不同的折扣比例（如分期或输入/输出分别约定），请明确当前适用条款或分期提交。".to_owned(),
        });
    }

    let mut effective_discount_bps: Option<i32> = if unique_bases.len() == 1 {
        Some(*unique_bases.iter().next().unwrap())
    } else if !addon_fees.is_empty()
        && (trimmed.contains("官方原价")
            || trimmed.contains("官方价")
            || trimmed.contains("官网价")
            || trimmed.contains("官网报价")
            || lower.contains("official list"))
    {
        // e.g. "按官方原价另收5%手续费" -> base is 10000 bps before adding fee!
        Some(10000)
    } else {
        None
    };

    if !addon_fees.is_empty() {
        if addon_fees.len() > 1 {
            parsed.clause_issues.push(ClauseIssue {
                code: "multiple_addon_fees_unsupported",
                message_en: "Multiple additional fees were detected; clarify how each fee applies before saving.".to_owned(),
                message_zh: "检测到多项附加费用，请明确各项费用的计费基数与适用规则。".to_owned(),
            });
        } else {
            let (fee_bps, base_kind) = addon_fees[0];
            match (effective_discount_bps, base_kind) {
                (Some(base_bps), AddonFeeBase::Official) => {
                    let combined = base_bps.saturating_add(fee_bps);
                    if combined > 10000 {
                        parsed.payable_bps_preview = Some(combined);
                        effective_discount_bps = None;
                        let pct_str = format_bps_percent(combined);
                        parsed.clause_issues.push(ClauseIssue {
                            code: "surcharge_above_official_unsupported",
                            message_en: format!(
                                "Combined with the additional fee, purchase cost is {pct_str}% of official list price, which exceeds list price and cannot be auto-activated."
                            ),
                            message_zh: format!(
                                "计入附加费用后为官方价的 {pct_str}%，高于官方价暂不支持自动启用。"
                            ),
                        });
                    } else {
                        parsed.addon_fee_breakdown = Some(AddonFeeBreakdown {
                            base_bps,
                            fee_bps,
                            fee_base: "official",
                            combined_bps: combined,
                            fee_example_amount: format_bps_percent(fee_bps),
                        });
                        effective_discount_bps = Some(combined);
                    }
                }
                (Some(base_bps), AddonFeeBase::Discounted) => {
                    let num = i64::from(base_bps) * i64::from(10000 + fee_bps);
                    if num % 10000 != 0 {
                        parsed.clause_issues.push(ClauseIssue {
                            code: "compound_fee_requires_review",
                            message_en: "The combined discounted rate with this fee is not an exact basis-point ratio; please confirm exact fixed rates.".to_owned(),
                            message_zh: "折后叠加手续费无法精确折算为整数基点，请核对或提供明确单价。".to_owned(),
                        });
                        effective_discount_bps = None;
                    } else {
                        let combined = (num / 10000) as i32;
                        if combined > 10000 {
                            parsed.payable_bps_preview = Some(combined);
                            effective_discount_bps = None;
                            let pct_str = format_bps_percent(combined);
                            parsed.clause_issues.push(ClauseIssue {
                                code: "surcharge_above_official_unsupported",
                                message_en: format!(
                                    "Combined with the additional fee, purchase cost is {pct_str}% of official list price, which exceeds list price and cannot be auto-activated."
                                ),
                                message_zh: format!(
                                    "计入附加费用后为官方价的 {pct_str}%，高于官方价暂不支持自动启用。"
                                ),
                            });
                        } else {
                            let fee_delta = combined - base_bps;
                            parsed.addon_fee_breakdown = Some(AddonFeeBreakdown {
                                base_bps,
                                fee_bps,
                                fee_base: "discounted",
                                combined_bps: combined,
                                fee_example_amount: format_bps_percent(fee_delta),
                            });
                            effective_discount_bps = Some(combined);
                        }
                    }
                }
                (Some(_), AddonFeeBase::Unspecified) => {
                    effective_discount_bps = None;
                    parsed.clause_issues.push(ClauseIssue {
                        code: "addon_fee_base_unspecified",
                        message_en: "Does the additional fee apply to the official list price or the discounted price? You can paste the original clause.".to_owned(),
                        message_zh: "手续费按原价还是折后价收取？可粘贴原文。".to_owned(),
                    });
                }
                (None, _) => {
                    parsed.clause_issues.push(ClauseIssue {
                        code: "addon_fee_missing_base",
                        message_en: "Clarify the base purchase rate that this additional fee applies to.".to_owned(),
                        message_zh: "请补充该附加费用所对应的基础采购价约定。".to_owned(),
                    });
                }
            }
        }
    }

    // Check explicit per-1M token procurement rates (input / output / cached).
    let prompt_nums = extract_numbers_after(
        trimmed,
        &["采购输入", "每百万输入", "输入单价", "输入", "prompt", "input"],
    );
    let completion_nums = extract_numbers_after(
        trimmed,
        &[
            "采购输出",
            "每百万输出",
            "输出单价",
            "输出",
            "completion",
            "output",
        ],
    );
    let cached_nums = extract_numbers_after(
        trimmed,
        &["缓存读取", "缓存输入", "缓存", "cached input", "cached"],
    );

    if prompt_nums.iter().any(|s| s.starts_with('-'))
        || completion_nums.iter().any(|s| s.starts_with('-'))
        || cached_nums.iter().any(|s| s.starts_with('-'))
    {
        parsed.clause_issues.push(ClauseIssue {
            code: "negative_rate_invalid",
            message_en: "Procurement token rates cannot be negative.".to_owned(),
            message_zh: "采购单价不能为负。".to_owned(),
        });
    }
    if prompt_nums.len() > 1 || completion_nums.len() > 1 {
        parsed.clause_issues.push(ClauseIssue {
            code: "multi_rate_or_multi_period_clause",
            message_en: "Multiple input or output rates were detected in one statement; enter one effective period or rate per submission.".to_owned(),
            message_zh: "检测到多个输入或输出单价，请分期或逐项明确。".to_owned(),
        });
    }

    if let Some(p_raw) = prompt_nums.first()
        && !p_raw.starts_with('-')
    {
        parsed.fixed_prompt_rate = parse_decimal_to_nanos_per_million(p_raw);
    }
    if let Some(c_raw) = completion_nums.first()
        && !c_raw.starts_with('-')
    {
        parsed.fixed_completion_rate = parse_decimal_to_nanos_per_million(c_raw);
    } else if lower.contains("output free")
        || lower.contains("free output")
        || trimmed.contains("输出免费")
        || trimmed.contains("输出不计费")
    {
        parsed.fixed_completion_rate = Some(0);
    }
    if let Some(ca_raw) = cached_nums.first()
        && !ca_raw.starts_with('-')
    {
        parsed.fixed_cached_prompt_rate = parse_decimal_to_nanos_per_million(ca_raw);
    }

    let has_fixed_rates =
        parsed.fixed_prompt_rate.is_some() || parsed.fixed_completion_rate.is_some();

    // AN1 .106 (289): Parse explicit per-dimension ratios/list prices separately
    // (e.g. "输入八折，输出按官方价收取", "input 20% off, output list price").
    // NEVER collapse differing input/output dimensions into one uniform discount_bps!
    let has_any_ratio_token =
        !base_payables.is_empty() || !surcharge_payables.is_empty() || !addon_fees.is_empty();
    let detected_dims = detect_dimension_rates(trimmed, has_fixed_rates);
    if !detected_dims.is_empty() {
        let distinct_rates: BTreeSet<Option<i32>> =
            detected_dims.iter().map(|d| d.payable_bps).collect();
        let has_non_core_dim = detected_dims
            .iter()
            .any(|d| matches!(d.dimension, "cached_input" | "reasoning_output" | "image" | "audio" | "video" | "embedding"));
        let has_media_modality_dim = detected_dims
            .iter()
            .any(|d| matches!(d.dimension, "image" | "audio" | "video" | "embedding"));
        let has_both_core_equal = detected_dims.len() == 2
            && detected_dims.iter().any(|d| d.dimension == "input")
            && detected_dims.iter().any(|d| d.dimension == "output")
            && distinct_rates.len() == 1
            && !has_non_core_dim;
        if !has_both_core_equal {
            parsed.dimension_rates = detected_dims;
            effective_discount_bps = None;
            // Remove generic multi-rate issue if we already have crisp per-dimension read-back
            parsed
                .clause_issues
                .retain(|i| i.code != "multi_rate_or_multi_period_clause");
            if has_media_modality_dim {
                parsed.clause_issues.push(ClauseIssue {
                    code: "multi_modality_exception_requires_review",
                    message_en: "Separate text and image/media pricing rules cannot be settled automatically yet. Saving as a draft preserves the current agreement unchanged.".to_owned(),
                    message_zh: "暂无法按文本和图片等不同类型分别结算。保存草稿后，现行约定不变。".to_owned(),
                });
            } else if parsed.dimension_rates.len() >= 2 {
                parsed.clause_issues.push(ClauseIssue {
                    code: "separate_dimension_discount_unsupported",
                    message_en: "Separate input and output discount rates cannot be settled automatically yet. Saving as a draft preserves the current agreement unchanged.".to_owned(),
                    message_zh: "暂时无法按这两种价格分别结算。保存草稿后，现行约定不变。".to_owned(),
                });
            } else {
                parsed.clause_issues.push(ClauseIssue {
                    code: "partial_dimension_discount",
                    message_en: "Specify whether this discount applies to both input and output dimensions or only specific billable dimensions.".to_owned(),
                    message_zh: "请明确该折扣是否同时适用于输入与输出，或说明各自适用的计费维度。".to_owned(),
                });
            }
        }
    } else {
        let mentions_dimension_only_discount = has_any_ratio_token
            && ((trimmed.contains("仅输入") || trimmed.contains("仅输出"))
                || (trimmed.contains("输入") && !trimmed.contains("输出") && prompt_nums.is_empty())
                || (trimmed.contains("输出") && !trimmed.contains("输入") && completion_nums.is_empty()));
        if mentions_dimension_only_discount {
            parsed.clause_issues.push(ClauseIssue {
                code: "partial_dimension_discount",
                message_en: "Specify whether this discount applies to both input and output dimensions or only specific billable dimensions.".to_owned(),
                message_zh: "请明确该折扣是否同时适用于输入与输出，或说明各自适用的计费维度。".to_owned(),
            });
        }
    }

    // Global unexplained-monetary-amount guard (AH1 .98 P0):
    // Every explicit monetary amount in the clause MUST be accounted for by either
    // parsed per-1M fixed token rates or a verified non-mismatched monthly minimum
    // commitment. Any extra/unrecognized monetary amount (e.g., extra service fee,
    // flat surcharge, credit cap, or different threshold vs payable charge) MUST
    // block automatic activation and remain draft-only.
    let all_money = scan_all_monetary_amounts(trimmed);
    if !all_money.is_empty() && !has_fixed_rates {
        let accounted_spans: &[(usize, usize)] = parsed
            .monthly_minimum
            .as_ref()
            .filter(|m| !m.threshold_charge_mismatch)
            .map(|m| m.matched_spans.as_slice())
            .unwrap_or(&[]);
        let unexplained_money: Vec<&MonetaryToken> = all_money
            .iter()
            .filter(|tok| {
                !accounted_spans
                    .iter()
                    .any(|(s, e)| tok.start >= *s && tok.end <= *e)
            })
            .collect();
        if !unexplained_money.is_empty() {
            for tok in &unexplained_money {
                let label = format_currency_amount_label(
                    &tok.amount_display,
                    tok.currency.as_deref().unwrap_or(""),
                );
                if !parsed.unresolved_qualifiers.iter().any(|u| u.contains(&label)) {
                    parsed.unresolved_qualifiers.push(label);
                }
            }
            if !parsed
                .clause_issues
                .iter()
                .any(|i| i.code == "minimum_threshold_charge_mismatch")
            {
                parsed.clause_issues.push(ClauseIssue {
                    code: "unexplained_monetary_amount",
                    message_en: "This clause includes a conditional amount that cannot be settled automatically yet. Saving as a draft preserves the current agreement unchanged.".to_owned(),
                    message_zh: "条款中包含暂时无法自动结算的金额条件。保存草稿后，现行约定保持不变。".to_owned(),
                });
            }
        }
    }

    if mentions_net && has_any_ratio_token && !has_fixed_rates {
        parsed.clause_issues.push(ClauseIssue {
            code: "net_quote_cannot_re_discount",
            message_en: "A net quote already includes its agreed discount and cannot have a second discount applied.".to_owned(),
            message_zh: "净报价已包含约定折扣，不能再叠加二次折扣。".to_owned(),
        });
    }

    // Explicit contractual zero-upstream-fee statement (R1 / W1).
    let explicit_zero_upstream_fee = trimmed.contains("无上游费用")
        || trimmed.contains("上游免费")
        || trimmed.contains("无上游成本")
        || trimmed.contains("不收取费用")
        || trimmed.contains("不收费")
        || trimmed.contains("费用为零")
        || trimmed.contains("零费用")
        || lower.contains("no upstream fee")
        || lower.contains("zero upstream fee")
        || lower.contains("zero upstream cost")
        || lower.contains("does not charge")
        || lower.contains("no charge")
        || lower.contains("zero fee");
    if explicit_zero_upstream_fee
        && !has_fixed_rates
        && !has_any_ratio_token
        && parsed.clause_issues.is_empty()
        && !parsed.unknown_cost_acknowledged
        && parsed.non_binding_kind.is_none()
        && parsed.dimension_rates.is_empty()
        && parsed.rebate_hint.is_none()
    {
        parsed.basis_kind = Some("internal_operating".to_owned());
        parsed.fixed_prompt_rate = Some(0);
        parsed.fixed_completion_rate = Some(0);
        return parsed;
    }

    if has_fixed_rates
        && parsed.clause_issues.is_empty()
        && !parsed.unknown_cost_acknowledged
        && parsed.non_binding_kind.is_none()
    {
        if has_any_ratio_token {
            parsed.clause_issues.push(ClauseIssue {
                code: "net_quote_cannot_re_discount",
                message_en: "Fixed net rates cannot be combined with a secondary discount percentage.".to_owned(),
                message_zh: "固定净单价不能再叠加百分比折扣。".to_owned(),
            });
        }
        let is_internal = lower.contains("internal")
            || lower.contains("self-hosted")
            || trimmed.contains("自建")
            || trimmed.contains("内部");
        parsed.basis_kind = Some(if is_internal {
            "internal_operating".to_owned()
        } else {
            "fixed_net_rate".to_owned()
        });
        return parsed;
    }

    // Discount off official list takes strict precedence over unmodified "官方原价"!
    if let Some(bps) = effective_discount_bps {
        if parsed.dimension_rates.is_empty() {
            parsed.payable_bps_preview = Some(bps);
        }
        if parsed.clause_issues.is_empty()
            && !parsed.unknown_cost_acknowledged
            && parsed.non_binding_kind.is_none()
            && parsed.dimension_rates.is_empty()
            && parsed.rebate_hint.is_none()
        {
            parsed.basis_kind = Some(if bps == 10000 {
                "official_list".to_owned()
            } else {
                "discount_off_official".to_owned()
            });
            parsed.discount_bps = Some(bps);
            return parsed;
        }
    }

    // If a blocking issue already explained why no factor was finalized, do NOT fall through
    // to unmodified `official_list`!
    if !parsed.clause_issues.is_empty() {
        return parsed;
    }

    // Unmodified official list price ONLY when NO discount/reduction/surcharge word is present!
    let mentions_ratio_word = trimmed.contains('折')
        || trimmed.contains('%')
        || trimmed.contains("百分之")
        || trimmed.contains('成')
        || trimmed.contains("下浮")
        || trimmed.contains("上浮")
        || trimmed.contains("减免")
        || trimmed.contains("优惠")
        || trimmed.contains("便宜")
        || lower.contains("discount")
        || lower.contains("off")
        || lower.contains("markup")
        || lower.contains("surcharge");
    if !mentions_ratio_word
        && (trimmed.contains("原厂原价")
            || trimmed.contains("按原厂价")
            || trimmed.contains("按原厂报价")
            || trimmed.contains("官方原价")
            || trimmed.contains("官网原价")
            || trimmed.contains("按官网价")
            || trimmed.contains("按官方价")
            || trimmed.contains("按官网报价")
            || lower.contains("manufacturer price")
            || lower.contains("manufacturer list")
            || lower.contains("official list price")
            || lower.contains("100% of official"))
    {
        parsed.basis_kind = Some("official_list".to_owned());
        parsed.discount_bps = Some(10000);
        parsed.payable_bps_preview = Some(10000);
        return parsed;
    }

    // AL1 277: Unknown cost is a valid state — detect explicit "I don't know the price yet"
    // statements when no material pricing terms exist so UI lets the operator close cleanly
    // without forcing a draft or emitting a red validation warning.
    let expresses_unknown_cost = !has_fixed_rates
        && !has_any_ratio_token
        && parsed.monthly_minimum.is_none()
        && parsed.schedule.start.is_none()
        && parsed.schedule.end.is_none()
        && parsed.schedule.month_range.is_none()
        && (trimmed.contains("不知道")
            || trimmed.contains("不清楚")
            || trimmed.contains("不确定")
            || trimmed.contains("暂无价格")
            || trimmed.contains("暂无报价")
            || trimmed.contains("没报价")
            || trimmed.contains("还没报价")
            || trimmed.contains("没有报价")
            || trimmed.contains("没有价格")
            || trimmed.contains("还没价格")
            || trimmed.contains("待报价")
            || trimmed.contains("未报价")
            || trimmed.contains("还没谈好")
            || trimmed.contains("还没拿到")
            || trimmed.contains("还不确定")
            || lower.contains("don't know")
            || lower.contains("do not know")
            || lower.contains("not sure")
            || lower.contains("unknown price")
            || lower.contains("no price yet")
            || lower.contains("no quote")
            || lower.contains("waiting for quote")
            || lower.contains("pending quote"));
    if expresses_unknown_cost {
        parsed.unknown_cost_acknowledged = true;
    }

    parsed
}

/// Extract ALL explicit `YYYY-MM-DD` dates in order with their byte spans from Chinese
/// (`2027年1月1日`) or ISO (`2027-01-01` / `2027/01/01`).
fn extract_all_calendar_dates(text: &str) -> Vec<(usize, usize, String)> {
    let mut found: Vec<(usize, usize, String)> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len().saturating_sub(7) {
        if bytes[i..i + 4].iter().all(u8::is_ascii_digit)
            && matches!(bytes[i + 4], b'-' | b'/')
            && let Ok(year) = text[i..i + 4].parse::<u32>()
            && (2020..=2100).contains(&year)
        {
            let sep = bytes[i + 4] as char;
            let rest = &text[i + 5..];
            let mut parts = rest.splitn(3, sep);
            if let (Some(m_raw), Some(d_part)) = (parts.next(), parts.next()) {
                let d_raw: String = d_part.chars().take_while(char::is_ascii_digit).collect();
                if let (Ok(month), Ok(day)) = (m_raw.parse::<u32>(), d_raw.parse::<u32>())
                    && (1..=12).contains(&month)
                    && (1..=31).contains(&day)
                {
                    let end = i + 5 + m_raw.len() + 1 + d_raw.len();
                    found.push((i, end, format!("{year:04}-{month:02}-{day:02}")));
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }

    // Chinese YYYY年M月D日
    let mut search = 0usize;
    while let Some(rel) = text[search..].find('年') {
        let y_pos = search + rel;
        search = y_pos + '年'.len_utf8();
        let before_y: String = text[..y_pos]
            .chars()
            .rev()
            .take_while(char::is_ascii_digit)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if before_y.len() != 4 {
            continue;
        }
        let Ok(year) = before_y.parse::<u32>() else {
            continue;
        };
        if !(2020..=2100).contains(&year) {
            continue;
        }
        let start = y_pos - before_y.len();
        let after_y = &text[y_pos + '年'.len_utf8()..];
        if let Some(m_pos) = after_y.find('月') {
            let m_str = after_y[..m_pos].trim();
            let after_m = &after_y[m_pos + '月'.len_utf8()..];
            let d_trimmed = after_m.trim_start();
            let d_ws = after_m.len() - d_trimmed.len();
            let d_str: String = d_trimmed.chars().take_while(char::is_ascii_digit).collect();
            if let (Ok(month), Ok(day)) = (m_str.parse::<u32>(), d_str.parse::<u32>())
                && (1..=12).contains(&month)
                && (1..=31).contains(&day)
            {
                let mut end = y_pos
                    + '年'.len_utf8()
                    + m_pos
                    + '月'.len_utf8()
                    + d_ws
                    + d_str.len();
                if text[end..].starts_with('日') {
                    end += '日'.len_utf8();
                } else if text[end..].starts_with('号') {
                    end += '号'.len_utf8();
                }
                if !found.iter().any(|(s, e, _)| *s == start && *e == end) {
                    found.push((start, end, format!("{year:04}-{month:02}-{day:02}")));
                }
            }
        }
    }
    found.sort_by_key(|(s, _, _)| *s);
    found
}

/// Grammatically detect start and end schedules in a procurement clause (AF1 253–254 & End dates).
/// Never mistakes an end-date phrase like "下月底结束" for a next-month start date!
fn detect_clause_schedule(clause_text: &str) -> ClauseSchedule {
    let mut schedule = ClauseSchedule::default();
    let trimmed = clause_text.trim();
    if trimmed.is_empty() {
        return schedule;
    }
    let lower = trimmed.to_ascii_lowercase();

    // 0. Detect explicit bounded month ranges FIRST ("2027年1月至3月", "2027年1至3月", "2027年1-3月",
    //    "January through March 2027", "Jan to Mar 2027") — AH1 264–265.
    if let Some(mr) = extract_explicit_month_range(trimmed) {
        schedule.month_range = Some(mr);
    }

    // 0b. Detect relative duration phrases ("限前三个月", "限前3个月", "前三个月", "有效期3个月",
    //     "for the first 3 months", "for 90 days") — AH1 262–263.
    if let Some(rd) = extract_relative_duration(trimmed) {
        schedule.relative_duration = Some(rd);
    }

    // 1. Detect explicit calendar dates and classify each by grammatical role (start vs end).
    let dates = extract_all_calendar_dates(trimmed);
    if dates.len() >= 2 {
        // Bounded explicit period like "2027年1月1日至2027年1月31日" or "from 2027-01-01 through 2027-01-31"
        let (s1, e1, ref d1) = dates[0];
        let (s2, e2, ref d2) = dates[1];
        let between = &trimmed[e1..s2];
        let after2 = &trimmed[e2..];
        let after2_lower = after2.to_ascii_lowercase();
        let between_lower = between.to_ascii_lowercase();
        let end_exclusive = between_lower.contains("before")
            || after2.starts_with("前")
            || after2.starts_with("之前")
            || after2_lower.contains("exclusive");
        let _ = s1;
        schedule.start = Some(StartScheduleHint::ExplicitDate(d1.clone()));
        schedule.end = Some(EndScheduleHint::ExplicitDate {
            date: d2.clone(),
            inclusive: !end_exclusive,
        });
    } else if dates.len() == 1 {
        let (s, e, ref d) = dates[0];
        let before = subclause_before(trimmed, s);
        let after = subclause_after(trimmed, e);
        let before_lower = before.to_ascii_lowercase();
        let after_lower = after.to_ascii_lowercase();

        let is_end = before.contains("截至")
            || before.contains("截止")
            || before.contains("适用至")
            || before.contains("有效至")
            || before.contains("至")
            || before.contains("到")
            || after.contains("结束")
            || after.contains("到期")
            || after.contains("截止")
            || after.contains("为止")
            || after.contains("前")
            || before_lower.contains("through")
            || before_lower.contains("until")
            || before_lower.contains("before")
            || before_lower.contains("ending")
            || before_lower.contains("expires")
            || after_lower.contains("ends");

        let is_start = before.contains("自")
            || before.contains("从")
            || after.contains("起")
            || after.contains("开始")
            || after.contains("生效")
            || before_lower.contains("starting")
            || before_lower.contains("from")
            || before_lower.contains("effective");

        if is_end && !is_start {
            let exclusive = before_lower.contains("before")
                || after.starts_with("前")
                || after.starts_with("之前")
                || after_lower.contains("exclusive");
            schedule.end = Some(EndScheduleHint::ExplicitDate {
                date: d.clone(),
                inclusive: !exclusive,
            });
        } else {
            schedule.start = Some(StartScheduleHint::ExplicitDate(d.clone()));
        }
    }

    // 2. Detect relative END-OF-MONTH phrases FIRST ("下月底结束", "下个月底到期", "本月底截止", "end of next month").
    if schedule.end.is_none() {
        if trimmed.contains("下月底")
            || trimmed.contains("下个月底")
            || trimmed.contains("次月底")
            || trimmed.contains("下月末")
            || trimmed.contains("下个月末")
            || lower.contains("end of next month")
            || lower.contains("through next month")
            || lower.contains("until the end of next month")
        {
            schedule.end = Some(EndScheduleHint::NextMonthEndInclusive);
        } else if trimmed.contains("本月底")
            || trimmed.contains("这个月底")
            || trimmed.contains("当月底")
            || trimmed.contains("本月末")
            || trimmed.contains("月底结束")
            || trimmed.contains("月底到期")
            || trimmed.contains("月底截止")
            || lower.contains("end of this month")
            || lower.contains("end of the month")
            || lower.contains("through this month")
            || ((trimmed.contains("本月")
                || trimmed.contains("这个月")
                || trimmed.contains("当月")
                || trimmed.contains("今月")
                || lower.contains("this month")
                || lower.contains("current month"))
                && !trimmed.contains("本月起")
                && !trimmed.contains("这个月起")
                && !trimmed.contains("当月起")
                && !trimmed.contains("本月开始")
                && !trimmed.contains("这个月开始")
                && !lower.contains("starting this month")
                && !lower.contains("from this month"))
        {
            schedule.end = Some(EndScheduleHint::ThisMonthEndInclusive);
        } else if trimmed.contains("结束")
            || trimmed.contains("到期")
            || trimmed.contains("截止")
            || trimmed.contains("截至")
            || lower.contains("expires")
            || lower.contains("until ")
            || lower.contains("through ")
            || lower.contains("ending ")
        {
            schedule.end = Some(EndScheduleHint::AmbiguousEnd);
        }
    }

    // 3. Detect relative START phrases WITHOUT matching inside end-of-month tokens ("下月底"/"下个月底")!
    if schedule.start.is_none() {
        let stripped_for_start = trimmed
            .replace("下个月底", "")
            .replace("下个月末", "")
            .replace("下月底", "")
            .replace("下月末", "")
            .replace("次月底", "")
            .replace("本月底", "")
            .replace("这个月底", "");
        let stripped_lower = stripped_for_start
            .to_ascii_lowercase()
            .replace("end of next month", "")
            .replace("through next month", "")
            .replace("until the end of next month", "");

        if stripped_for_start.contains("下个月")
            || stripped_for_start.contains("下月")
            || stripped_for_start.contains("次月")
            || stripped_for_start.contains("下1个月")
            || stripped_for_start.contains("下一个月")
            || stripped_lower.contains("next month")
            || stripped_lower.contains("starting next month")
            || stripped_lower.contains("from next month")
        {
            schedule.start = Some(StartScheduleHint::NextMonthStart);
        } else if stripped_for_start.contains("明年")
            || stripped_for_start.contains("下季度")
            || stripped_for_start.contains("下个季度")
            || stripped_for_start.contains("下周")
            || stripped_for_start.contains("下个星期")
            || stripped_for_start.contains("明天起")
            || stripped_for_start.contains("起生效")
            || stripped_for_start.contains("开始生效")
            || stripped_lower.contains("next quarter")
            || stripped_lower.contains("next year")
            || stripped_lower.contains("next week")
            || stripped_lower.contains("starting next")
            || stripped_lower.contains("effective starting")
        {
            schedule.start = Some(StartScheduleHint::AmbiguousFuture);
        }
    }

    schedule
}

/// Detect limited-quantity, cap, quota, cumulative-volume, or excess-rate qualifiers so an
/// introductory/capped rate is NEVER silently applied to unrestricted usage (AF1 255).
fn detect_usage_cap_or_quota_qualifier(clause_text: &str) -> Option<String> {
    let trimmed = clause_text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();

    // Extract concrete quantity snippet like "前100万Token" / "前 100 万 Token" / "first 1M tokens"
    for prefix in ["前", "首"] {
        if let Some(pos) = trimmed.find(prefix) {
            let after = &trimmed[pos + prefix.len()..];
            let after_ws = after.trim_start();
            if after_ws.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                let mut end = 0usize;
                let mut seen_unit = false;
                for (idx, ch) in after_ws.char_indices() {
                    if matches!(ch, '按' | '打' | '享' | '给' | '，' | ',' | '。' | '；' | ';') {
                        break;
                    }
                    end = idx + ch.len_utf8();
                    if matches!(
                        ch,
                        '万' | '亿' | '千' | '百' | 'k' | 'K' | 'm' | 'M' | 'b' | 'B' | '次'
                    ) {
                        seen_unit = true;
                    }
                }
                let snippet = after_ws[..end].trim();
                let snippet_lower = snippet.to_ascii_lowercase();
                if seen_unit
                    || snippet_lower.contains("token")
                    || snippet_lower.contains("call")
                    || snippet_lower.contains("req")
                    || snippet.contains("请求")
                {
                    return Some(format!("{prefix} {snippet}"));
                }
            }
        }
    }

    for en_prefix in ["first ", "up to ", "initial "] {
        if let Some(pos) = lower.find(en_prefix) {
            let after = &trimmed[pos + en_prefix.len()..];
            if after.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                let excerpt: String = after
                    .chars()
                    .take_while(|c| !matches!(c, ',' | '.' | ';' | '\n'))
                    .take(28)
                    .collect();
                let ex_lower = excerpt.to_ascii_lowercase();
                if ex_lower.contains("token")
                    || ex_lower.contains('m')
                    || ex_lower.contains('k')
                    || ex_lower.contains('b')
                    || ex_lower.contains("million")
                    || ex_lower.contains("request")
                    || ex_lower.contains("call")
                {
                    return Some(format!("{en_prefix}{}", excerpt.trim()));
                }
            }
        }
    }

    // Broad structural cap/quota/cumulative-limit detection (never relying on only 2 words!)
    let has_cap_word = trimmed.contains("只对")
        || trimmed.contains("仅对")
        || trimmed.contains("仅限前")
        || trimmed.contains("限额")
        || trimmed.contains("额度")
        || trimmed.contains("上限")
        || trimmed.contains("封顶")
        || trimmed.contains("超出")
        || trimmed.contains("超过")
        || trimmed.contains("以内")
        || trimmed.contains("之内")
        || trimmed.contains("累计")
        || trimmed.contains("每月前")
        || trimmed.contains("每日前")
        || trimmed.contains("免费额度")
        || lower.contains("only for the first")
        || lower.contains("only on the first")
        || lower.contains("quota")
        || lower.contains("capped at")
        || lower.contains("usage cap")
        || lower.contains("monthly cap")
        || lower.contains("spend cap")
        || lower.contains("limited to")
        || lower.contains("cumulative")
        || lower.contains("excess usage")
        || lower.contains("overage");
    if has_cap_word {
        return Some(String::new());
    }
    None
}

fn parse_small_zh_or_ascii_count(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.bytes().all(|b| b.is_ascii_digit()) {
        return s.parse::<u32>().ok().filter(|v| *v > 0 && *v <= 3650);
    }
    match s {
        "一" | "首" => Some(1),
        "二" | "两" => Some(2),
        "三" => Some(3),
        "四" => Some(4),
        "五" => Some(5),
        "六" | "半" => Some(6),
        "七" => Some(7),
        "八" => Some(8),
        "九" => Some(9),
        "十" => Some(10),
        "十一" => Some(11),
        "十二" => Some(12),
        "二十四" => Some(24),
        "三十六" => Some(36),
        _ => None,
    }
}

/// Extract explicit calendar month ranges like `"2027年1月至3月"`, `"2027年1至3月"`, `"2027年1-3月"`,
/// `"Jan to Mar 2027"`, `"January through March 2027"` (AH1 264–265).
fn extract_explicit_month_range(text: &str) -> Option<MonthRangeHint> {
    // Chinese: YYYY年M[月]至/到/-/–/~M月
    let mut search = 0usize;
    while let Some(rel) = text[search..].find('年') {
        let y_pos = search + rel;
        search = y_pos + '年'.len_utf8();
        let before_y: String = text[..y_pos]
            .chars()
            .rev()
            .take_while(char::is_ascii_digit)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if before_y.len() != 4 {
            continue;
        }
        let Ok(year) = before_y.parse::<i32>() else {
            continue;
        };
        if !(2020..=2100).contains(&year) {
            continue;
        }
        let after_y = text[y_pos + '年'.len_utf8()..].trim_start();
        let m1_str: String = after_y.chars().take_while(char::is_ascii_digit).collect();
        let Ok(m1) = m1_str.parse::<i32>() else {
            continue;
        };
        if !(1..=12).contains(&m1) {
            continue;
        }
        let mut rest = after_y[m1_str.len()..].trim_start();
        if let Some(after_m) = rest.strip_prefix('月') {
            // Do not confuse "2027年1月1日至..." (day-level explicit date) with a month range.
            if after_m.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit()) {
                continue;
            }
            rest = after_m.trim_start();
        }
        let after_sep = rest
            .strip_prefix('至')
            .or_else(|| rest.strip_prefix('到'))
            .or_else(|| rest.strip_prefix('-'))
            .or_else(|| rest.strip_prefix('–'))
            .or_else(|| rest.strip_prefix('—'))
            .or_else(|| rest.strip_prefix('~'));
        let Some(after_sep) = after_sep else {
            continue;
        };
        let after_sep = after_sep.trim_start();
        let m2_str: String = after_sep.chars().take_while(char::is_ascii_digit).collect();
        let Ok(m2) = m2_str.parse::<i32>() else {
            continue;
        };
        if !(1..=12).contains(&m2) || m2 < m1 {
            continue;
        }
        let tail = after_sep[m2_str.len()..].trim_start();
        if tail.starts_with('月')
            && !tail['月'.len_utf8()..]
                .trim_start()
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
        {
            return Some(MonthRangeHint {
                year,
                start_month: m1,
                end_month: m2,
            });
        }
    }

    // English: "January through March 2027" / "Jan to Mar 2027" / "Jan-Mar 2027"
    let lower = text.to_ascii_lowercase();
    let month_map: &[(&str, i32)] = &[
        ("january", 1),
        ("jan", 1),
        ("february", 2),
        ("feb", 2),
        ("march", 3),
        ("mar", 3),
        ("april", 4),
        ("apr", 4),
        ("may", 5),
        ("june", 6),
        ("jun", 6),
        ("july", 7),
        ("jul", 7),
        ("august", 8),
        ("aug", 8),
        ("september", 9),
        ("sep", 9),
        ("sept", 9),
        ("october", 10),
        ("oct", 10),
        ("november", 11),
        ("nov", 11),
        ("december", 12),
        ("dec", 12),
    ];
    for &(name1, m1) in month_map {
        if let Some(pos1) = lower.find(name1) {
            let after1 = lower[pos1 + name1.len()..].trim_start();
            let sep_rest = after1
                .strip_prefix("through ")
                .or_else(|| after1.strip_prefix("to "))
                .or_else(|| after1.strip_prefix('-'))
                .or_else(|| after1.strip_prefix('–'));
            let Some(sep_rest) = sep_rest.map(str::trim_start) else {
                continue;
            };
            for &(name2, m2) in month_map {
                if let Some(after2) = sep_rest.strip_prefix(name2) {
                    let after2_trim = after2.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
                    let y_str: String = after2_trim.chars().take(4).collect();
                    if y_str.len() == 4
                        && y_str.bytes().all(|b| b.is_ascii_digit())
                        && let Ok(year) = y_str.parse::<i32>()
                        && (2020..=2100).contains(&year)
                        && m2 >= m1
                    {
                        return Some(MonthRangeHint {
                            year,
                            start_month: m1,
                            end_month: m2,
                        });
                    }
                }
            }
        }
    }
    None
}

/// Extract relative promotional durations without an explicit calendar start date, such as
/// `"限前三个月"`, `"限前3个月"`, `"前三个月"`, `"有效期3个月"`, `"for the first 3 months"`, `"for 90 days"`.
fn extract_relative_duration(text: &str) -> Option<RelativeDurationHint> {
    // Chinese patterns: 限前/仅限前/前/首/有效期/连续 + <num> + 个月/月/天/日/周/年
    for prefix in ["限前", "仅限前", "仅前", "有效期", "前", "首"] {
        let mut search = 0usize;
        while let Some(rel) = text[search..].find(prefix) {
            let start = search + rel + prefix.len();
            search = start;
            let rest = text[start..].trim_start();
            // Collect ASCII digits or short Chinese numeral token.
            let num_token: String = rest
                .chars()
                .take_while(|c| {
                    c.is_ascii_digit()
                        || matches!(
                            c,
                            '一' | '二' | '两' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十' | '半'
                        )
                })
                .collect();
            let tail = rest[num_token.len()..].trim_start();
            if prefix == "首" && num_token.is_empty() && tail.starts_with('月') {
                return Some(RelativeDurationHint {
                    count: 1,
                    unit: "months",
                    label_zh: "首月".to_owned(),
                    label_en: "First month".to_owned(),
                });
            }
            let Some(count) = parse_small_zh_or_ascii_count(&num_token) else {
                continue;
            };
            if tail.starts_with("个月") || tail.starts_with('月') {
                return Some(RelativeDurationHint {
                    count,
                    unit: "months",
                    label_zh: format!("前 {count} 个月"),
                    label_en: format!("First {count} months"),
                });
            }
            if tail.starts_with("天") || tail.starts_with("日") {
                return Some(RelativeDurationHint {
                    count,
                    unit: "days",
                    label_zh: format!("前 {count} 天"),
                    label_en: format!("First {count} days"),
                });
            }
            if tail.starts_with("周") || tail.starts_with("星期") {
                return Some(RelativeDurationHint {
                    count,
                    unit: "weeks",
                    label_zh: format!("前 {count} 周"),
                    label_en: format!("First {count} weeks"),
                });
            }
            if tail.starts_with("年") {
                return Some(RelativeDurationHint {
                    count,
                    unit: "years",
                    label_zh: format!("前 {count} 年"),
                    label_en: format!("First {count} years"),
                });
            }
        }
    }

    // English: "first 3 months" / "for 90 days" / "first 2 weeks"
    let lower = text.to_ascii_lowercase();
    for prefix in ["first ", "for the first ", "valid for "] {
        if let Some(pos) = lower.find(prefix) {
            let rest = lower[pos + prefix.len()..].trim_start();
            let num_str: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(count) = num_str.parse::<u32>()
                && count > 0
                && count <= 3650
            {
                let unit_tail = rest[num_str.len()..].trim_start();
                if unit_tail.starts_with("month") {
                    return Some(RelativeDurationHint {
                        count,
                        unit: "months",
                        label_zh: format!("前 {count} 个月"),
                        label_en: format!("First {count} months"),
                    });
                }
                if unit_tail.starts_with("day") {
                    return Some(RelativeDurationHint {
                        count,
                        unit: "days",
                        label_zh: format!("前 {count} 天"),
                        label_en: format!("First {count} days"),
                    });
                }
                if unit_tail.starts_with("week") {
                    return Some(RelativeDurationHint {
                        count,
                        unit: "weeks",
                        label_zh: format!("前 {count} 周"),
                        label_en: format!("First {count} weeks"),
                    });
                }
            }
        }
    }
    None
}

fn format_grouped_amount(raw_num: &str) -> String {
    let mut parts = raw_num.split('.');
    let whole = parts.next().unwrap_or(raw_num);
    let frac = parts.next();
    let mut out = String::new();
    for (idx, ch) in whole.chars().rev().enumerate() {
        if idx > 0 && idx % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    let grouped: String = out.chars().rev().collect();
    match frac {
        Some(f) if !f.is_empty() => format!("{grouped}.{f}"),
        _ => grouped,
    }
}

fn format_currency_amount_label(amount_display: &str, currency: &str) -> String {
    match currency {
        "USD" => format!("${amount_display}"),
        "CNY" => format!("{amount_display} 元"),
        "EUR" => format!("€{amount_display}"),
        "" => amount_display.to_owned(),
        other => format!("{other} {amount_display}"),
    }
}

#[derive(Debug, Clone)]
struct MonetaryToken {
    start: usize,
    end: usize,
    amount_nanos: i64,
    amount_display: String,
    currency: Option<String>,
}

/// Scan ALL explicit monetary amounts in `text` (`$500`, `1000美元`, `1000元`, `¥1,000`, `USD 500`,
/// `500 CNY`, etc.) with exact byte spans, strictly ignoring non-monetary quantities (`100万Token`,
/// `2027年`, `80%`, `3个月`). Used both by `detect_monthly_minimum_commitment` (so threshold vs
/// payable charge are NEVER conflated) and by the global fail-closed unexplained-amount guard.
fn scan_all_monetary_amounts(text: &str) -> Vec<MonetaryToken> {
    let mut out: Vec<MonetaryToken> = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let ch = match text[i..].chars().next() {
            Some(c) => c,
            None => break,
        };
        let mut span_start = i;
        let mut prefix_currency: Option<&'static str> = None;
        let mut num_start: Option<usize> = None;

        // 1. Prefix currency symbol or ISO code (`$`, `¥`, `￥`, `€`, `USD `, `CNY `, `RMB `, `EUR `)
        if ch == '$' {
            prefix_currency = Some("USD");
            let rest_start = i + 1;
            let trimmed_off = text[rest_start..].len() - text[rest_start..].trim_start().len();
            if bytes
                .get(rest_start + trimmed_off)
                .is_some_and(u8::is_ascii_digit)
            {
                num_start = Some(rest_start + trimmed_off);
            }
        } else if ch == '¥' || ch == '￥' {
            prefix_currency = Some("CNY");
            let rest_start = i + ch.len_utf8();
            let trimmed_off = text[rest_start..].len() - text[rest_start..].trim_start().len();
            if bytes
                .get(rest_start + trimmed_off)
                .is_some_and(u8::is_ascii_digit)
            {
                num_start = Some(rest_start + trimmed_off);
            }
        } else if ch == '€' {
            prefix_currency = Some("EUR");
            let rest_start = i + ch.len_utf8();
            let trimmed_off = text[rest_start..].len() - text[rest_start..].trim_start().len();
            if bytes
                .get(rest_start + trimmed_off)
                .is_some_and(u8::is_ascii_digit)
            {
                num_start = Some(rest_start + trimmed_off);
            }
        } else if ch.is_ascii_alphabetic() {
            let prev_is_alpha = i > 0 && bytes[i - 1].is_ascii_alphabetic();
            if !prev_is_alpha {
                for (code, norm) in [
                    ("usd", "USD"),
                    ("cny", "CNY"),
                    ("rmb", "CNY"),
                    ("eur", "EUR"),
                ] {
                    if text.len() >= i + code.len()
                        && text[i..i + code.len()].eq_ignore_ascii_case(code)
                    {
                        let after_code = i + code.len();
                        let ws_off = text[after_code..].len()
                            - text[after_code..].trim_start().len();
                        if ws_off > 0
                            && bytes
                                .get(after_code + ws_off)
                                .is_some_and(u8::is_ascii_digit)
                        {
                            prefix_currency = Some(norm);
                            num_start = Some(after_code + ws_off);
                            break;
                        }
                    }
                }
            }
        } else if ch.is_ascii_digit() {
            let prev_is_num_or_sep = i > 0
                && (bytes[i - 1].is_ascii_digit() || matches!(bytes[i - 1], b'.' | b'-' | b'/'));
            if !prev_is_num_or_sep {
                num_start = Some(i);
                span_start = i;
            }
        }

        let Some(ns) = num_start else {
            i += ch.len_utf8();
            continue;
        };

        let mut ne = ns;
        for (rel, nc) in text[ns..].char_indices() {
            if nc.is_ascii_digit() || nc == '.' || nc == ',' {
                ne = ns + rel + nc.len_utf8();
            } else {
                break;
            }
        }
        // Trim trailing `.` or `,`
        while ne > ns && matches!(bytes[ne - 1], b'.' | b',') {
            ne -= 1;
        }
        let raw_num: String = text[ns..ne].chars().filter(|c| *c != ',').collect();
        let after_num = &text[ne..];
        let after_trim_off = after_num.len() - after_num.trim_start().len();
        let after_ws = &after_num[after_trim_off..];
        let after_ws_lower = after_ws.to_ascii_lowercase();

        let mut suffix_currency: Option<(&'static str, usize)> = None;
        for (suf, norm) in [
            ("人民币", "CNY"),
            ("美元", "USD"),
            ("美金", "USD"),
            ("欧元", "EUR"),
            ("元", "CNY"),
            ("块", "CNY"),
        ] {
            if after_ws.starts_with(suf) {
                suffix_currency = Some((norm, ne + after_trim_off + suf.len()));
                break;
            }
        }
        if suffix_currency.is_none() {
            for (suf, norm) in [
                ("usd", "USD"),
                ("cny", "CNY"),
                ("rmb", "CNY"),
                ("eur", "EUR"),
                ("dollars", "USD"),
                ("dollar", "USD"),
                ("yuan", "CNY"),
            ] {
                if after_ws_lower.starts_with(suf) {
                    let end_pos = ne + after_trim_off + suf.len();
                    let next_is_alpha = text[end_pos..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphabetic());
                    if !next_is_alpha {
                        suffix_currency = Some((norm, end_pos));
                        break;
                    }
                }
            }
        }

        let resolved_currency = prefix_currency
            .or_else(|| suffix_currency.map(|(c, _)| c))
            .map(str::to_owned);
        let span_end = suffix_currency.map(|(_, e)| e).unwrap_or(ne);

        if resolved_currency.is_some()
            && let Some(amount_nanos) = parse_decimal_to_nanos_per_million(&raw_num)
        {
            out.push(MonetaryToken {
                start: span_start,
                end: span_end,
                amount_nanos,
                amount_display: format_grouped_amount(&raw_num),
                currency: resolved_currency,
            });
            i = span_end;
        } else {
            i = ne.max(i + ch.len_utf8());
        }
    }
    out
}

/// Detect account-level monthly minimum spend commitments (AH1 .98 / 262–265), e.g.:
/// - `"每月最低消费1000元"` (missing scope + post-discount basis -> draft only!)
/// - `"全账户每月折后不足1000元按1000元收取"` (threshold == charge -> valid!)
/// - `"全账户每月折后不足1000美元按500美元收取"` (threshold != charge -> MISMATCH, fail closed!)
fn detect_monthly_minimum_commitment(text: &str) -> Option<MonthlyMinimumHint> {
    let lower = text.to_ascii_lowercase();
    let markers = [
        "每月最低消费",
        "月最低消费",
        "最低消费",
        "每月保底消费",
        "月保底消费",
        "保底消费",
        "每月折后不足",
        "月折后不足",
        "折后不足",
        "每月不足",
        "monthly minimum spend",
        "minimum monthly spend",
        "monthly minimum",
        "minimum spend",
        "minimum commitment",
    ];
    let mut matched_pos: Option<(usize, usize)> = None;
    for marker in markers {
        if let Some(pos) = lower.find(marker) {
            matched_pos = Some((pos, marker.len()));
            break;
        }
    }
    let (pos, _len) = matched_pos?;

    // Isolate the exact sub-clause containing this minimum commitment marker.
    let seg_start = text[..pos]
        .char_indices()
        .rev()
        .find(|(_, c)| matches!(c, '，' | ',' | '。' | '；' | ';' | '\n'))
        .map(|(idx, c)| idx + c.len_utf8())
        .unwrap_or(0);
    let seg_end = text[pos..]
        .char_indices()
        .find(|(_, c)| matches!(c, '，' | ',' | '。' | '；' | ';' | '\n'))
        .map(|(idx, _)| pos + idx)
        .unwrap_or(text.len());
    let seg = &text[seg_start..seg_end];

    let seg_money: Vec<MonetaryToken> = scan_all_monetary_amounts(text)
        .into_iter()
        .filter(|tok| tok.start >= seg_start && tok.end <= seg_end)
        .collect();
    if seg_money.is_empty() {
        return None;
    }

    let first = &seg_money[0];
    let second = seg_money.get(1);
    let has_extra_money = seg_money.len() > 2;
    let threshold_charge_mismatch = has_extra_money
        || second.is_some_and(|s| {
            s.amount_nanos != first.amount_nanos
                || (first.currency.is_some()
                    && s.currency.is_some()
                    && first.currency != s.currency)
        });

    let has_account_scope = text.contains("全账户")
        || text.contains("整个账户")
        || text.contains("整账户")
        || text.contains("本账户")
        || text.contains("账户合并")
        || text.contains("账户合计")
        || lower.contains("entire account")
        || lower.contains("account-wide")
        || lower.contains("whole account")
        || lower.contains("across the account");
    let has_post_discount_basis = text.contains("折后")
        || text.contains("折扣后")
        || text.contains("按折后")
        || lower.contains("after discount")
        || lower.contains("discounted spend")
        || lower.contains("post-discount")
        || lower.contains("net spend");

    // If phrasing is "不足 X" without stating a matching payable amount (e.g. "折后不足1000元"
    // with no "按1000元收取"/"补足" and no "最低消费"/"保底"), treat payable basis as incomplete.
    let uses_shortfall_without_payable = seg.contains("不足")
        && second.is_none()
        && !seg.contains("最低消费")
        && !seg.contains("保底")
        && !seg.contains("补足");

    let matched_spans = if threshold_charge_mismatch {
        Vec::new()
    } else {
        seg_money.iter().map(|t| (t.start, t.end)).collect()
    };

    Some(MonthlyMinimumHint {
        amount_nanos: first.amount_nanos,
        amount_display: first.amount_display.clone(),
        currency: first.currency.clone(),
        charge_amount_nanos: second.map(|s| s.amount_nanos),
        charge_amount_display: second.map(|s| s.amount_display.clone()),
        charge_currency: second.and_then(|s| s.currency.clone()),
        threshold_charge_mismatch,
        has_account_scope,
        has_post_discount_basis: has_post_discount_basis && !uses_shortfall_without_payable,
        matched_spans,
    })
}

/// Structural fail-closed coverage guard (AB1 241–242 / AH1 .98):
/// inspects every sub-clause for commercial qualifiers, restrictions, thresholds, taxes,
/// or commitments that were NOT explicitly modeled in `parsed`. Any unrecognized restriction
/// blocks auto-activation so nothing is ever silently discarded into a simpler discount.
fn detect_unresolved_clause_restrictions(text: &str, parsed: &ParsedClause) -> Vec<String> {
    let mut unresolved = Vec::new();
    let qualifier_tokens_zh = [
        "最低", "保底", "限", "仅", "只", "满", "超过", "超出", "不足", "阶梯",
        "返点", "返佣", "返现", "税", "增值税", "代金券", "赠金", "预付", "起充",
        "充值", "条件", "前提", "否则", "违约", "罚", "低峰", "高峰", "时段",
    ];
    let qualifier_tokens_en = [
        "minimum", "commit", "rebate", "cashback", "credit", "tax", "vat",
        "tier", "cap", "overage", "excess", "unless", "except", "otherwise",
        "only ", "limited to", "off-peak", "peak hours", "for the first",
    ];

    for raw_seg in text.split(['，', ',', '；', ';', '。', '\n']) {
        let seg = raw_seg.trim();
        if seg.is_empty() {
            continue;
        }
        let seg_lower = seg.to_ascii_lowercase();
        let has_qualifier = qualifier_tokens_zh.iter().any(|tok| seg.contains(tok))
            || qualifier_tokens_en.iter().any(|tok| seg_lower.contains(tok));
        if !has_qualifier {
            continue;
        }

        // Check whether this exact sub-clause was already fully captured by a structured rule.
        // Never allow `explained_by_minimum` to mask unrelated restrictions (tax, rebate, fee,
        // peak-hour, penalty, quota, etc.) in the same sub-clause!
        let has_unrelated_restriction = [
            "税", "增值税", "返点", "返佣", "返现", "阶梯", "限额", "封顶", "超出", "超过",
            "低峰", "高峰", "时段", "否则", "违约", "罚", "代金券", "赠金", "预付", "起充",
            "充值", "另收", "加收", "满减", "消费满",
        ]
        .iter()
        .any(|tok| seg.contains(tok))
            || [
                "tax", "vat", "rebate", "cashback", "tier", "cap", "overage", "excess",
                "off-peak", "peak hours", "otherwise", "unless", "except",
            ]
            .iter()
            .any(|tok| seg_lower.contains(tok));
        let explained_by_minimum = parsed
            .monthly_minimum
            .as_ref()
            .is_some_and(|m| !m.threshold_charge_mismatch)
            && !has_unrelated_restriction
            && (seg.contains("最低")
                || seg.contains("保底")
                || seg.contains("折后不足")
                || seg.contains("每月不足")
                || seg_lower.contains("minimum"));
        let explained_by_duration = parsed.schedule.relative_duration.is_some()
            && (seg.contains("限前")
                || seg.contains("仅限前")
                || seg.contains("前")
                || seg.contains("有效期")
                || seg_lower.contains("first "));
        let explained_by_quota = parsed.limited_tier_label.is_some()
            && (seg.contains("只对")
                || seg.contains("仅对")
                || seg.contains("限额")
                || seg.contains("封顶")
                || seg_lower.contains("quota")
                || seg_lower.contains("cap")
                || seg_lower.contains("only for"));
        let explained_by_standard_text_scope = parsed.scope_kind.as_deref() == Some("standard_text")
            && (seg.contains("仅限标准文本") || seg.contains("只含标准文本"))
            && !seg.contains("最低")
            && !seg.contains("限前");
        let explained_by_zero_fee = seg.contains("无上游费用")
            || seg.contains("上游免费")
            || seg.contains("不收费")
            || seg_lower.contains("no upstream fee");

        if !(explained_by_minimum
            || explained_by_duration
            || explained_by_quota
            || explained_by_standard_text_scope
            || explained_by_zero_fee)
        {
            unresolved.push(seg.to_owned());
        }
    }
    unresolved
}

/// Optional inline selling-policy authorization submitted in the SAME confirmation
/// read-back when authorizing procurement terms (R1 172–173 / W1 209–210).
/// NEVER pre-checked or synthesized when omitted; enforces exact model list scope.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SellingAuthorizationInput {
    /// `"workspace"` or `"platform_standard"`
    pub scope_type: String,
    /// Workspace ID (`project_id`) when `scope_type = "workspace"` (server resolves organization_id).
    #[serde(default)]
    pub workspace_id: Option<Uuid>,
    /// Optional organization_id (validated against workspace if both supplied).
    #[serde(default)]
    pub organization_id: Option<Uuid>,
    /// `"models"` (required for workspace waivers/pass-through) or `"standard_text"` (only when explicitly consented).
    #[serde(default)]
    pub scope_kind: Option<String>,
    /// Exact canonical model IDs explicitly shown and consented to by the operator.
    #[serde(default)]
    pub models: Option<Vec<String>>,
    /// `"workspace_waiver"`, `"pass_through_verified_upstream"`, `"verified_publisher_list"`, or `"fixed_rate"`
    pub rule_kind: String,
    #[serde(default)]
    pub prompt_rate_per_million: Option<String>,
    #[serde(default)]
    pub completion_rate_per_million: Option<String>,
    #[serde(default)]
    pub statement_summary: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProcurementTermsInput {
    #[serde(default)]
    pub clause_text: String,
    /// Optional target credential ID when multiple keys exist under one provider
    /// without server-verified shared account ownership (P1 / I1 .45 / AC1 246).
    #[serde(default)]
    pub vendor_id: Option<Uuid>,
    #[serde(default)]
    pub basis_kind: Option<String>,
    #[serde(default)]
    pub currency: Option<String>,
    #[serde(default)]
    pub discount_bps: Option<i32>,
    #[serde(default)]
    pub prompt_rate_per_million: Option<String>,
    #[serde(default)]
    pub completion_rate_per_million: Option<String>,
    #[serde(default)]
    pub cached_prompt_rate_per_million: Option<String>,
    /// Explicit contract scope kind (`"standard_text"`, `"models"`, `"family"`, `"all_discovered_account"`).
    #[serde(default)]
    pub scope_kind: Option<String>,
    /// Optional explicit model list when `scope_kind = "models"`.
    #[serde(default)]
    pub models: Option<Vec<String>>,
    /// Optional explicit model exclusions.
    #[serde(default)]
    pub exclude_models: Option<Vec<String>>,
    /// Explicit `"floating"` or `"fixed"`; remains `"unspecified"` if omitted.
    #[serde(default)]
    pub pricing_mode: Option<String>,
    #[serde(default)]
    pub effective_from: Option<String>,
    #[serde(default)]
    pub effective_until: Option<String>,
    #[serde(default)]
    pub source_timezone: Option<String>,
    /// Optional stale-preview guard from `preview_terms` (AB1 / AC1 246).
    #[serde(default)]
    pub expected_preview_digest: Option<String>,
    /// Optional credential revision guard so key rotation invalidates stale drafts (AC1 246).
    #[serde(default)]
    pub expected_credential_version: Option<i64>,
    /// Optional prior active agreement version guard against concurrent writes (AC1 246).
    #[serde(default)]
    pub expected_prior_term_version: Option<i64>,
    /// Optional single-confirmation selling policy authorized in the same read-back (R1 172–173).
    #[serde(default)]
    pub selling_authorization: Option<SellingAuthorizationInput>,
    /// When true, store incomplete/unresolved terms strictly as a durable `status = 'draft'`
    /// without activating or superseding any current/scheduled agreement (AH1 .98 / 262–263).
    #[serde(default)]
    pub save_as_draft: Option<bool>,
}

struct ResolvedTermsDraft {
    target_key: Option<ProviderKeyAccountRow>,
    prior_active_term_version: Option<i64>,
    current_active_agreement: Option<Value>,
    account_scope_key: String,
    account_verified: bool,
    scope_key: String,
    model_scope: Value,
    basis_kind: Option<String>,
    currency: String,
    discount_bps: Option<i32>,
    payable_bps_preview: Option<i32>,
    fixed_prompt_rate: Option<i64>,
    fixed_completion_rate: Option<i64>,
    fixed_cached_prompt_rate: Option<i64>,
    pricing_mode: String,
    source_timezone: String,
    resolved_effective_from: Option<String>,
    resolved_effective_local_date: Option<String>,
    effective_from_is_future: bool,
    resolved_effective_until: Option<String>,
    resolved_effective_until_inclusive_date: Option<String>,
    monthly_minimum_spend_nanos: Option<i64>,
    monthly_minimum_currency: Option<String>,
    monthly_minimum_basis: Option<String>,
    unresolved_qualifiers: Vec<String>,
    unknown_cost_acknowledged: bool,
    can_save_draft: bool,
    missing_facts: Vec<Value>,
    reference_status: &'static str,
    covered_models: Vec<Value>,
    readback: Value,
    preview_digest: String,
    ready_to_authorize: bool,
}

#[allow(clippy::too_many_arguments)]
fn compute_preview_digest(
    provider_id: Uuid,
    target_key: Option<&ProviderKeyAccountRow>,
    prior_active_term_version: Option<i64>,
    account_scope_key: &str,
    scope_key: &str,
    basis_kind: Option<&str>,
    currency: &str,
    discount_bps: Option<i32>,
    fixed_prompt_rate: Option<i64>,
    fixed_completion_rate: Option<i64>,
    fixed_cached_prompt_rate: Option<i64>,
    pricing_mode: &str,
    effective_from: Option<&str>,
    effective_until: Option<&str>,
    source_timezone: &str,
    clause_text: &str,
    readback: &Value,
) -> String {
    let payload = json!({
        "provider_id": provider_id,
        "vendor_id": target_key.map(|k| k.vendor_id),
        "credential_version": target_key.map(|k| k.credential_version),
        "key_enabled": target_key.map(|k| k.enabled),
        "prior_active_term_version": prior_active_term_version,
        "account_scope_key": account_scope_key,
        "scope_key": scope_key,
        "basis_kind": basis_kind,
        "currency": currency,
        "discount_bps": discount_bps,
        "fixed_prompt_rate": fixed_prompt_rate,
        "fixed_completion_rate": fixed_completion_rate,
        "fixed_cached_prompt_rate": fixed_cached_prompt_rate,
        "pricing_mode": pricing_mode,
        "effective_from": effective_from,
        "effective_until": effective_until,
        "source_timezone": source_timezone,
        "clause_text": clause_text.trim(),
        "dimension_rates": readback.get("dimension_rates"),
        "rebate_hint": readback.get("rebate_hint"),
        "non_binding_kind": readback.get("non_binding_kind"),
        "monthly_minimum": readback.get("monthly_minimum"),
        "unresolved_qualifiers": readback.get("unresolved_qualifiers"),
    });
    format!("{:x}", Sha256::digest(payload.to_string().as_bytes()))
}

async fn resolve_terms_draft(
    state: &AppState,
    provider_id: Uuid,
    input: &ProcurementTermsInput,
) -> Result<(ResolvedTermsDraft, Vec<ProviderDiscoveredModelForTerms>), ApiError> {
    let parsed = parse_procurement_clause(&input.clause_text);
    let platform_currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?
        .unwrap_or_else(|| "USD".to_owned());

    let currency = input
        .currency
        .as_deref()
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| s.len() == 3 && s.bytes().all(|b| b.is_ascii_uppercase()))
        .or(parsed.currency)
        .unwrap_or_else(|| platform_currency.clone());

    let fixed_prompt_rate = input
        .prompt_rate_per_million
        .as_deref()
        .and_then(parse_decimal_to_nanos_per_million)
        .or(parsed.fixed_prompt_rate);
    let fixed_completion_rate = input
        .completion_rate_per_million
        .as_deref()
        .and_then(parse_decimal_to_nanos_per_million)
        .or(parsed.fixed_completion_rate);
    let fixed_cached_prompt_rate = input
        .cached_prompt_rate_per_million
        .as_deref()
        .and_then(parse_decimal_to_nanos_per_million)
        .or(parsed.fixed_cached_prompt_rate);

    let clause_blocks_activation = parsed.unknown_cost_acknowledged
        || parsed.non_binding_kind.is_some()
        || !parsed.dimension_rates.is_empty()
        || parsed.rebate_hint.is_some()
        || !parsed.clause_issues.is_empty();

    let basis_kind = if clause_blocks_activation {
        None
    } else {
        input
            .basis_kind
            .clone()
            .or(parsed.basis_kind)
            .or_else(|| {
                if fixed_prompt_rate.is_some() || fixed_completion_rate.is_some() {
                    Some("fixed_net_rate".to_owned())
                } else {
                    None
                }
            })
    };

    let discount_bps = if clause_blocks_activation
        || matches!(
            basis_kind.as_deref(),
            Some("fixed_net_rate" | "internal_operating")
        ) {
        None
    } else {
        input.discount_bps.or(parsed.discount_bps)
    };
    let payable_bps_preview = if !parsed.dimension_rates.is_empty()
        || parsed.non_binding_kind == Some("historical_current_unknown")
    {
        None
    } else {
        discount_bps.or(parsed.payable_bps_preview)
    };

    // Never silently assume `floating` if neither the clause nor the caller stated it!
    let pricing_mode = input
        .pricing_mode
        .as_deref()
        .filter(|m| matches!(*m, "unspecified" | "floating" | "fixed"))
        .map(str::to_owned)
        .or(parsed.pricing_mode)
        .unwrap_or_else(|| "unspecified".to_owned());

    let source_timezone = input
        .source_timezone
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64)
        .unwrap_or("UTC")
        .to_owned();

    let all_vendors = state
        .store
        .provider_vendor_accounts(provider_id)
        .await
        .map_err(ApiError::from_store)?;
    let enabled_vendors: Vec<ProviderKeyAccountRow> = all_vendors
        .iter()
        .filter(|k| k.enabled)
        .cloned()
        .collect();
    let discovered_all = state
        .store
        .provider_discovered_models_for_terms(provider_id)
        .await
        .map_err(ApiError::from_store)?;

    let mut missing_facts: Vec<Value> = Vec::new();
    for issue in &parsed.clause_issues {
        missing_facts.push(json!({
            "field": "clause_text",
            "code": issue.code,
            "message": issue.message_en,
            "message_en": issue.message_en,
            "message_zh": issue.message_zh,
        }));
    }

    // AF1 253–254 & End dates: Resolve relative/explicit START and END boundaries against the
    // PostgreSQL server clock and agreement timezone (including Dec -> Jan/Feb year rollover).
    // Never invent a January start for "下月底结束", and never move a future start to today!
    let mut resolved_effective_from = input.effective_from.clone();
    let mut resolved_effective_local_date: Option<String> = None;
    let mut effective_from_is_future = false;
    let mut resolved_effective_until = input.effective_until.clone();
    let mut resolved_effective_until_inclusive_date: Option<String> = None;
    let mut period_label_zh: Option<String> = None;
    let mut period_label_en: Option<String> = None;

    // AH1 264–265: Explicit bounded calendar month range ("2027年1月至3月" / "Jan–Mar 2027").
    if let Some(ref mr) = parsed.schedule.month_range
        && resolved_effective_from.is_none()
        && resolved_effective_until.is_none()
        && let Some((start_utc, start_local, end_excl_utc, end_incl_local)) = state
            .store
            .resolve_month_range_in_timezone(mr.year, mr.start_month, mr.end_month, &source_timezone)
            .await
            .map_err(ApiError::from_store)?
    {
        resolved_effective_from = Some(start_utc.clone());
        resolved_effective_local_date = Some(start_local);
        resolved_effective_until = Some(end_excl_utc);
        resolved_effective_until_inclusive_date = Some(end_incl_local);
        if let Some(ms) = niu_storage::parse_rfc3339_ms_public(&start_utc) {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            effective_from_is_future = ms > now_ms;
        }
        period_label_zh = Some(if mr.start_month == mr.end_month {
            format!("{} 年 {} 月", mr.year, mr.start_month)
        } else {
            format!("{} 年 {} 至 {} 月", mr.year, mr.start_month, mr.end_month)
        });
        period_label_en = Some(if mr.start_month == mr.end_month {
            format!("{:04}-{:02}", mr.year, mr.start_month)
        } else {
            format!("{:04}-{:02} to {:04}-{:02}", mr.year, mr.start_month, mr.year, mr.end_month)
        });
    }

    if resolved_effective_from.is_none() {
        match &parsed.schedule.start {
            Some(StartScheduleHint::NextMonthStart) => {
                let (utc_iso, local_date) = state
                    .store
                    .resolve_next_month_start_in_timezone(&source_timezone)
                    .await
                    .map_err(ApiError::from_store)?;
                resolved_effective_from = Some(utc_iso);
                resolved_effective_local_date = Some(local_date);
                effective_from_is_future = true;
            }
            Some(StartScheduleHint::ExplicitDate(yyyy_mm_dd)) => {
                if let Some((utc_iso, is_future)) = state
                    .store
                    .resolve_calendar_date_in_timezone(yyyy_mm_dd, &source_timezone)
                    .await
                    .map_err(ApiError::from_store)?
                {
                    resolved_effective_from = Some(utc_iso);
                    resolved_effective_local_date = Some(yyyy_mm_dd.clone());
                    effective_from_is_future = is_future;
                } else {
                    missing_facts.push(json!({
                        "field": "effective_from",
                        "code": "effective_date_not_applied",
                        "message": "Could not verify the specified start date; confirm the exact calendar date.",
                        "message_en": "Could not verify the specified start date; confirm the exact calendar date.",
                        "message_zh": "无法识别条款中的生效日期，请核对具体年月日后再保存。",
                    }));
                }
            }
            Some(StartScheduleHint::AmbiguousFuture)
                if !parsed
                    .clause_issues
                    .iter()
                    .any(|i| i.code == "multi_rate_or_multi_period_clause") =>
            {
                missing_facts.push(json!({
                    "field": "effective_from",
                    "code": "effective_date_not_applied",
                    "message": "Specify the exact effective date so a future rate does not start immediately.",
                    "message_en": "Specify the exact effective date so a future rate does not start immediately.",
                    "message_zh": "检测到未来生效时间，请写明具体生效日期（如 2027 年 1 月 1 日），系统不会让未来条款立即生效。",
                }));
            }
            Some(StartScheduleHint::AmbiguousFuture) | None => {}
        }
    } else if let Some(ref explicit_from) = resolved_effective_from {
        if parsed.schedule.start == Some(StartScheduleHint::NextMonthStart) {
            let (current_next_month_utc, _) = state
                .store
                .resolve_next_month_start_in_timezone(&source_timezone)
                .await
                .map_err(ApiError::from_store)?;
            if explicit_from.trim() != current_next_month_utc {
                return Err(ApiError::conflict_message(
                    "The calendar boundary crossed while reviewing this scheduled agreement. Review the updated start date before confirming.",
                ));
            }
        }
        if let Some(date_prefix) = explicit_from.get(0..10) {
            resolved_effective_local_date = Some(date_prefix.to_owned());
        }
        if let Some(ms) = niu_storage::parse_rfc3339_ms_public(explicit_from) {
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            effective_from_is_future = ms > now_ms;
        }
    }

    // Resolve END boundary (stored as exclusive `effective_until`, displayed as inclusive last day).
    if resolved_effective_until.is_none() {
        match &parsed.schedule.end {
            Some(EndScheduleHint::ThisMonthEndInclusive) => {
                let (excl_utc, incl_date) = state
                    .store
                    .resolve_month_end_exclusive_in_timezone(0, &source_timezone)
                    .await
                    .map_err(ApiError::from_store)?;
                resolved_effective_until = Some(excl_utc);
                resolved_effective_until_inclusive_date = Some(incl_date);
            }
            Some(EndScheduleHint::NextMonthEndInclusive) => {
                let (excl_utc, incl_date) = state
                    .store
                    .resolve_month_end_exclusive_in_timezone(1, &source_timezone)
                    .await
                    .map_err(ApiError::from_store)?;
                resolved_effective_until = Some(excl_utc);
                resolved_effective_until_inclusive_date = Some(incl_date);
            }
            Some(EndScheduleHint::ExplicitDate { date, inclusive }) => {
                if let Some((excl_utc, incl_date, is_future)) = state
                    .store
                    .resolve_calendar_end_date_in_timezone(date, *inclusive, &source_timezone)
                    .await
                    .map_err(ApiError::from_store)?
                {
                    if !is_future {
                        missing_facts.push(json!({
                            "field": "effective_until",
                            "code": "effective_end_in_past",
                            "message": "The specified end date is already in the past; verify the exact applicable period.",
                            "message_en": "The specified end date is already in the past; verify the exact applicable period.",
                            "message_zh": "条款中的结束日期已早于当前时间，请核对具体适用期限。",
                        }));
                    } else {
                        resolved_effective_until = Some(excl_utc);
                        resolved_effective_until_inclusive_date = Some(incl_date);
                    }
                } else {
                    missing_facts.push(json!({
                        "field": "effective_until",
                        "code": "effective_period_unresolved",
                        "message": "Could not resolve the specified end date; confirm the exact calendar date.",
                        "message_en": "Could not resolve the specified end date; confirm the exact calendar date.",
                        "message_zh": "无法识别条款中的结束日期，请写明具体年月日后再保存。",
                    }));
                }
            }
            Some(EndScheduleHint::AmbiguousEnd) => {
                missing_facts.push(json!({
                    "field": "effective_until",
                    "code": "effective_period_unresolved",
                    "message": "Specify the exact end date so the applicable period is clear.",
                    "message_en": "Specify the exact end date so the applicable period is clear.",
                    "message_zh": "请写明具体结束日期（例如 2027 年 1 月 31 日），以便准确确定适用期限。",
                }));
            }
            None => {}
        }
    } else if let Some(ref explicit_until) = resolved_effective_until {
        // Carry rollover check when caller passed preview's resolved exclusive `effective_until`
        let expected_relative_end = match &parsed.schedule.end {
            Some(EndScheduleHint::ThisMonthEndInclusive) => Some(
                state
                    .store
                    .resolve_month_end_exclusive_in_timezone(0, &source_timezone)
                    .await
                    .map_err(ApiError::from_store)?,
            ),
            Some(EndScheduleHint::NextMonthEndInclusive) => Some(
                state
                    .store
                    .resolve_month_end_exclusive_in_timezone(1, &source_timezone)
                    .await
                    .map_err(ApiError::from_store)?,
            ),
            _ => None,
        };
        if let Some((expected_excl, incl_date)) = expected_relative_end {
            if explicit_until.trim() != expected_excl {
                return Err(ApiError::conflict_message(
                    "The calendar boundary crossed while reviewing this bounded agreement. Review the updated end date before confirming.",
                ));
            }
            resolved_effective_until_inclusive_date = Some(incl_date);
        } else if let Some(date_prefix) = explicit_until.get(0..10)
            && let Some((_, incl_date, _)) = state
                .store
                .resolve_calendar_end_date_in_timezone(date_prefix, false, &source_timezone)
                .await
                .map_err(ApiError::from_store)?
        {
            resolved_effective_until_inclusive_date = Some(incl_date);
        }
    }

    // Validate bounded period ordering when both start and end exist!
    if let (Some(from_iso), Some(until_iso)) = (&resolved_effective_from, &resolved_effective_until)
        && let (Some(f_ms), Some(u_ms)) = (
            niu_storage::parse_rfc3339_ms_public(from_iso),
            niu_storage::parse_rfc3339_ms_public(until_iso),
        )
        && f_ms >= u_ms
    {
        missing_facts.push(json!({
            "field": "effective_until",
            "code": "effective_period_invalid",
            "message": "The end date must be after the start date.",
            "message_en": "The end date must be after the start date.",
            "message_zh": "结束日期必须晚于生效日期，请核对适用期限。",
        }));
    }

    // Server-derived account scope ONLY using persisted `key_ordinal`, `credential_version`,
    // and `created_at` — NEVER guessing from list position, enabled count, suffix, or `discovered.first()` (AC1 243/246).
    let (target_key, account_scope_key, account_verified) =
        if let Some(requested_vid) = input.vendor_id {
            if let Some(key) = all_vendors.iter().find(|k| k.vendor_id == requested_vid) {
                let (scope, verified) =
                    vendor_account_scope_key(key.vendor_id, key.credential_version, None);
                if !key.enabled {
                    missing_facts.push(json!({
                        "field": "vendor_id",
                        "code": "target_credential_paused",
                        "message": "This API key is currently paused. Resume it before applying new active procurement terms.",
                        "message_en": "This API key is currently paused. Resume it before applying new active procurement terms.",
                        "message_zh": "该 API 密钥当前已暂停，暂不可变更为生效采购约定；如需修改请先恢复或核对状态。",
                    }));
                }
                (Some(key.clone()), scope, verified)
            } else {
                missing_facts.push(json!({
                    "field": "vendor_id",
                    "code": "target_credential_not_found",
                    "message": "The selected API key does not belong to this provider.",
                    "message_en": "The selected API key does not belong to this provider.",
                    "message_zh": "所选 API 密钥不属于当前供应商，请刷新后重试。",
                }));
                (None, format!("provider:{provider_id}:unassigned"), false)
            }
        } else if enabled_vendors.len() == 1 {
            let key = &enabled_vendors[0];
            let (scope, verified) =
                vendor_account_scope_key(key.vendor_id, key.credential_version, None);
            (Some(key.clone()), scope, verified)
        } else if enabled_vendors.len() > 1 {
            missing_facts.push(json!({
                "field": "vendor_id",
                "code": "multiple_unverified_accounts",
                "message": "Multiple keys exist under this provider without verified shared account ownership; select the key this agreement applies to.",
                "message_en": "Multiple keys exist under this provider without verified shared account ownership; select the key this agreement applies to.",
                "message_zh": "当前供应商下有多把未合并归属的密钥，请先明确该约定对应的具体密钥。",
            }));
            (None, format!("provider:{provider_id}:ambiguous"), false)
        } else {
            missing_facts.push(json!({
                "field": "vendor_id",
                "code": "no_active_credential",
                "message": "Connect and enable an API key before attaching procurement terms.",
                "message_en": "Connect and enable an API key before attaching procurement terms.",
                "message_zh": "请先接入并启用可用的 API 密钥后再保存采购约定。",
            }));
            (None, format!("provider:{provider_id}:unassigned"), false)
        };

    // BY1 (.166, 454–455): Resolve exact account, credential, and effective version FIRST,
    // then filter strictly to that target credential's current revision and deduplicate by
    // canonical model ID (case-insensitive). NEVER borrow sibling keys' discovered models or
    // silently broaden scope when the target key's coverage is unknown!
    let discovered: Vec<_> = if let Some(ref key) = target_key {
        let mut seen = BTreeSet::new();
        discovered_all
            .into_iter()
            .filter(|m| {
                m.vendor_id == key.vendor_id
                    && m.credential_version == key.credential_version
                    && seen.insert(m.canonical_model_id.to_ascii_lowercase())
            })
            .collect()
    } else {
        Vec::new()
    };

    // Build explicit contract scope WITHOUT conflating "标准文本" with all discovered models!
    let resolved_scope_kind = input
        .scope_kind
        .as_deref()
        .or(parsed.scope_kind.as_deref())
        .or_else(|| {
            if input.models.as_ref().is_some_and(|m| !m.is_empty()) {
                Some("models")
            } else {
                None
            }
        });

    let exclude_models = input.exclude_models.clone().unwrap_or_default();
    let (scope_key, model_scope) = match resolved_scope_kind {
        Some("standard_text") => (
            "modality:standard_text".to_owned(),
            json!({
                "kind": "standard_text",
                "exclude_models": exclude_models,
                "exclude_clauses": parsed.exclude_clauses,
            }),
        ),
        Some("models") => {
            let mut sorted: Vec<String> = input
                .models
                .clone()
                .unwrap_or_default()
                .into_iter()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            sorted.sort();
            sorted.dedup();
            let digest = if sorted.len() == 1 {
                format!("model:{}", sorted[0])
            } else {
                let hash = format!("{:x}", Sha256::digest(sorted.join(",").as_bytes()));
                format!("models:{}", &hash[..16])
            };
            (
                digest,
                json!({
                    "kind": "models",
                    "models": sorted,
                    "exclude_models": exclude_models,
                }),
            )
        }
        _ => {
            let mut sorted: Vec<String> = discovered
                .iter()
                .map(|m| m.canonical_model_id.clone())
                .collect();
            sorted.sort();
            sorted.dedup();
            if sorted.is_empty() {
                (
                    "modality:standard_text".to_owned(),
                    json!({ "kind": "standard_text", "exclude_models": exclude_models }),
                )
            } else {
                let digest = if sorted.len() == 1 {
                    format!("model:{}", sorted[0])
                } else {
                    let hash = format!("{:x}", Sha256::digest(sorted.join(",").as_bytes()));
                    format!("models:{}", &hash[..16])
                };
                (
                    digest,
                    json!({
                        "kind": "models",
                        "models": sorted,
                        "exclude_models": exclude_models,
                    }),
                )
            }
        }
    };

    // Validate contract completeness WITHOUT forcing operators to convert discounts into per-model rates!
    let reference_status = if parsed.unknown_cost_acknowledged {
        "unknown_cost_acknowledged"
    } else if !parsed.clause_issues.is_empty() {
        "needs_clarification"
    } else {
        match basis_kind.as_deref() {
            None => {
                missing_facts.push(json!({
                    "field": "procurement_basis",
                    "code": "missing_procurement_basis",
                    "message": "Describe your agreed discount off official list price (e.g. 20% off official list) or explicit per-1M input/output procurement rates.",
                    "message_en": "Describe your agreed discount off official list price (e.g. 20% off official list) or explicit per-1M input/output procurement rates.",
                    "message_zh": "请用自然语言说明采购约定（如“按官方价下浮 20%”、“这台自建服务不收取费用”或每百万输入/输出单价）。",
                }));
                "missing_basis"
            }
            Some("fixed_net_rate" | "internal_operating") => {
                if fixed_prompt_rate.is_none() {
                    missing_facts.push(json!({
                        "field": "prompt_rate",
                        "code": "missing_prompt_rate",
                        "message": "Specify the input procurement rate per 1M tokens.",
                        "message_en": "Specify the input procurement rate per 1M tokens.",
                        "message_zh": "请补充每百万输入 Token 的采购单价。",
                    }));
                }
                if fixed_completion_rate.is_none() {
                    missing_facts.push(json!({
                        "field": "completion_rate",
                        "code": "missing_completion_rate",
                        "message": "Specify the output procurement rate per 1M tokens (or state output is free).",
                        "message_en": "Specify the output procurement rate per 1M tokens (or state output is free).",
                        "message_zh": "请补充每百万输出 Token 的采购单价（或说明输出不计费）。",
                    }));
                }
                "direct_net_rates"
            }
            Some("discount_off_official" | "official_list") => {
                if let Some(bps) = discount_bps {
                    if !(1..=10000).contains(&bps) {
                        missing_facts.push(json!({
                            "field": "discount_bps",
                            "code": if bps > 10000 { "surcharge_above_official_unsupported" } else { "discount_out_of_range" },
                            "message": "Discount percentage must be between 0.01% and 100% of official list price.",
                            "message_en": "Discount percentage must be between 0.01% and 100% of official list price.",
                            "message_zh": "采购比例需在官方价的 0.01% 至 100% 之间。",
                        }));
                        "needs_clarification"
                    } else {
                        // Valid official-list discount agreement saves independently! Missing official
                        // reference price sheets are resolved automatically in the background while
                        // keeping valid existing supply unaffected (I1 .45 / AB1 240).
                        "official_reference_pending_background"
                    }
                } else {
                    missing_facts.push(json!({
                        "field": "discount_bps",
                        "code": "missing_discount_factor",
                        "message": "Specify the agreed percentage of official list price.",
                        "message_en": "Specify the agreed percentage of official list price.",
                        "message_zh": "请明确按官方价结算的比例。",
                    }));
                    "missing_basis"
                }
            }
            Some(_) => {
                missing_facts.push(json!({
                    "field": "basis_kind",
                    "code": "invalid_basis_kind",
                    "message": "Unsupported procurement basis type.",
                    "message_en": "Unsupported procurement basis type.",
                    "message_zh": "暂不支持该采购计价类型。",
                }));
                "missing_basis"
            }
        }
    };

    // Read current highest active agreement version for this exact `(account_scope_key, scope_key)`
    // so concurrent edits are detected safely without reassigning the draft (AC1 246).
    let existing_terms = state
        .store
        .list_provider_procurement_terms(provider_id)
        .await
        .map_err(ApiError::from_store)?;
    let matching_active_terms: Vec<_> = existing_terms
        .iter()
        .filter(|t| {
            t.account_scope_key == account_scope_key
                && t.scope_key == scope_key
                && t.status == "active"
        })
        .collect();
    let prior_active_term_version = matching_active_terms.iter().map(|t| t.version).max();
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let current_active_term = matching_active_terms
        .iter()
        .copied()
        .filter(|t| {
            let from_ok = niu_storage::parse_rfc3339_ms_public(&t.effective_from)
                .is_none_or(|ms| ms <= now_ms);
            let until_ok = t
                .effective_until
                .as_deref()
                .and_then(niu_storage::parse_rfc3339_ms_public)
                .is_none_or(|ms| ms > now_ms);
            from_ok && until_ok
        })
        .max_by_key(|t| t.version)
        .or_else(|| matching_active_terms.iter().copied().max_by_key(|t| t.version));
    let current_active_agreement = current_active_term.map(|t| {
        json!({
            "id": t.id,
            "version": t.version,
            "account_scope_key": t.account_scope_key,
            "scope_key": t.scope_key,
            "basis_kind": t.basis_kind,
            "currency": t.currency,
            "discount_bps": t.discount_bps,
            "zhe_label_zh": t.discount_bps.and_then(format_bps_zhe_zh),
            "payable_percent": t.discount_bps.map(format_bps_percent),
            "example_payable": t.discount_bps.map(format_bps_percent),
            "fixed_prompt_rate_nanos": t.fixed_prompt_rate.map(|v| v.to_string()),
            "fixed_completion_rate_nanos": t.fixed_completion_rate.map(|v| v.to_string()),
            "fixed_cached_prompt_rate_nanos": t.fixed_cached_prompt_rate.map(|v| v.to_string()),
            "fixed_prompt_per_million": t.fixed_prompt_rate.map(format_nanos_per_million),
            "fixed_completion_per_million": t.fixed_completion_rate.map(format_nanos_per_million),
            "pricing_mode": t.pricing_mode,
            "effective_from": t.effective_from,
            "effective_until": t.effective_until,
            "source_timezone": t.source_timezone,
            "clause_text": t.clause_text,
            "monthly_minimum_spend_nanos": t.monthly_minimum_spend_nanos.map(|v| v.to_string()),
            "monthly_minimum_currency": t.monthly_minimum_currency,
            "monthly_minimum_basis": t.monthly_minimum_basis,
            "unresolved_qualifiers": t.unresolved_qualifiers,
            "model_scope": t.model_scope,
            "created_at": t.created_at,
        })
    });

    // AH1 264–265: Independently detect whether an existing open-ended (or longer) active
    // baseline will automatically resume after this bounded exception ends — NEVER invent one!
    let resumed_baseline = if let (Some(from_iso), Some(until_iso)) =
        (&resolved_effective_from, &resolved_effective_until)
        && let (Some(f_ms), Some(u_ms)) = (
            niu_storage::parse_rfc3339_ms_public(from_iso),
            niu_storage::parse_rfc3339_ms_public(until_iso),
        ) {
        existing_terms
            .iter()
            .filter(|t| {
                t.account_scope_key == account_scope_key
                    && t.scope_key == scope_key
                    && t.status == "active"
                    && niu_storage::parse_rfc3339_ms_public(&t.effective_from)
                        .is_some_and(|tf| tf < f_ms)
                    && t.effective_until
                        .as_deref()
                        .and_then(niu_storage::parse_rfc3339_ms_public)
                        .is_none_or(|tu| tu > u_ms)
            })
            .max_by_key(|t| t.version)
            .map(|t| {
                json!({
                    "term_id": t.id,
                    "version": t.version,
                    "basis_kind": t.basis_kind,
                    "discount_bps": t.discount_bps,
                    "zhe_label_zh": t.discount_bps.and_then(format_bps_zhe_zh),
                    "payable_percent": t.discount_bps.map(format_bps_percent),
                    "resumes_at": until_iso,
                })
            })
    } else {
        None
    };

    let monthly_minimum_spend_nanos = parsed
        .monthly_minimum
        .as_ref()
        .filter(|m| !m.threshold_charge_mismatch)
        .map(|m| m.amount_nanos);
    let monthly_minimum_currency = parsed
        .monthly_minimum
        .as_ref()
        .filter(|m| !m.threshold_charge_mismatch)
        .map(|m| m.currency.clone().unwrap_or_else(|| currency.clone()));
    let monthly_minimum_basis = parsed.monthly_minimum.as_ref().and_then(|m| {
        (!m.threshold_charge_mismatch && m.has_account_scope && m.has_post_discount_basis)
            .then(|| "post_discount_account_aggregate".to_owned())
    });

    let mut covered_models = Vec::new();
    for m in &discovered {
        let matches_scope = niu_storage::term_scope_match_rank(
            &model_scope,
            &m.canonical_model_id,
            &m.upstream_model,
            true,
        ) > 0;
        if !matches_scope {
            continue;
        }
        let existing_retail_preserved =
            m.existing_retail_prompt_rate.is_some() && m.existing_retail_completion_rate.is_some();
        covered_models.push(json!({
            "canonical_model_id": m.canonical_model_id,
            "upstream_model": m.upstream_model,
            "display_name": m.display_name,
            "currency": currency,
            "procurement_prompt_rate_nanos": fixed_prompt_rate.map(|v| v.to_string()),
            "procurement_completion_rate_nanos": fixed_completion_rate.map(|v| v.to_string()),
            "procurement_prompt_per_million": fixed_prompt_rate.map(format_nanos_per_million),
            "procurement_completion_per_million": fixed_completion_rate.map(format_nanos_per_million),
            "discount_bps": discount_bps,
            "existing_retail_preserved": existing_retail_preserved,
            "existing_retail_currency": m.existing_retail_currency,
            "existing_retail_prompt_per_million": m.existing_retail_prompt_rate.map(format_nanos_per_million),
            "existing_retail_completion_per_million": m.existing_retail_completion_rate.map(format_nanos_per_million),
        }));
    }

    let first_issue = missing_facts.first();
    let clarification_en = first_issue
        .and_then(|v| v.get("message_en").or_else(|| v.get("message")))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let clarification_zh = first_issue
        .and_then(|v| v.get("message_zh").or_else(|| v.get("message")))
        .and_then(Value::as_str)
        .map(str::to_owned);

    let has_scheduled_check = discovered.iter().any(|m| {
        matches!(
            m.stage.as_str(),
            "discovered" | "checking_pricing" | "verifying"
        )
    });

    let readback = json!({
        "payable_bps": payable_bps_preview,
        "payable_percent": payable_bps_preview.map(format_bps_percent),
        "zhe_label_zh": payable_bps_preview.and_then(format_bps_zhe_zh),
        "example_base": "100",
        "example_payable": payable_bps_preview.map(format_bps_percent),
        "currency": currency,
        "reference_lookup_status": reference_status,
        "unknown_cost_acknowledged": parsed.unknown_cost_acknowledged,
        "non_binding_kind": parsed.non_binding_kind,
        "historical_rate_bps": parsed.historical_rate_bps,
        "historical_rate_percent": parsed.historical_rate_bps.map(format_bps_percent),
        "historical_rate_zhe_zh": parsed.historical_rate_bps.and_then(format_bps_zhe_zh),
        "historical_period_zh": parsed.historical_period_zh,
        "historical_period_en": parsed.historical_period_en,
        "dimension_rates": parsed.dimension_rates,
        "rebate_hint": parsed.rebate_hint,
        "has_scheduled_check": has_scheduled_check,
        "effective_from": resolved_effective_from,
        "effective_local_date": resolved_effective_local_date,
        "effective_from_is_future": effective_from_is_future,
        "effective_until": resolved_effective_until,
        "effective_until_inclusive_local_date": resolved_effective_until_inclusive_date,
        "period_label_zh": period_label_zh,
        "period_label_en": period_label_en,
        "relative_duration": parsed.schedule.relative_duration,
        "monthly_minimum": parsed.monthly_minimum.as_ref().map(|m| json!({
            "amount_nanos": if m.threshold_charge_mismatch { None } else { Some(m.amount_nanos.to_string()) },
            "amount_display": m.amount_display,
            "currency": m.currency.clone().unwrap_or_else(|| currency.clone()),
            "charge_amount_display": m.charge_amount_display,
            "charge_currency": m.charge_currency.clone().or_else(|| m.currency.clone()).unwrap_or_else(|| currency.clone()),
            "threshold_charge_mismatch": m.threshold_charge_mismatch,
            "has_account_scope": m.has_account_scope,
            "has_post_discount_basis": m.has_post_discount_basis,
            "basis": if !m.threshold_charge_mismatch && m.has_account_scope && m.has_post_discount_basis {
                Some("post_discount_account_aggregate")
            } else {
                None
            },
        })),
        "resumed_baseline": resumed_baseline,
        "unresolved_qualifiers": parsed.unresolved_qualifiers,
        "has_prior_active_agreement": prior_active_term_version.is_some(),
        "limited_tier_label": parsed.limited_tier_label,
        "addon_fee_breakdown": parsed.addon_fee_breakdown,
        "clarification_en": clarification_en,
        "clarification_zh": clarification_zh,
    });

    let preview_digest = compute_preview_digest(
        provider_id,
        target_key.as_ref(),
        prior_active_term_version,
        &account_scope_key,
        &scope_key,
        basis_kind.as_deref(),
        &currency,
        discount_bps,
        fixed_prompt_rate,
        fixed_completion_rate,
        fixed_cached_prompt_rate,
        &pricing_mode,
        resolved_effective_from.as_deref(),
        resolved_effective_until.as_deref(),
        &source_timezone,
        &input.clause_text,
        &readback,
    );

    let ready_to_authorize = !parsed.unknown_cost_acknowledged && missing_facts.is_empty();
    // AL1 277 & AR1 316: Unknown-cost statements ("我还不知道采购价") and pure revocations/
    // negations ("八折已经取消") are NOT saved as active terms or forced drafts; existing active
    // and scheduled terms stay untouched. Partial contracts with material terms remain draft-eligible.
    let is_pure_revocation = parsed.non_binding_kind == Some("negated_terms");
    let can_save_draft = !parsed.unknown_cost_acknowledged
        && !is_pure_revocation
        && !input.clause_text.trim().is_empty()
        && target_key.is_some()
        && !missing_facts.iter().any(|f| {
            matches!(
                f.get("code").and_then(Value::as_str),
                Some("target_credential_paused" | "target_credential_not_found" | "no_active_credential")
            )
        });

    Ok((
        ResolvedTermsDraft {
            target_key,
            prior_active_term_version,
            current_active_agreement,
            account_scope_key,
            account_verified,
            scope_key,
            model_scope,
            basis_kind,
            currency,
            discount_bps,
            payable_bps_preview,
            fixed_prompt_rate,
            fixed_completion_rate,
            fixed_cached_prompt_rate,
            pricing_mode,
            source_timezone,
            resolved_effective_from,
            resolved_effective_local_date,
            effective_from_is_future,
            resolved_effective_until,
            resolved_effective_until_inclusive_date,
            monthly_minimum_spend_nanos,
            monthly_minimum_currency,
            monthly_minimum_basis,
            unresolved_qualifiers: parsed.unresolved_qualifiers,
            unknown_cost_acknowledged: parsed.unknown_cost_acknowledged,
            can_save_draft,
            missing_facts,
            reference_status,
            covered_models,
            readback,
            preview_digest,
            ready_to_authorize,
        },
        discovered,
    ))
}

fn serialize_key_row(k: &ProviderKeyAccountRow) -> Value {
    let (account_scope_key, account_verified) =
        vendor_account_scope_key(k.vendor_id, k.credential_version, None);
    json!({
        "vendor_id": k.vendor_id,
        "key_ordinal": k.key_ordinal,
        "credential_version": k.credential_version,
        "credential_hint": k.credential_hint,
        "enabled": k.enabled,
        "created_at": k.created_at,
        "account_scope_key": account_scope_key,
        "account_verified": account_verified,
    })
}

/// Read-only list of versioned account procurement terms and models awaiting pricing
/// (`GET /api/v1/admin/providers/{provider}/terms`, P1 158–163 / N1 150 / AC1 243–246).
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/{provider}/terms",
///   "method": "get",
///   "operation": {
///     "operationId": "listProviderProcurementTerms",
///     "tags": ["Providers"],
///     "summary": "List versioned account procurement terms and awaiting-pricing models",
///     "description": "Platform administration only. Read-only view of account-scoped, effective-window versioned procurement terms (active, scheduled future, and historical), persisted key identities (`key_ordinal`, `created_at`, `enabled`), and models currently awaiting procurement basis. Never exposes procurement details to customer APIs.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       { "name": "provider", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "responses": {
///       "200": { "description": "Account procurement terms and discovered model status." },
///       "401": { "description": "Unauthorized." },
///       "403": { "description": "Platform administration required." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn list_terms(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(provider): Path<Uuid>,
) -> Result<Json<Value>, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    if !auth.can_manage_platform() {
        return Err(ApiError::forbidden());
    }
    let terms = state
        .store
        .list_provider_procurement_terms(provider)
        .await
        .map_err(ApiError::from_store)?;
    let discovered = state
        .store
        .provider_discovered_models_for_terms(provider)
        .await
        .map_err(ApiError::from_store)?;
    let all_keys = state
        .store
        .provider_vendor_accounts(provider)
        .await
        .map_err(ApiError::from_store)?;
    let enabled_keys: Vec<Value> = all_keys
        .iter()
        .filter(|k| k.enabled)
        .map(serialize_key_row)
        .collect();
    let keys: Vec<Value> = all_keys.iter().map(serialize_key_row).collect();
    let platform_currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?
        .unwrap_or_else(|| "USD".to_owned());
    let monthly_minimum_reconciliations = state
        .store
        .account_monthly_minimum_reconciliations(provider)
        .await
        .map_err(ApiError::from_store)?;
    Ok(Json(json!({
        "data": terms,
        "discovered_models": discovered,
        "keys": keys,
        "enabled_keys": enabled_keys,
        "platform_currency": platform_currency,
        "monthly_minimum_reconciliations": monthly_minimum_reconciliations,
    })))
}

/// Pure read-only preview of proposed account procurement terms (`POST /api/v1/admin/providers/{provider}/terms/preview`, I1 120–121 / N1 151 / AB1 239–242).
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/{provider}/terms/preview",
///   "method": "post",
///   "operation": {
///     "operationId": "previewProviderProcurementTerms",
///     "tags": ["Providers"],
///     "summary": "Parse and preview account-level procurement terms without writing",
///     "description": "Platform administration only. Parses natural-language clauses or structured rates locally on the Niu server using exact basis-point arithmetic without external parser calls. Returns plain-language read-back, ratio examples, target persisted key identity, and a SHA-256 preview digest enforced on commit.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       { "name": "provider", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": { "application/json": { "schema": { "type": "object" } } }
///     },
///     "responses": {
///       "200": { "description": "Read-only preview of parsed scope, basis, read-back, digest, and missing facts." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn preview_terms(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(provider): Path<Uuid>,
    Json(input): Json<ProcurementTermsInput>,
) -> Result<Json<Value>, ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    if !auth.can_manage_platform() {
        return Err(ApiError::forbidden());
    }
    let (draft, _) = resolve_terms_draft(&state, provider, &input).await?;
    // Build a single R1 (172–173 / 176–179) selling authorization proposal ONLY when
    // covered models genuinely lack selling authorization.
    let mut unpriced_models: Vec<String> = Vec::new();
    for cm in &draft.covered_models {
        let preserved = cm
            .get("existing_retail_preserved")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if preserved {
            continue;
        }
        if let Some(model_id) = cm.get("canonical_model_id").and_then(Value::as_str) {
            let min_p = draft.fixed_prompt_rate.unwrap_or(0);
            let min_c = draft.fixed_completion_rate.unwrap_or(0);
            let has_ws = state
                .store
                .has_sustainable_workspace_tariff(model_id, &draft.currency, min_p, min_c)
                .await
                .unwrap_or(false);
            if !has_ws {
                unpriced_models.push(model_id.to_owned());
            }
        }
    }
    let selling_authorization_proposal = if draft.ready_to_authorize && !unpriced_models.is_empty() {
        let workspaces = state
            .store
            .list_workspaces_for_selling_authorization()
            .await
            .unwrap_or_default();
        let is_verified_zero_fee = matches!(
            draft.basis_kind.as_deref(),
            Some("internal_operating" | "fixed_net_rate")
        ) && draft.fixed_prompt_rate == Some(0)
            && draft.fixed_completion_rate == Some(0);
        let recommended_rule = if is_verified_zero_fee {
            "workspace_waiver"
        } else if matches!(
            draft.basis_kind.as_deref(),
            Some("fixed_net_rate" | "internal_operating")
        ) {
            "pass_through_verified_upstream"
        } else {
            "verified_publisher_list"
        };
        let recommended_scope_type = if recommended_rule == "verified_publisher_list" {
            "platform_standard"
        } else {
            "workspace"
        };
        Some(json!({
            "required": true,
            "recommended_scope_type": recommended_scope_type,
            "recommended_scope_kind": "models",
            "recommended_rule_kind": recommended_rule,
            "future_models_included": false,
            "currency": draft.currency,
            "uncovered_models": unpriced_models,
            "existing_prices_unchanged": true,
            "customer_prompt_per_million": if is_verified_zero_fee { Some("0".to_owned()) } else { draft.fixed_prompt_rate.map(format_nanos_per_million) },
            "customer_completion_per_million": if is_verified_zero_fee { Some("0".to_owned()) } else { draft.fixed_completion_rate.map(format_nanos_per_million) },
            "workspaces": workspaces,
        }))
    } else {
        None
    };

    Ok(Json(json!({
        "data": {
            "ready_to_authorize": draft.ready_to_authorize,
            "can_save_draft": draft.can_save_draft,
            "unknown_cost_acknowledged": draft.unknown_cost_acknowledged,
            "reference_status": draft.reference_status,
            "preview_digest": draft.preview_digest,
            "target_key": draft.target_key.as_ref().map(serialize_key_row),
            "prior_active_term_version": draft.prior_active_term_version,
            "current_active_agreement": draft.current_active_agreement,
            "account_scope_key": draft.account_scope_key,
            "account_verified": draft.account_verified,
            "scope_key": draft.scope_key,
            "model_scope": draft.model_scope,
            "basis_kind": draft.basis_kind,
            "currency": draft.currency,
            "discount_bps": draft.discount_bps,
            "payable_bps_preview": draft.payable_bps_preview,
            "fixed_prompt_rate_nanos": draft.fixed_prompt_rate.map(|v| v.to_string()),
            "fixed_completion_rate_nanos": draft.fixed_completion_rate.map(|v| v.to_string()),
            "fixed_prompt_per_million": draft.fixed_prompt_rate.map(format_nanos_per_million),
            "fixed_completion_per_million": draft.fixed_completion_rate.map(format_nanos_per_million),
            "monthly_minimum_spend_nanos": draft.monthly_minimum_spend_nanos.map(|v| v.to_string()),
            "monthly_minimum_currency": draft.monthly_minimum_currency,
            "monthly_minimum_basis": draft.monthly_minimum_basis,
            "unresolved_qualifiers": draft.unresolved_qualifiers,
            "pricing_mode": draft.pricing_mode,
            "source_timezone": draft.source_timezone,
            "effective_from": draft.resolved_effective_from,
            "effective_local_date": draft.resolved_effective_local_date,
            "effective_from_is_future": draft.effective_from_is_future,
            "effective_until": draft.resolved_effective_until,
            "effective_until_inclusive_local_date": draft.resolved_effective_until_inclusive_date,
            "readback": draft.readback,
            "missing_facts": draft.missing_facts,
            "covered_models": draft.covered_models,
            "selling_authorization_proposal": selling_authorization_proposal,
        }
    })))
}

/// Authorize and persist account-level procurement terms, then immediately trigger
/// automatic route, offer, bounded live verification, and routing registry publication
/// (`POST /api/v1/admin/providers/{provider}/terms`, I1 .45 / N1 151 / P1 .64 / AB1 .89 / AC1 246).
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/{provider}/terms",
///   "method": "post",
///   "operation": {
///     "operationId": "authorizeProviderProcurementTerms",
///     "tags": ["Providers"],
///     "summary": "Authorize account-level procurement terms and automatically reconcile covered models",
///     "description": "Platform administration only. Re-validates the clause with exact preview semantics, verifies optional credential revision, prior agreement version, and SHA-256 preview digest guards against stale writes, persists a versioned, server-account-scoped, time-bounded procurement agreement without prematurely invalidating non-overlapping future contracts, preserves existing customer retail prices, and queues background readiness reconciliation.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       { "name": "provider", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": { "application/json": { "schema": { "type": "object" } } }
///     },
///     "responses": {
///       "201": { "description": "Terms authorized and automatic readiness reconciliation initiated." },
///       "400": { "description": "Incomplete, ambiguous, or unsupported pricing terms." },
///       "409": { "description": "Stale preview digest, rotated/paused credential, concurrent agreement update, or overlapping effective window." }
///     },
///     "x-niu-implementation": "implemented"
///   }
/// }
/// ```
pub async fn authorize_terms(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(provider): Path<Uuid>,
    Json(input): Json<ProcurementTermsInput>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let auth = state.authorize_platform_headers(&headers).await?;
    if !auth.can_manage_platform() {
        return Err(ApiError::forbidden());
    }
    let (draft, discovered) = resolve_terms_draft(&state, provider, &input).await?;

    // AC1 246 / AB1 stale-write guards: detect rotated/paused credentials, concurrent
    // agreement updates, or mismatched preview digests BEFORE rejecting as generic 400.
    if let Some(expected_rev) = input.expected_credential_version {
        let actual_rev = draft.target_key.as_ref().map(|k| k.credential_version);
        if actual_rev != Some(expected_rev) {
            return Err(ApiError::conflict_message(
                "Target API key changed or was rotated since preview. Review the updated read-back before confirming.",
            ));
        }
    }
    if draft
        .missing_facts
        .iter()
        .any(|f| f.get("code").and_then(Value::as_str) == Some("target_credential_paused"))
    {
        return Err(ApiError::conflict_message(
            "Target API key is currently paused. Resume it before applying new active procurement terms.",
        ));
    }
    if let Some(expected_prior) = input.expected_prior_term_version
        && draft.prior_active_term_version.unwrap_or(0) != expected_prior
    {
        return Err(ApiError::conflict_message(
            "Another agreement version was saved since this preview was generated. Refresh and review again.",
        ));
    }
    if let Some(ref expected_digest) = input.expected_preview_digest
        && expected_digest.trim() != draft.preview_digest
    {
        return Err(ApiError::conflict_message(
            "Agreement preview is stale or no longer matches the current target and clause. Review the latest read-back before confirming.",
        ));
    }

    // AH1 .98 / 262–263: Explicit draft persistence stores unresolved clauses cleanly
    // as `status = 'draft'` without ever activating, superseding active terms, or
    // touching live routing/offers/retail tariffs.
    if input.save_as_draft == Some(true) {
        if !draft.can_save_draft {
            return Err(ApiError::invalid_request(
                "Enter contract text for an active key before saving a draft.",
            ));
        }
        let idempotency_key = headers
            .get("idempotency-key")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 120)
            .map(str::to_owned);
        let saved_draft = state
            .store
            .save_provider_procurement_terms_draft(
                provider,
                NewProviderProcurementTerms {
                    account_scope_key: draft.account_scope_key.clone(),
                    account_verified: draft.account_verified,
                    scope_key: draft.scope_key.clone(),
                    basis_kind: draft
                        .basis_kind
                        .clone()
                        .unwrap_or_else(|| "unresolved_draft".to_owned()),
                    currency: draft.currency.clone(),
                    discount_bps: draft.discount_bps,
                    fixed_prompt_rate: draft.fixed_prompt_rate,
                    fixed_completion_rate: draft.fixed_completion_rate,
                    fixed_cached_prompt_rate: draft.fixed_cached_prompt_rate,
                    fixed_cache_write_prompt_rate: None,
                    fixed_reasoning_completion_rate: None,
                    model_scope: draft.model_scope.clone(),
                    pricing_mode: draft.pricing_mode.clone(),
                    effective_from_rfc3339: draft.resolved_effective_from.clone(),
                    effective_until_rfc3339: draft.resolved_effective_until.clone(),
                    source_timezone: draft.source_timezone.clone(),
                    clause_text: input.clause_text.clone(),
                    parsed_summary: json!({
                        "draft": true,
                        "reference_status": draft.reference_status,
                        "readback": draft.readback,
                        "missing_facts": draft.missing_facts,
                        "preview_digest": draft.preview_digest,
                        "target_key": draft.target_key.as_ref().map(serialize_key_row),
                    }),
                    monthly_minimum_spend_nanos: draft.monthly_minimum_spend_nanos,
                    monthly_minimum_currency: draft.monthly_minimum_currency.clone(),
                    monthly_minimum_basis: draft.monthly_minimum_basis.clone(),
                    unresolved_qualifiers: json!(draft.unresolved_qualifiers),
                    idempotency_key,
                    authorized_by_actor: actor_label(&auth),
                },
            )
            .await
            .map_err(ApiError::from_store)?
            .ok_or_else(ApiError::not_found)?;
        return Ok((
            StatusCode::CREATED,
            Json(json!({
                "data": saved_draft,
                "draft_saved": true,
                "selling_policy": null,
                "reconcile_queued": false,
            })),
        ));
    }

    if !draft.ready_to_authorize {
        let detail = draft
            .missing_facts
            .first()
            .and_then(|f| f.get("message_en").or_else(|| f.get("message")))
            .and_then(Value::as_str)
            .unwrap_or(
                "Procurement terms are incomplete or ambiguous; resolve the reported clause details before confirming.",
            );
        return Err(ApiError::invalid_request_owned(detail.to_owned()));
    }
    let basis_kind = draft
        .basis_kind
        .clone()
        .ok_or_else(|| ApiError::invalid_request("Missing procurement basis."))?;

    let idempotency_key = headers
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 120)
        .map(str::to_owned);

    // Validate optional inline R1 selling authorization BEFORE saving procurement terms
    // so both succeed or fail together cleanly.
    let pending_selling_policy = if let Some(ref sa) = input.selling_authorization {
        if !matches!(sa.scope_type.as_str(), "workspace" | "platform_standard") {
            return Err(ApiError::invalid_request(
                "selling_authorization.scope_type must be 'workspace' or 'platform_standard'.",
            ));
        }
        if !matches!(
            sa.rule_kind.as_str(),
            "workspace_waiver"
                | "pass_through_verified_upstream"
                | "verified_publisher_list"
                | "fixed_rate"
        ) {
            return Err(ApiError::invalid_request(
                "Unsupported selling_authorization.rule_kind.",
            ));
        }
        if sa.rule_kind == "workspace_waiver" {
            if sa.scope_type != "workspace" {
                return Err(ApiError::invalid_request(
                    "A workspace waiver cannot be applied globally; select a specific workspace.",
                ));
            }
            let verified_zero = matches!(
                basis_kind.as_str(),
                "internal_operating" | "fixed_net_rate"
            ) && draft.fixed_prompt_rate == Some(0)
                && draft.fixed_completion_rate == Some(0);
            if !verified_zero {
                return Err(ApiError::invalid_request(
                    "A $0.00 workspace waiver requires contractually verified zero upstream fees.",
                ));
            }
        }
        let (org_id, proj_id, target_label) = if sa.scope_type == "workspace" {
            let ws_id = sa.workspace_id.ok_or_else(|| {
                ApiError::invalid_request(
                    "Select a workspace for workspace-scoped selling authorization.",
                )
            })?;
            let target = state
                .store
                .resolve_workspace_selling_target(ws_id)
                .await
                .map_err(ApiError::from_store)?
                .ok_or_else(|| ApiError::invalid_request("Selected workspace was not found."))?;
            if let Some(req_org) = sa.organization_id
                && req_org != target.organization_id
            {
                return Err(ApiError::invalid_request(
                    "Selected workspace does not belong to the specified organization.",
                ));
            }
            (
                Some(target.organization_id),
                Some(target.project_id),
                target.project_name,
            )
        } else {
            (None, None, "Standard platform pricing".to_owned())
        };
        let fixed_p = sa
            .prompt_rate_per_million
            .as_deref()
            .and_then(parse_decimal_to_nanos_per_million);
        let fixed_c = sa
            .completion_rate_per_million
            .as_deref()
            .and_then(parse_decimal_to_nanos_per_million);
        if sa.rule_kind == "fixed_rate" && (fixed_p.is_none() || fixed_c.is_none()) {
            return Err(ApiError::invalid_request(
                "Specify valid prompt and completion rates for a fixed_rate selling policy.",
            ));
        }
        let requested_scope_kind = sa
            .scope_kind
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let (selling_scope_key, selling_model_scope) = match requested_scope_kind {
            Some("standard_text") => {
                if sa.rule_kind == "workspace_waiver" {
                    return Err(ApiError::invalid_request(
                        "Workspace waivers must specify exact models rather than a broad text class.",
                    ));
                }
                (
                    "modality:standard_text".to_owned(),
                    json!({ "kind": "standard_text" }),
                )
            }
            Some("models") | None => {
                let mut exact_models: Vec<String> = sa
                    .models
                    .clone()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .collect();
                if exact_models.is_empty()
                    && sa.scope_kind.is_none()
                    && let Some(arr) = draft.model_scope.get("models").and_then(Value::as_array)
                {
                    exact_models = arr
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                }
                exact_models.sort();
                exact_models.dedup();
                if exact_models.is_empty() {
                    return Err(ApiError::invalid_request(
                        "Explicitly list the current models covered by this selling authorization.",
                    ));
                }
                let current_discovered: BTreeSet<&str> = discovered
                    .iter()
                    .map(|m| m.canonical_model_id.as_str())
                    .collect();
                if exact_models
                    .iter()
                    .any(|m| !current_discovered.contains(m.as_str()))
                {
                    return Err(ApiError::conflict_message(
                        "One or more selected models are no longer in this provider's current discovered list. Refresh and review again.",
                    ));
                }
                let digest = if exact_models.len() == 1 {
                    format!("model:{}", exact_models[0])
                } else {
                    let hash = format!("{:x}", Sha256::digest(exact_models.join(",").as_bytes()));
                    format!("models:{}", &hash[..16])
                };
                (
                    digest,
                    json!({
                        "kind": "models",
                        "models": exact_models,
                    }),
                )
            }
            Some(_) => {
                return Err(ApiError::invalid_request(
                    "Unsupported selling_authorization.scope_kind; specify 'models'.",
                ));
            }
        };
        let summary = sa
            .statement_summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| match sa.rule_kind.as_str() {
                "workspace_waiver" => {
                    format!("{target_label}: authorized $0.00 waiver for verified zero-fee models")
                }
                "pass_through_verified_upstream" => {
                    format!("{target_label}: pays verified upstream charge for covered models")
                }
                "verified_publisher_list" => {
                    "Standard selling price follows verified official publisher list rates for newly added models".to_owned()
                }
                _ => format!("{target_label}: authorized fixed selling rate"),
            });
        Some(NewCommercialSellingPolicy {
            scope_type: sa.scope_type.clone(),
            organization_id: org_id,
            project_id: proj_id,
            provider_id: Some(provider),
            account_scope_key: Some(draft.account_scope_key.clone()),
            model_scope_key: selling_scope_key,
            model_scope: selling_model_scope,
            rule_kind: sa.rule_kind.clone(),
            currency: draft.currency.clone(),
            fixed_prompt_rate: fixed_p,
            fixed_completion_rate: fixed_c,
            allow_overwrite_existing: false,
            effective_from: input.effective_from.clone(),
            effective_until: input.effective_until.clone(),
            statement_summary: summary,
            idempotency_key: idempotency_key.as_ref().map(|k| format!("terms:{k}")),
            authorized_by_actor: actor_label(&auth),
        })
    } else {
        None
    };

    let saved = state
        .store
        .save_provider_procurement_terms(
            provider,
            NewProviderProcurementTerms {
                account_scope_key: draft.account_scope_key.clone(),
                account_verified: draft.account_verified,
                scope_key: draft.scope_key.clone(),
                basis_kind,
                currency: draft.currency.clone(),
                discount_bps: draft.discount_bps,
                fixed_prompt_rate: draft.fixed_prompt_rate,
                fixed_completion_rate: draft.fixed_completion_rate,
                fixed_cached_prompt_rate: draft.fixed_cached_prompt_rate,
                fixed_cache_write_prompt_rate: None,
                fixed_reasoning_completion_rate: None,
                model_scope: draft.model_scope.clone(),
                pricing_mode: draft.pricing_mode.clone(),
                effective_from_rfc3339: draft.resolved_effective_from.clone(),
                effective_until_rfc3339: draft.resolved_effective_until.clone(),
                source_timezone: draft.source_timezone.clone(),
                clause_text: input.clause_text.clone(),
                parsed_summary: json!({
                    "reference_status": draft.reference_status,
                    "readback": draft.readback,
                    "preview_digest": draft.preview_digest,
                    "target_key": draft.target_key.as_ref().map(serialize_key_row),
                    "covered_models": draft.covered_models,
                }),
                monthly_minimum_spend_nanos: draft.monthly_minimum_spend_nanos,
                monthly_minimum_currency: draft.monthly_minimum_currency.clone(),
                monthly_minimum_basis: draft.monthly_minimum_basis.clone(),
                unresolved_qualifiers: json!(draft.unresolved_qualifiers),
                idempotency_key,
                authorized_by_actor: actor_label(&auth),
            },
        )
        .await
        .map_err(ApiError::from_store)?
        .ok_or_else(ApiError::not_found)?;

    let saved_selling_policy = if let Some(policy_input) = pending_selling_policy {
        Some(
            state
                .store
                .save_commercial_selling_policy(&policy_input)
                .await
                .map_err(ApiError::from_store)?,
        )
    } else {
        None
    };

    state.discovery_notify.notify_one();

    Ok((
        StatusCode::CREATED,
        Json(json!({
            "data": saved,
            "selling_policy": saved_selling_policy,
            "reconcile_queued": true,
        })),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_discount_before_full_price_and_preserves_i1_boundaries() {
        let seven_off_original = parse_procurement_clause("本账户标准文本按官方原价打七折");
        assert_eq!(
            seven_off_original.basis_kind.as_deref(),
            Some("discount_off_official")
        );
        assert_eq!(seven_off_original.discount_bps, Some(7000));
        assert_eq!(
            seven_off_original.scope_kind.as_deref(),
            Some("standard_text")
        );
        assert_eq!(seven_off_original.pricing_mode, None);
        assert!(seven_off_original.clause_issues.is_empty());

        let next_term = parse_procurement_clause("官方价 6.5 折，随官方调价浮动");
        assert_eq!(
            next_term.basis_kind.as_deref(),
            Some("discount_off_official")
        );
        assert_eq!(next_term.discount_bps, Some(6500));
        assert_eq!(next_term.pricing_mode.as_deref(), Some("floating"));
        assert!(next_term.clause_issues.is_empty());

        let full = parse_procurement_clause("按官方原价结算");
        assert_eq!(full.basis_kind.as_deref(), Some("official_list"));
        assert_eq!(full.discount_bps, Some(10000));
        assert!(full.clause_issues.is_empty());

        let zh_net = parse_procurement_clause("每百万输入 0.50 USD，每百万输出 1.00 USD");
        assert_eq!(zh_net.basis_kind.as_deref(), Some("fixed_net_rate"));
        assert_eq!(zh_net.currency.as_deref(), Some("USD"));
        assert_eq!(zh_net.fixed_prompt_rate, Some(500_000_000));
        assert_eq!(zh_net.fixed_completion_rate, Some(1_000_000_000));
        assert_eq!(zh_net.discount_bps, None);
        assert!(zh_net.clause_issues.is_empty());

        let jev = parse_procurement_clause("Input $0.042/1M, output free");
        assert_eq!(jev.basis_kind.as_deref(), Some("fixed_net_rate"));
        assert_eq!(jev.fixed_prompt_rate, Some(42_000_000));
        assert_eq!(jev.fixed_completion_rate, Some(0));
        assert!(jev.clause_issues.is_empty());

        let multi = parse_procurement_clause("本月按官方价 7 折，下月起按官方价 6.5 折");
        assert!(
            multi
                .clause_issues
                .iter()
                .any(|i| i.code == "multi_rate_or_multi_period_clause")
        );

        let double_disc = parse_procurement_clause("含折扣净报价再打七折");
        assert!(
            double_disc
                .clause_issues
                .iter()
                .any(|i| i.code == "net_quote_cannot_re_discount")
        );

        let local_zero = parse_procurement_clause("这台自建服务不收取费用。");
        assert_eq!(
            local_zero.basis_kind.as_deref(),
            Some("internal_operating")
        );
        assert_eq!(local_zero.fixed_prompt_rate, Some(0));
        assert_eq!(local_zero.fixed_completion_rate, Some(0));
        assert!(local_zero.clause_issues.is_empty());

        let eight_off = parse_procurement_clause("官方价八折");
        assert_eq!(
            eight_off.basis_kind.as_deref(),
            Some("discount_off_official")
        );
        assert_eq!(eight_off.discount_bps, Some(8000));
        assert!(eight_off.clause_issues.is_empty());

        let mixed_retail = parse_procurement_clause("采购按官方价七折，客户售价按原价");
        assert!(
            mixed_retail
                .clause_issues
                .iter()
                .any(|i| i.code == "retail_mixed_with_procurement")
        );
    }

    #[test]
    fn ab1_direction_ranges_addons_surcharges_and_exact_decimals() {
        // AB1 239: All downward 20% off phrases MUST resolve to pay 80% (8000 bps)!
        for phrase in [
            "按官方价下浮20%",
            "按官方价减免20%",
            "按官方价优惠20%",
            "比官方价便宜20%",
            "按官方价打八折",
            "20% off official list price",
            "20% below official price",
        ] {
            let parsed = parse_procurement_clause(phrase);
            assert_eq!(
                parsed.discount_bps,
                Some(8000),
                "Expected 8000 bps (pay 80%) for '{phrase}', got {:?}",
                parsed
            );
            assert_eq!(
                parsed.basis_kind.as_deref(),
                Some("discount_off_official"),
                "Unexpected basis for '{phrase}'"
            );
            assert!(
                parsed.clause_issues.is_empty(),
                "Unexpected issues for '{phrase}': {:?}",
                parsed.clause_issues
            );
        }

        // AB1 239: Direct pay-rate "官方价的20%" / "20% of official" MUST resolve to pay 20% (2000 bps)!
        for phrase in ["官方价的20%", "按官方价的20%结算", "20% of official list price"] {
            let parsed = parse_procurement_clause(phrase);
            assert_eq!(
                parsed.discount_bps,
                Some(2000),
                "Expected 2000 bps (pay 20%) for '{phrase}', got {:?}",
                parsed
            );
            assert!(parsed.clause_issues.is_empty());
        }

        // AB1 239: Surcharge "上浮20%" MUST preview as 120% (12000 bps) and be BLOCKED (never 20% or 80%)!
        for phrase in ["按官方价上浮20%", "高于官方价20%", "20% above official list"] {
            let parsed = parse_procurement_clause(phrase);
            assert_eq!(
                parsed.discount_bps, None,
                "Surcharge '{phrase}' must never produce auto-activatable discount_bps"
            );
            assert_eq!(
                parsed.payable_bps_preview,
                Some(12000),
                "Surcharge '{phrase}' must preview faithfully as 12000 bps (120%)"
            );
            assert!(
                parsed
                    .clause_issues
                    .iter()
                    .any(|i| i.code == "surcharge_above_official_unsupported"),
                "Expected surcharge block for '{phrase}': {:?}",
                parsed.clause_issues
            );
        }

        // AB1 241: Ranges ("七到八折", "7-8折", "20%-30%") MUST block and NEVER truncate to 八折!
        for phrase in [
            "按官方价打七到八折",
            "按官方价 7-8 折",
            "官方价七折到八折",
            "按官方价下浮 20%-30%",
            "20% to 30% off official list",
        ] {
            let parsed = parse_procurement_clause(phrase);
            assert_eq!(
                parsed.discount_bps, None,
                "Range '{phrase}' must NEVER truncate to a single discount!"
            );
            assert!(
                parsed
                    .clause_issues
                    .iter()
                    .any(|i| i.code == "ambiguous_rate_range"),
                "Expected ambiguous_rate_range for '{phrase}': {:?}",
                parsed.clause_issues
            );
        }

        // AB1 242: Add-on fee without explicit fee base ("八折另收5%手续费") MUST block and NEVER drop 5%!
        let addon_unspecified = parse_procurement_clause("按官方价打八折，另收5%手续费");
        assert_eq!(addon_unspecified.discount_bps, None);
        assert!(
            addon_unspecified
                .clause_issues
                .iter()
                .any(|i| i.code == "addon_fee_base_unspecified")
        );

        // Explicit fee base computes exact integer combined bps without dropping or guessing (AF1 256)!
        for phrase in [
            "按官方价打八折，另按原价收5%手续费",
            "官方价打八折，另收原价5%手续费",
        ] {
            let addon_on_official = parse_procurement_clause(phrase);
            assert_eq!(addon_on_official.discount_bps, Some(8500), "Failed for '{phrase}'");
            assert!(addon_on_official.clause_issues.is_empty());
            assert_eq!(
                addon_on_official.addon_fee_breakdown.as_ref().map(|b| b.fee_base),
                Some("official")
            );
        }

        for phrase in [
            "按官方价打八折，另按折后价收5%手续费",
            "官方价打八折，另收折后价5%手续费",
        ] {
            let addon_on_discounted = parse_procurement_clause(phrase);
            assert_eq!(addon_on_discounted.discount_bps, Some(8400), "Failed for '{phrase}'");
            assert!(addon_on_discounted.clause_issues.is_empty());
            assert_eq!(
                addon_on_discounted.addon_fee_breakdown.as_ref().map(|b| b.fee_base),
                Some("discounted")
            );
        }

        // AF1 253–254: "下个月起按官方价打八折" & "下月起..." MUST resolve NextMonthStart schedule!
        for phrase in ["下个月起按官方价打八折", "下月起按官方价打八折", "Starting next month 20% off official list"] {
            let fut = parse_procurement_clause(phrase);
            assert_eq!(fut.schedule.start, Some(StartScheduleHint::NextMonthStart), "Failed for '{phrase}'");
            assert_eq!(fut.schedule.end, None, "Start-only clause '{phrase}' must not invent an end date");
            assert_eq!(fut.discount_bps, Some(8000));
            assert!(fut.clause_issues.is_empty());
        }

        // AF1 End dates: "按官方价打八折，下月底结束" MUST set NextMonthEndInclusive and NEVER invent a Jan 1 start!
        for phrase in ["按官方价打八折，下月底结束", "按官方价打八折，下个月底到期", "20% off official list through the end of next month"] {
            let bounded = parse_procurement_clause(phrase);
            assert_eq!(
                bounded.schedule.start, None,
                "End-only clause '{phrase}' MUST NEVER invent a future start date!"
            );
            assert_eq!(
                bounded.schedule.end,
                Some(EndScheduleHint::NextMonthEndInclusive),
                "Expected NextMonthEndInclusive for '{phrase}'"
            );
            assert_eq!(bounded.discount_bps, Some(8000));
            assert!(bounded.clause_issues.is_empty());
        }

        // Bounded explicit start + end period ("2027年1月1日至2027年1月31日按官方价打八折")
        let explicit_period = parse_procurement_clause("2027年1月1日至2027年1月31日按官方价打八折");
        assert_eq!(
            explicit_period.schedule.start,
            Some(StartScheduleHint::ExplicitDate("2027-01-01".to_owned()))
        );
        assert_eq!(
            explicit_period.schedule.end,
            Some(EndScheduleHint::ExplicitDate {
                date: "2027-01-31".to_owned(),
                inclusive: true
            })
        );
        assert_eq!(explicit_period.discount_bps, Some(8000));

        // AF1 255: Capped / limited-quantity clauses MUST NEVER activate for unrestricted usage!
        for phrase in [
            "只对前100万Token按官方价八折",
            "每月前500万Token打七折",
            "First 1M tokens at 20% off official list",
            "限额内按官方价八折",
        ] {
            let capped = parse_procurement_clause(phrase);
            assert_eq!(
                capped.discount_bps, None,
                "Capped clause '{phrase}' MUST NEVER activate unrestricted!"
            );
            assert!(
                capped
                    .clause_issues
                    .iter()
                    .any(|i| i.code == "limited_quota_or_excess_rate_missing"),
                "Expected limited_quota_or_excess_rate_missing for '{phrase}': {:?}",
                capped.clause_issues
            );
        }

        // Ambiguous bare "折扣20%" without direction cue must ask for clarification.
        let ambig_disc = parse_procurement_clause("按官方价折扣20%");
        assert_eq!(ambig_disc.discount_bps, None);
        assert!(
            ambig_disc
                .clause_issues
                .iter()
                .any(|i| i.code == "ambiguous_percentage_direction")
        );

        // Rebates / tiers must never be silently dropped (AB1 241–242 / AN1 290).
        let rebate = parse_procurement_clause("按官方价八折，月消费满10万返点3%");
        assert_eq!(rebate.discount_bps, None);
        assert!(
            rebate.clause_issues.iter().any(|i| matches!(
                i.code,
                "rebate_basis_unspecified"
                    | "post_period_rebate_requires_evidence"
                    | "rebate_or_tier_requires_clarification"
            )),
            "Expected rebate blocking issue: {:?}",
            rebate.clause_issues
        );

        // AH1 .98 (262–265): Relative duration + incomplete monthly minimum MUST block activation!
        let ah1_draft = parse_procurement_clause("官方价打八折，限前三个月，每月最低消费1000元");
        assert_eq!(ah1_draft.discount_bps, None, "Incomplete AH1 clause must NOT set active discount_bps");
        assert_eq!(ah1_draft.payable_bps_preview, Some(8000));
        assert_eq!(
            ah1_draft.schedule.relative_duration.as_ref().map(|d| (d.count, d.unit)),
            Some((3, "months"))
        );
        assert_eq!(
            ah1_draft.monthly_minimum.as_ref().map(|m| (m.amount_nanos, m.currency.as_deref(), m.has_account_scope, m.has_post_discount_basis)),
            Some((1_000_000_000_000, Some("CNY"), false, false))
        );
        assert!(
            ah1_draft.clause_issues.iter().any(|i| i.code == "missing_start_date_and_minimum_terms"),
            "Expected missing_start_date_and_minimum_terms: {:?}",
            ah1_draft.clause_issues
        );

        // AH1 264–265: Complete bounded calendar range + account-wide post-discount equal minimum activates!
        let ah1_complete =
            parse_procurement_clause("2027年1月至3月按官方价八折，全账户每月折后不足1000元按1000元收取。");
        assert_eq!(ah1_complete.discount_bps, Some(8000));
        assert_eq!(
            ah1_complete.schedule.month_range,
            Some(MonthRangeHint { year: 2027, start_month: 1, end_month: 3 })
        );
        let mm_ok = ah1_complete.monthly_minimum.as_ref().expect("monthly_minimum parsed");
        assert_eq!(mm_ok.amount_nanos, 1_000_000_000_000);
        assert_eq!(mm_ok.currency.as_deref(), Some("CNY"));
        assert!(!mm_ok.threshold_charge_mismatch);
        assert!(mm_ok.has_account_scope && mm_ok.has_post_discount_basis);
        assert!(ah1_complete.clause_issues.is_empty(), "Expected clean parse: {:?}", ah1_complete.clause_issues);

        // AJ1 271–272 P0: Distinct trigger threshold ($1,000) vs actual payable charge ($500)
        // MUST NEVER collapse threshold into payable minimum or activate!
        let aj1_mismatch =
            parse_procurement_clause("按官方价八折，全账户每月折后不足1000美元按500美元收取");
        assert_eq!(aj1_mismatch.discount_bps, None, "AJ1 mismatch MUST block auto-activation!");
        assert_eq!(aj1_mismatch.payable_bps_preview, Some(8000));
        let mm_bad = aj1_mismatch.monthly_minimum.as_ref().expect("threshold + charge captured");
        assert!(mm_bad.threshold_charge_mismatch);
        assert_eq!(mm_bad.amount_display, "1,000");
        assert_eq!(mm_bad.charge_amount_display.as_deref(), Some("500"));
        assert!(
            aj1_mismatch.clause_issues.iter().any(|i| i.code == "minimum_threshold_charge_mismatch"),
            "Expected minimum_threshold_charge_mismatch: {:?}",
            aj1_mismatch.clause_issues
        );

        // Global unexplained monetary amount guard: NEVER ignore an extra monetary fee!
        let extra_fee = parse_procurement_clause("按官方价八折，每月另收50美元服务费");
        assert_eq!(extra_fee.discount_bps, None);
        assert!(
            extra_fee.clause_issues.iter().any(|i| i.code == "unexplained_monetary_amount"),
            "Expected unexplained_monetary_amount: {:?}",
            extra_fee.clause_issues
        );

        // Residual fail-closed guard: unrecognized tax / off-peak restrictions MUST block!
        for phrase in [
            "官方价打八折，不含6%增值税",
            "官方价打八折，仅限夜间低峰时段使用",
        ] {
            let res = parse_procurement_clause(phrase);
            assert_eq!(res.discount_bps, None, "Must fail closed for '{phrase}'");
            assert!(!res.clause_issues.is_empty(), "Must emit blocking issue for '{phrase}'");
        }

        // Exact decimal formatting helpers.
        assert_eq!(parse_exact_percent_bps("12.25"), Some(1225));
        assert_eq!(format_bps_percent(8000), "80");
        assert_eq!(format_bps_percent(6550), "65.5");
        assert_eq!(format_bps_percent(12000), "120");
        assert_eq!(format_bps_zhe_zh(8000).as_deref(), Some("八折"));
        assert_eq!(format_bps_zhe_zh(6500).as_deref(), Some("六五折"));
        assert_eq!(format_bps_zhe_zh(12000), None);
    }

    #[test]
    fn al1_plain_expressions_and_an1_whole_clause_semantic_guards() {
        // AL1 278: All four natural everyday Chinese expressions read back as 80% payable (8000 bps).
        for phrase in [
            "按官网报价的 80%",
            "官网价的八成",
            "比官网便宜两成",
            "在官方价格基础上下浮百分之二十",
        ] {
            let p = parse_procurement_clause(phrase);
            assert_eq!(p.discount_bps, Some(8000), "AL1 phrase failed: {phrase}");
            assert_eq!(p.basis_kind.as_deref(), Some("discount_off_official"), "{phrase}");
            assert!(p.clause_issues.is_empty(), "Unexpected issues for '{phrase}': {:?}", p.clause_issues);
        }

        // AL1 counterexamples: upward cheng surcharge & cheng range fail closed.
        let up_cheng = parse_procurement_clause("比官网贵两成");
        assert_eq!(up_cheng.discount_bps, None);
        assert_eq!(up_cheng.payable_bps_preview, Some(12000));
        assert!(up_cheng.clause_issues.iter().any(|i| i.code == "surcharge_above_official_unsupported"));

        let range_cheng = parse_procurement_clause("官网价七到八成");
        assert_eq!(range_cheng.discount_bps, None);
        assert!(range_cheng.clause_issues.iter().any(|i| i.code == "ambiguous_rate_range"));

        // AL1 277: Unknown-cost expressions ("我还不知道采购价", "现在还没报价") are calm closable states.
        for phrase in ["我还不知道采购价", "现在还没报价", "暂时不清楚价格", "I don't know the price yet"] {
            let p = parse_procurement_clause(phrase);
            assert!(p.unknown_cost_acknowledged, "Expected unknown_cost_acknowledged for '{phrase}'");
            assert_eq!(p.discount_bps, None);
            assert!(p.clause_issues.is_empty(), "Unknown cost should not emit red error for '{phrase}': {:?}", p.clause_issues);
        }

        // AN1 287 (.105 P0): Historical observation + current uncertainty MUST NOT activate or truncate!
        for phrase in [
            "上个月是八折，现在不知道",
            "去年是七折，目前还不确定",
            "Last month was 20% off, not sure now",
        ] {
            let p = parse_procurement_clause(phrase);
            assert_eq!(p.discount_bps, None, "AN1 287 must NEVER activate for '{phrase}'");
            assert!(p.unknown_cost_acknowledged, "Expected calm unknown state for '{phrase}'");
            assert_eq!(p.non_binding_kind, Some("historical_current_unknown"), "{phrase}");
        }

        // AN1 288 (.105 P0): Estimates, unconfirmed quotes, and negations MUST fail closed to draft-only.
        for phrase in [
            "暂按八折估算，以账单为准",
            "大概八折，待账单确认",
            "Estimated 20% off, subject to invoice",
            "不再打八折",
            "Not 20% off",
        ] {
            let p = parse_procurement_clause(phrase);
            assert_eq!(p.discount_bps, None, "AN1 288 must NEVER activate for '{phrase}'");
            assert!(p.non_binding_kind.is_some(), "Expected non_binding_kind for '{phrase}'");
            assert!(!p.clause_issues.is_empty(), "Expected blocking issue for '{phrase}'");
        }

        // AN1 289 (.106 P0): Separate input/output rates (with AND without comma, ZH + EN) MUST
        // read back both dimensions separately and NEVER collapse into unified 80%!
        for phrase in [
            "输入八折，输出按官方价收取",
            "输入八折输出原价",
            "Input 20% off, output list price",
        ] {
            let p = parse_procurement_clause(phrase);
            assert_eq!(p.discount_bps, None, "AN1 289 must NEVER collapse to uniform 80% for '{phrase}'");
            assert_eq!(p.dimension_rates.len(), 2, "Expected 2 dimensions for '{phrase}': {:?}", p.dimension_rates);
            assert_eq!(p.dimension_rates[0].dimension, "input");
            assert_eq!(p.dimension_rates[0].payable_bps, Some(8000));
            assert_eq!(p.dimension_rates[1].dimension, "output");
            assert_eq!(p.dimension_rates[1].payable_bps, Some(10000));
            assert!(p.dimension_rates[1].is_official_list);
            assert!(
                p.clause_issues.iter().any(|i| i.code == "separate_dimension_discount_unsupported"),
                "Expected separate_dimension_discount_unsupported for '{phrase}': {:?}",
                p.clause_issues
            );
        }

        // Equal explicit dimensions ("输入和输出均按官方价八折") CAN activate cleanly as 8000 bps.
        let equal_dims = parse_procurement_clause("输入和输出均按官方价八折");
        assert_eq!(equal_dims.discount_bps, Some(8000));
        assert!(equal_dims.clause_issues.is_empty(), "{:?}", equal_dims.clause_issues);

        // AN1 290 (.106 P0): Later rebate preserved separately; NEVER dropped or merged into live rate.
        let rebate_q = parse_procurement_clause("按官网价八折，季度末再返两个点");
        assert_eq!(rebate_q.discount_bps, None);
        assert_eq!(rebate_q.payable_bps_preview, Some(8000));
        let rh = rebate_q.rebate_hint.as_ref().expect("rebate_hint extracted");
        assert_eq!(rh.period, "quarterly");
        assert_eq!(rh.rate_bps, Some(200));
        assert_eq!(rh.rate_percent.as_deref(), Some("2"));
        assert_eq!(rh.basis, "unspecified");
        assert!(rebate_q.clause_issues.iter().any(|i| i.code == "rebate_basis_unspecified"));
    }

    #[test]
    fn ar1_revocation_manufacturer_price_modality_exception_and_this_month_bound() {
        // AR1 .116 (316): Revocations / cancellations MUST NEVER create an active discount!
        for phrase in [
            "八折已经取消",
            "八折已取消",
            "八折优惠作废",
            "八折已经失效",
            "八折已到期",
            "20% off has been cancelled",
            "80% discount revoked",
            "Discount expired",
        ] {
            let p = parse_procurement_clause(phrase);
            assert_eq!(p.discount_bps, None, "AR1 .116 must NEVER activate '{phrase}'");
            assert_eq!(p.payable_bps_preview, None, "AR1 .116 must NOT preview 80% for '{phrase}'");
            assert_eq!(p.non_binding_kind, Some("negated_terms"), "{phrase}");
            assert!(
                p.clause_issues.iter().any(|i| i.code == "negated_procurement_terms"),
                "Expected negated_procurement_terms for '{phrase}': {:?}",
                p.clause_issues
            );
        }

        // AR1 .117 (317): Manufacturer list price ("按原厂价的 80% 采购") resolves to 8000 bps.
        for phrase in [
            "按原厂价的 80% 采购",
            "按原厂报价的 80%",
            "原厂价八成",
            "80% of manufacturer price",
        ] {
            let p = parse_procurement_clause(phrase);
            assert_eq!(p.basis_kind.as_deref(), Some("discount_off_official"), "{phrase}: {p:?}");
            assert_eq!(p.discount_bps, Some(8000), "{phrase}: {p:?}");
            assert!(p.clause_issues.is_empty(), "{phrase}: {:?}", p.clause_issues);
        }

        // AR1 .118 (318): Modality exceptions ("按官方价打八折，图片按原价") MUST preserve BOTH
        // text & image dimensions and NEVER drop the image exception or apply 80% to images!
        for phrase in [
            "按官方价打八折，图片按原价",
            "文本八折，图片原价",
            "本月八折，图片按原价",
            "20% off official list, images at list price",
        ] {
            let p = parse_procurement_clause(phrase);
            assert_eq!(p.discount_bps, None, "AR1 .118 must NEVER flatten '{phrase}'");
            assert!(
                p.dimension_rates.iter().any(|d| d.dimension == "text" && d.payable_bps == Some(8000)),
                "Expected text=80% in '{phrase}': {:?}",
                p.dimension_rates
            );
            assert!(
                p.dimension_rates.iter().any(|d| d.dimension == "image" && d.is_official_list),
                "Expected image=100% in '{phrase}': {:?}",
                p.dimension_rates
            );
            assert!(
                p.clause_issues.iter().any(|i| i.code == "multi_modality_exception_requires_review"),
                "Expected multi_modality_exception_requires_review for '{phrase}': {:?}",
                p.clause_issues
            );
        }

        // AR1 .119 (319): "本月八折" / "这个月八折" MUST set ThisMonthEndInclusive regardless of successor!
        for phrase in ["本月八折", "本月按官方价打八折", "这个月打八折", "20% off official list this month"] {
            let p = parse_procurement_clause(phrase);
            assert_eq!(p.discount_bps, Some(8000), "{phrase}: {p:?}");
            assert_eq!(
                p.schedule.end,
                Some(EndScheduleHint::ThisMonthEndInclusive),
                "AR1 .119: '{phrase}' MUST resolve ThisMonthEndInclusive"
            );
            assert!(p.clause_issues.is_empty(), "{phrase}: {:?}", p.clause_issues);
        }
        // Open-ended "本月起按官方价打八折" remains open-ended (no end bound).
        let open_from_this_month = parse_procurement_clause("本月起按官方价打八折");
        assert_eq!(open_from_this_month.discount_bps, Some(8000));
        assert_eq!(open_from_this_month.schedule.end, None);
    }
}
