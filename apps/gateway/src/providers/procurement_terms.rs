//! Server-side account-level procurement terms parsing, preview, authorization,
//! and read-only history (I1 .45 / N1 150–151 / P1 158–163 / .64).
//!
//! Security & commercial invariants:
//! - Private contract clauses are parsed strictly locally on the Niu server;
//!   never sent to any external parser.
//! - Discount clauses (e.g. "本账户标准文本按官方原价打七折") are parsed BEFORE
//!   unmodified list-price phrases, save independently as valid versioned terms,
//!   and NEVER force operators to convert percentages into per-model rates.
//! - Procurement basis is strictly separated from customer retail selling rates:
//!   no default retail markup is ever invented and operators are never asked to
//!   enter selling prices inside procurement terms.
//! - Net quotes / fixed net rates are NEVER discounted a second time.
//! - Multi-period, per-dimension-only, or negative/invalid clauses are flagged
//!   explicitly rather than greedily picking the first number.
//! - Account identity is derived strictly on the server from persisted credential
//!   evidence (never trusting client-supplied `verified_account_id` or guessing
//!   from `discovered.first()` / key hints).
//! - Standard-text modality scope (`kind = "standard_text"`) stays strictly
//!   separated from non-text modalities and is never silently expanded to all
//!   discovered models.

use std::collections::BTreeSet;

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use niu_storage::{
    NewCommercialSellingPolicy, NewProviderProcurementTerms, ProviderDiscoveredModelForTerms,
    vendor_account_scope_key,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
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

#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct ParsedClause {
    pub basis_kind: Option<String>,
    pub currency: Option<String>,
    pub discount_bps: Option<i32>,
    pub fixed_prompt_rate: Option<i64>,
    pub fixed_completion_rate: Option<i64>,
    pub fixed_cached_prompt_rate: Option<i64>,
    /// Explicitly stated pricing mode (`"floating"` or `"fixed"`), or `None` ("unspecified").
    pub pricing_mode: Option<String>,
    /// Explicitly recognized modality/contract scope (`"standard_text"`, `"all_discovered_account"`, etc.).
    pub scope_kind: Option<String>,
    pub exclude_clauses: Vec<String>,
    /// Blocking ambiguities or unsupported compound clauses that must be clarified
    /// rather than guessing or grabbing the first number.
    pub clause_issues: Vec<(&'static str, &'static str)>,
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
                if candidate != "-" {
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

fn parse_all_chinese_discounts_bps(text: &str) -> Vec<Result<i32, &'static str>> {
    let mut out = Vec::new();
    let mut offset = 0usize;
    while let Some(rel) = text[offset..].find('折') {
        let zhe_pos = offset + rel;
        offset = zhe_pos + '折'.len_utf8();
        let before = &text[..zhe_pos];
        let tail: String = before
            .chars()
            .rev()
            .take_while(|c| {
                c.is_ascii_digit()
                    || *c == '.'
                    || *c == '-'
                    || c.is_whitespace()
                    || matches!(
                        c,
                        '一' | '二' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '零' | '点' | '负'
                    )
            })
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let trimmed = tail.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('-') || trimmed.contains('负') {
            out.push(Err("negative_discount_invalid"));
            continue;
        }
        if trimmed.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            if let Ok(val) = trimmed.parse::<f64>()
                && val.is_finite()
            {
                let bps = if val <= 10.0 {
                    (val * 1000.0).round() as i32
                } else if val <= 100.0 {
                    (val * 100.0).round() as i32
                } else {
                    out.push(Err("discount_out_of_range"));
                    continue;
                };
                if (1..=10000).contains(&bps) {
                    out.push(Ok(bps));
                } else {
                    out.push(Err("discount_out_of_range"));
                }
            }
            continue;
        }
        let digit = |c: char| -> Option<i32> {
            match c {
                '零' => Some(0),
                '一' => Some(1),
                '二' => Some(2),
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
            _ => None,
        };
        if let Some(v) = bps {
            if (1..=10000).contains(&v) {
                out.push(Ok(v));
            } else {
                out.push(Err("discount_out_of_range"));
            }
        }
    }
    out
}

/// Pure-local deterministic parser for natural-language or clause-based procurement
/// statements (EN + zh-CN). Never calls external parsers, never guesses unstated terms,
/// never silently collapses multi-period/per-dimension/negative clauses into the first number.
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
        parsed.clause_issues.push((
            "retail_mixed_with_procurement",
            "Customer selling prices are managed separately from provider procurement terms.",
        ));
    }

    // 6. Check net quote vs secondary discount contradiction (I1: never discount a net quote twice).
    let mentions_net = trimmed.contains("净价")
        || trimmed.contains("净报价")
        || trimmed.contains("含折扣净价")
        || lower.contains("net quote")
        || lower.contains("net rate");

    // 7. Parse ALL discount expressions BEFORE checking unmodified "官方原价"!
    //    This ensures "本账户标准文本按官方原价打七折" resolves to 7000 bps (70%), NOT 10000 bps!
    let mut discounts: Vec<i32> = Vec::new();
    for res in parse_all_chinese_discounts_bps(trimmed) {
        match res {
            Ok(bps) => discounts.push(bps),
            Err(code) => parsed
                .clause_issues
                .push((code, "Discount value must be between 0% and 100%.")),
        }
    }
    // English "X% off" (may appear multiple times in a multi-period clause!)
    {
        let mut search = 0usize;
        while let Some(rel) = lower[search..].find("% off") {
            let off_pos = search + rel;
            search = off_pos + 5;
            let before = &trimmed[..off_pos];
            let num: String = before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            if num.starts_with('-') {
                parsed.clause_issues.push((
                    "negative_discount_invalid",
                    "Discount percentage cannot be negative.",
                ));
            } else if let Ok(pct) = num.parse::<f64>()
                && pct.is_finite()
                && (0.0..=100.0).contains(&pct)
            {
                discounts.push(((100.0 - pct) * 100.0).round() as i32);
            }
        }
    }
    // Explicit "70% of official" / "官方价 70%"
    if discounts.is_empty() && (lower.contains("official") || trimmed.contains("官方")) {
        let mut search = 0usize;
        while let Some(rel) = trimmed[search..].find('%') {
            let pct_pos = search + rel;
            search = pct_pos + 1;
            let before = &trimmed[..pct_pos];
            let num: String = before
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            if num.starts_with('-') {
                parsed.clause_issues.push((
                    "negative_discount_invalid",
                    "Percentage cannot be negative.",
                ));
            } else if let Ok(pct) = num.parse::<f64>()
                && pct.is_finite()
                && (1.0..=100.0).contains(&pct)
            {
                discounts.push((pct * 100.0).round() as i32);
            }
        }
    }

    // Multiple distinct discounts in one clause (e.g. multi-period "本期7折、下期6.5折" or per-dimension "输入7折、输出8折")
    // MUST NOT greedily take the first number! Flag explicitly so each period/dimension is captured accurately.
    let unique_discounts: BTreeSet<i32> = discounts.iter().copied().collect();
    if unique_discounts.len() > 1 {
        parsed.clause_issues.push((
            "multi_rate_or_multi_period_clause",
            "This statement contains multiple distinct discounts (such as separate periods or input/output dimensions). Enter one effective period per submission.",
        ));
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
        parsed.clause_issues.push((
            "negative_rate_invalid",
            "Procurement token rates cannot be negative.",
        ));
    }
    if prompt_nums.len() > 1 || completion_nums.len() > 1 {
        parsed.clause_issues.push((
            "multi_rate_or_multi_period_clause",
            "Multiple input or output rates were detected in one statement; enter one effective period or rate per submission.",
        ));
    }

    // Distinguish per-dimension discount (e.g. "仅输入打七折") from per-1M token rate.
    let mentions_dimension_only_discount = !discounts.is_empty()
        && ((trimmed.contains("仅输入") || trimmed.contains("仅输出"))
            || (trimmed.contains("输入") && !trimmed.contains("输出") && prompt_nums.is_empty())
            || (trimmed.contains("输出") && !trimmed.contains("输入") && completion_nums.is_empty()));
    if mentions_dimension_only_discount {
        parsed.clause_issues.push((
            "partial_dimension_discount",
            "Specify whether this discount applies to both input and output dimensions or only specific billable dimensions.",
        ));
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

    if mentions_net && !discounts.is_empty() && !has_fixed_rates {
        parsed.clause_issues.push((
            "net_quote_cannot_re_discount",
            "A net quote already includes its agreed discount and cannot have a second discount applied.",
        ));
    }

    // Explicit contractual zero-upstream-fee statement (e.g. "这台自建服务不收取费用" / "本地无上游费用" / "self-hosted no upstream fee").
    // Requires explicit wording — NEVER inferred from local URL, personal account, or unlimited_credit (R1 / W1).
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
    if explicit_zero_upstream_fee && !has_fixed_rates && discounts.is_empty() {
        parsed.basis_kind = Some("internal_operating".to_owned());
        parsed.fixed_prompt_rate = Some(0);
        parsed.fixed_completion_rate = Some(0);
        return parsed;
    }

    if has_fixed_rates {
        if !discounts.is_empty() {
            parsed.clause_issues.push((
                "net_quote_cannot_re_discount",
                "Fixed net rates cannot be combined with a secondary discount percentage.",
            ));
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
    if unique_discounts.len() == 1 {
        let bps = *unique_discounts.iter().next().unwrap();
        parsed.basis_kind = Some(if bps == 10000 {
            "official_list".to_owned()
        } else {
            "discount_off_official".to_owned()
        });
        parsed.discount_bps = Some(bps);
        return parsed;
    }

    // Unmodified official list price ONLY when NO discount word/factor is present!
    let mentions_discount_word =
        trimmed.contains('折') || lower.contains("discount") || lower.contains("% off");
    if !mentions_discount_word
        && (trimmed.contains("官方原价")
            || lower.contains("official list price")
            || lower.contains("100% of official"))
    {
        parsed.basis_kind = Some("official_list".to_owned());
        parsed.discount_bps = Some(10000);
    }

    parsed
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
    /// without server-verified shared account ownership (P1 / I1 .45).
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
    /// Optional single-confirmation selling policy authorized in the same read-back (R1 172–173).
    #[serde(default)]
    pub selling_authorization: Option<SellingAuthorizationInput>,
}

struct ResolvedTermsDraft {
    account_scope_key: String,
    account_verified: bool,
    scope_key: String,
    model_scope: Value,
    basis_kind: Option<String>,
    currency: String,
    discount_bps: Option<i32>,
    fixed_prompt_rate: Option<i64>,
    fixed_completion_rate: Option<i64>,
    fixed_cached_prompt_rate: Option<i64>,
    pricing_mode: String,
    source_timezone: String,
    missing_facts: Vec<Value>,
    reference_status: &'static str,
    covered_models: Vec<Value>,
    ready_to_authorize: bool,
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

    let basis_kind = input
        .basis_kind
        .clone()
        .or(parsed.basis_kind)
        .or_else(|| {
            if fixed_prompt_rate.is_some() || fixed_completion_rate.is_some() {
                Some("fixed_net_rate".to_owned())
            } else {
                None
            }
        });

    let discount_bps = if matches!(
        basis_kind.as_deref(),
        Some("fixed_net_rate" | "internal_operating")
    ) {
        None
    } else {
        input.discount_bps.or(parsed.discount_bps)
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

    let enabled_vendors = state
        .store
        .provider_enabled_vendor_accounts(provider_id)
        .await
        .map_err(ApiError::from_store)?;
    let discovered = state
        .store
        .provider_discovered_models_for_terms(provider_id)
        .await
        .map_err(ApiError::from_store)?;

    let mut missing_facts: Vec<Value> = Vec::new();
    for (code, msg) in &parsed.clause_issues {
        missing_facts.push(json!({
            "field": "clause_text",
            "code": code,
            "message": msg,
        }));
    }

    // Server-derived account scope ONLY — NEVER use `discovered.first()` or client-supplied
    // `verified_account_id` as proof of shared account identity (I1 .45 / P1 .64)!
    let (account_scope_key, account_verified) = if let Some(requested_vid) = input.vendor_id {
        if let Some((vid, rev, _)) = enabled_vendors.iter().find(|(id, _, _)| *id == requested_vid)
        {
            vendor_account_scope_key(*vid, *rev, None)
        } else {
            missing_facts.push(json!({
                "field": "vendor_id",
                "code": "target_credential_not_found",
                "message": "The selected API key does not belong to this provider or is paused.",
            }));
            (format!("provider:{provider_id}:unassigned"), false)
        }
    } else if enabled_vendors.len() == 1 {
        let (vid, rev, _) = &enabled_vendors[0];
        vendor_account_scope_key(*vid, *rev, None)
    } else if enabled_vendors.len() > 1 {
        missing_facts.push(json!({
            "field": "vendor_id",
            "code": "multiple_unverified_accounts",
            "message": "Multiple keys exist under this provider without verified shared account ownership; select the key this agreement applies to.",
        }));
        (format!("provider:{provider_id}:ambiguous"), false)
    } else {
        missing_facts.push(json!({
            "field": "vendor_id",
            "code": "no_active_credential",
            "message": "Connect and enable an API key before attaching procurement terms.",
        }));
        (format!("provider:{provider_id}:unassigned"), false)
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
                use sha2::{Digest, Sha256};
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
            // For an explicit custom fixed-rate account with discovered models, scope explicitly
            // to the listed discovered models (never silently expanding to future unrelated models).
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
                    use sha2::{Digest, Sha256};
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
    let reference_status = match basis_kind.as_deref() {
        None => {
            missing_facts.push(json!({
                "field": "procurement_basis",
                "code": "missing_procurement_basis",
                "message": "Describe your agreed discount off official list price (e.g. 70% of official list) or explicit per-1M input/output procurement rates.",
            }));
            "missing_basis"
        }
        Some("fixed_net_rate" | "internal_operating") => {
            if fixed_prompt_rate.is_none() {
                missing_facts.push(json!({
                    "field": "prompt_rate",
                    "code": "missing_prompt_rate",
                    "message": "Specify the input procurement rate per 1M tokens.",
                }));
            }
            if fixed_completion_rate.is_none() {
                missing_facts.push(json!({
                    "field": "completion_rate",
                    "code": "missing_completion_rate",
                    "message": "Specify the output procurement rate per 1M tokens (or state output is free).",
                }));
            }
            "direct_net_rates"
        }
        Some("discount_off_official" | "official_list") => {
            if discount_bps.is_none() {
                missing_facts.push(json!({
                    "field": "discount_bps",
                    "code": "missing_discount_factor",
                    "message": "Specify the agreed percentage of official list price.",
                }));
                "missing_basis"
            } else {
                // Valid official-list discount agreement saves independently! Missing official
                // reference price sheets are resolved in the background while keeping valid
                // existing supply unaffected (I1 .45).
                "official_reference_pending_background"
            }
        }
        Some(_) => {
            missing_facts.push(json!({
                "field": "basis_kind",
                "code": "invalid_basis_kind",
                "message": "Unsupported procurement basis type.",
            }));
            "missing_basis"
        }
    };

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

    let ready_to_authorize = missing_facts.is_empty();

    Ok((
        ResolvedTermsDraft {
            account_scope_key,
            account_verified,
            scope_key,
            model_scope,
            basis_kind,
            currency,
            discount_bps,
            fixed_prompt_rate,
            fixed_completion_rate,
            fixed_cached_prompt_rate,
            pricing_mode,
            source_timezone,
            missing_facts,
            reference_status,
            covered_models,
            ready_to_authorize,
        },
        discovered,
    ))
}

/// Read-only list of versioned account procurement terms and models awaiting pricing
/// (`GET /api/v1/admin/providers/{provider}/terms`, P1 158–163 / N1 150).
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/{provider}/terms",
///   "method": "get",
///   "operation": {
///     "operationId": "listProviderProcurementTerms",
///     "tags": ["Providers"],
///     "summary": "List versioned account procurement terms and awaiting-pricing models",
///     "description": "Platform administration only. Read-only view of account-scoped, effective-window versioned procurement terms (active, scheduled future, and historical) and models currently awaiting procurement basis. Never exposes procurement details to customer APIs.",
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
    let enabled_keys = state
        .store
        .provider_enabled_vendor_accounts(provider)
        .await
        .map_err(ApiError::from_store)?;
    let platform_currency = state
        .store
        .platform_currency()
        .await
        .map_err(ApiError::from_store)?
        .unwrap_or_else(|| "USD".to_owned());
    Ok(Json(json!({
        "data": terms,
        "discovered_models": discovered,
        "enabled_keys": enabled_keys.into_iter().map(|(id, rev, hint)| json!({
            "vendor_id": id,
            "credential_version": rev,
            "credential_hint": hint,
        })).collect::<Vec<_>>(),
        "platform_currency": platform_currency,
    })))
}

/// Pure read-only preview of proposed account procurement terms (`POST /api/v1/admin/providers/{provider}/terms/preview`, I1 120–121 / N1 151).
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/{provider}/terms/preview",
///   "method": "post",
///   "operation": {
///     "operationId": "previewProviderProcurementTerms",
///     "tags": ["Providers"],
///     "summary": "Parse and preview account-level procurement terms without writing",
///     "description": "Platform administration only. Parses natural-language clauses or structured rates locally on the Niu server without external parser calls. Saves valid discount agreements independently without requiring manual per-model conversion, preserves existing customer retail prices, never invents a default markup, and reports only specific missing or ambiguous clause facts.",
///     "security": [{"bearerAuth": []}],
///     "parameters": [
///       { "name": "provider", "in": "path", "required": true, "schema": { "type": "string", "format": "uuid" } }
///     ],
///     "requestBody": {
///       "required": true,
///       "content": { "application/json": { "schema": { "type": "object" } } }
///     },
///     "responses": {
///       "200": { "description": "Read-only preview of parsed scope, basis, and missing facts." }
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
            "reference_status": draft.reference_status,
            "account_scope_key": draft.account_scope_key,
            "account_verified": draft.account_verified,
            "scope_key": draft.scope_key,
            "model_scope": draft.model_scope,
            "basis_kind": draft.basis_kind,
            "currency": draft.currency,
            "discount_bps": draft.discount_bps,
            "fixed_prompt_rate_nanos": draft.fixed_prompt_rate.map(|v| v.to_string()),
            "fixed_completion_rate_nanos": draft.fixed_completion_rate.map(|v| v.to_string()),
            "fixed_prompt_per_million": draft.fixed_prompt_rate.map(format_nanos_per_million),
            "fixed_completion_per_million": draft.fixed_completion_rate.map(format_nanos_per_million),
            "pricing_mode": draft.pricing_mode,
            "source_timezone": draft.source_timezone,
            "missing_facts": draft.missing_facts,
            "covered_models": draft.covered_models,
            "selling_authorization_proposal": selling_authorization_proposal,
        }
    })))
}

/// Authorize and persist account-level procurement terms, then immediately trigger
/// automatic route, offer, bounded live verification, and routing registry publication
/// (`POST /api/v1/admin/providers/{provider}/terms`, I1 .45 / N1 151 / P1 .64).
/// ```openapi
/// {
///   "path": "/api/v1/admin/providers/{provider}/terms",
///   "method": "post",
///   "operation": {
///     "operationId": "authorizeProviderProcurementTerms",
///     "tags": ["Providers"],
///     "summary": "Authorize account-level procurement terms and automatically reconcile covered models",
///     "description": "Platform administration only. Persists a versioned, server-account-scoped, time-bounded procurement agreement without prematurely invalidating non-overlapping future contracts, preserves existing customer retail prices without silently modifying them, and triggers automatic route materialization, bounded live verification, and routing registry publication.",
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
///       "400": { "description": "Incomplete or ambiguous pricing terms." },
///       "409": { "description": "Effective window overlaps an existing scheduled future contract." }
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
    if !draft.ready_to_authorize {
        return Err(ApiError::invalid_request(
            "Procurement terms are incomplete or ambiguous; resolve the reported clause details before confirming.",
        ));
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
                ApiError::invalid_request("Select a workspace for workspace-scoped selling authorization.")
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
        // W1 209–210 / P0 .78: NEVER silently inherit `standard_text` or cover future
        // additions for inline selling authorization. Enforce explicit exact-model scope
        // and reject stale or unrelated models!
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
                if exact_models.is_empty() && sa.scope_kind.is_none() {
                    // Legacy caller compatibility ONLY when `draft.model_scope` already resolved
                    // to explicit concrete models; NEVER silently widen to `standard_text`!
                    if let Some(arr) = draft.model_scope.get("models").and_then(Value::as_array) {
                        exact_models = arr
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_owned)
                            .collect();
                    }
                }
                exact_models.sort();
                exact_models.dedup();
                if exact_models.is_empty() {
                    return Err(ApiError::invalid_request(
                        "Explicitly list the current models covered by this selling authorization.",
                    ));
                }
                // Reject stale or unrelated model scopes that are no longer discovered on this provider!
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
                    use sha2::{Digest, Sha256};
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
                effective_from_rfc3339: input.effective_from.clone(),
                effective_until_rfc3339: input.effective_until.clone(),
                source_timezone: draft.source_timezone.clone(),
                clause_text: input.clause_text.clone(),
                parsed_summary: json!({
                    "reference_status": draft.reference_status,
                    "covered_models": draft.covered_models,
                }),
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

    // Durable enqueue already ran inside `save_provider_procurement_terms` and
    // `save_commercial_selling_policy`; wake the background readiness worker immediately
    // and return 201 without blocking the HTTP request on sequential upstream probes (.59/.65).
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
        // Critical I1 .45 regression: "按官方原价打七折" MUST parse as 70% (7000 bps),
        // NOT full price (10000 bps), and MUST scope to standard_text without assuming floating!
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

        // Fixed net rates (EN + zh-CN) never carry a discount factor or invent retail markup.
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

        // Multi-period statement MUST be flagged rather than grabbing only the first discount!
        let multi = parse_procurement_clause("本月按官方价 7 折，下月起按官方价 6.5 折");
        assert!(
            multi
                .clause_issues
                .iter()
                .any(|(c, _)| *c == "multi_rate_or_multi_period_clause")
        );

        // Net quote + discount MUST be rejected (never double-discount).
        let double_disc = parse_procurement_clause("含折扣净报价再打七折");
        assert!(
            double_disc
                .clause_issues
                .iter()
                .any(|(c, _)| *c == "net_quote_cannot_re_discount")
        );

        // W1 207–209: explicit zero-fee local statement and concise discount phrase.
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

        // Mixing customer retail price into procurement clause MUST be flagged.
        let mixed_retail = parse_procurement_clause("采购按官方价七折，客户售价按原价");
        assert!(
            mixed_retail
                .clause_issues
                .iter()
                .any(|(c, _)| *c == "retail_mixed_with_procurement")
        );
    }
}
