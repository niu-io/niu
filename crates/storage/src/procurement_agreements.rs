//! Deterministic procurement contract & agreement engine:
//! - Account- and credential-revision-scoped agreements (never leaking across
//!   unproven accounts or sibling same-last4 keys; monthly minimums counted once per account)
//! - Exact half-open `[effective_from, effective_until)` intervals with explicit timezone
//! - Exact rational (`numerator / denominator`) arithmetic — zero binary floating point
//! - Deterministic human-expression parser with strict draft fallback on ambiguity/negation
//! - Percentage multipliers ONLY permitted against verified `official_list` basis
//! - Optimistic concurrency (`expected_revision`) returning current active agreement on 409
//! - Clean separation of `missing_agreement` vs `awaiting_official_reference`
//! - Complete multi-term schedule readback (active + scheduled/future + caps + minimums + restoration)

use crate::{OperatorAuditActor, Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StructuredProcurementTerm {
    pub term_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applies_to_dimension: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplier_num: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiplier_den: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold_nanos: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_amount_nanos: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap_tokens: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap_months: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_spend_nanos: Option<i64>,
    #[serde(default)]
    pub account_shared: bool,
    pub effective_from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_until: Option<String>,
    #[serde(default)]
    pub metadata: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ParsedProcurementExpression {
    pub raw_expression: String,
    pub intent: String, // "create_or_update" | "cancel_target" | "draft_only"
    pub parse_status: String, // "deterministic" | "draft_ambiguous" | "draft_unsupported"
    pub terms: Vec<StructuredProcurementTerm>,
    pub parse_gaps: Vec<String>,
    pub requires_verified_official_basis: bool,
    pub computation_tree: Value,
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ProcurementAgreementRecord {
    pub id: Uuid,
    pub provider_id: Uuid,
    pub vendor_id: Option<Uuid>,
    pub vendor_revision: Option<i64>,
    pub account_scope_key: Option<String>,
    pub scope_kind: String,
    pub model_aliases: Vec<String>,
    pub basis_kind: String,
    pub currency: String,
    pub timezone: String,
    pub effective_from: String,
    pub effective_until: Option<String>,
    pub status: String,
    pub pricing_wait_status: String,
    pub revision: i64,
    pub raw_expression: Option<String>,
    pub parse_status: String,
    pub parse_gaps: Value,
    pub terms_json: Value,
    pub computation_tree: Value,
    pub created_by_kind: String,
    pub created_by_id: Option<Uuid>,
    pub created_at: String,
    pub updated_at: String,
    pub cancelled_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcurementAgreementConflict {
    pub active_agreement: ProcurementAgreementRecord,
    pub message: String,
}

#[derive(Debug)]
pub enum UpsertProcurementAgreementOutcome {
    Saved(ProcurementAgreementRecord),
    Conflict(ProcurementAgreementConflict),
}

pub struct UpsertProcurementAgreementInput<'a> {
    pub provider_id: Uuid,
    pub vendor_id: Option<Uuid>,
    pub vendor_revision: Option<i64>,
    pub account_scope_key: Option<&'a str>,
    pub scope_kind: &'a str,
    pub model_aliases: &'a [String],
    pub basis_kind: &'a str,
    pub currency: &'a str,
    pub timezone: &'a str,
    pub effective_from: &'a str,
    pub effective_until: Option<&'a str>,
    pub status: &'a str,
    pub pricing_wait_status: &'a str,
    pub expected_revision: Option<i64>,
    pub raw_expression: Option<&'a str>,
    pub parse_status: &'a str,
    pub parse_gaps: &'a Value,
    pub terms: &'a [StructuredProcurementTerm],
    pub computation_tree: &'a Value,
    pub idempotency_key: Uuid,
    pub actor: OperatorAuditActor,
}

/// Apply an exact rational multiplier (`num / den`) to a non-negative nanounit rate
/// using exact 128-bit integer arithmetic with round-half-up, never rounding a positive
/// base rate with a positive multiplier down to `0`.
pub fn apply_exact_rational_nanos(base_nanos: i64, num: i64, den: i64) -> Option<i64> {
    if base_nanos < 0 || num < 0 || den <= 0 {
        return None;
    }
    if base_nanos == 0 || num == 0 {
        return Some(0);
    }
    let scaled = i128::from(base_nanos).checked_mul(i128::from(num))?;
    let den_128 = i128::from(den);
    let rounded = scaled.checked_add(den_128 / 2)? / den_128;
    let clamped = if rounded == 0 { 1 } else { rounded };
    i64::try_from(clamped).ok()
}

fn parse_first_decimal_to_nanos(text: &str) -> Option<i64> {
    let mut digits = String::new();
    let mut started = false;
    let mut seen_dot = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            started = true;
            digits.push(ch);
        } else if ch == '.' && started && !seen_dot {
            seen_dot = true;
            digits.push(ch);
        } else if started {
            break;
        }
    }
    if digits.is_empty() || digits.ends_with('.') {
        return None;
    }
    let (whole_str, frac_str) = match digits.split_once('.') {
        Some((w, f)) => (w, f),
        None => (digits.as_str(), ""),
    };
    if frac_str.len() > 9 {
        return None;
    }
    let whole: i128 = whole_str.parse().ok()?;
    let mut frac: i128 = 0;
    let mut place: i128 = 100_000_000;
    for b in frac_str.bytes() {
        frac = frac.checked_add(i128::from(b - b'0').checked_mul(place)?)?;
        place /= 10;
    }
    i64::try_from(whole.checked_mul(1_000_000_000)?.checked_add(frac)?).ok()
}

fn detect_currency_code(clause_lower: &str) -> Option<&'static str> {
    if clause_lower.contains("usd")
        || clause_lower.contains("美元")
        || clause_lower.contains("美金")
        || clause_lower.contains('$')
    {
        Some("USD")
    } else if clause_lower.contains("cny")
        || clause_lower.contains("rmb")
        || clause_lower.contains("人民币")
        || clause_lower.contains("元")
        || clause_lower.contains('¥')
        || clause_lower.contains('￥')
    {
        Some("CNY")
    } else if clause_lower.contains("eur")
        || clause_lower.contains("欧元")
        || clause_lower.contains('€')
    {
        Some("EUR")
    } else if clause_lower.contains("gbp")
        || clause_lower.contains("英镑")
        || clause_lower.contains('£')
    {
        Some("GBP")
    } else if clause_lower.contains("jpy") || clause_lower.contains("日元") {
        Some("JPY")
    } else {
        None
    }
}

fn detect_dimension_name(clause_lower: &str) -> Option<&'static str> {
    if clause_lower.contains("图片") || clause_lower.contains("image") {
        Some("image_input_tokens")
    } else if clause_lower.contains("音频") || clause_lower.contains("audio") {
        Some("audio_input_tokens")
    } else if clause_lower.contains("缓存读")
        || clause_lower.contains("缓存输入")
        || clause_lower.contains("cache read")
        || clause_lower.contains("cached input")
        || clause_lower.contains("cached prompt")
    {
        Some("cached_input_tokens")
    } else if clause_lower.contains("缓存写") || clause_lower.contains("cache write") {
        Some("cache_write_tokens")
    } else if clause_lower.contains("推理")
        || clause_lower.contains("思考")
        || clause_lower.contains("reasoning")
    {
        Some("reasoning_tokens")
    } else if clause_lower.contains("输入")
        || clause_lower.contains("input")
        || clause_lower.contains("prompt")
    {
        Some("input_tokens")
    } else if clause_lower.contains("输出")
        || clause_lower.contains("output")
        || clause_lower.contains("completion")
    {
        Some("output_tokens")
    } else {
        None
    }
}

/// Parse an explicit direct per-token unit rate clause such as:
/// - "每百万输入 1 美元" / "每百万输出 2 美元"
/// - "每100万输入 0.5 美元" / "输出免费"
/// - "$1 per 1M input tokens" / "$2 / 1M output"
/// - "每千输入 0.001 美元" (converted via exact integer multiplication to per-1M nanos)
///
/// Returns `Ok(Some((dimension, rate_per_1m_nanos, currency)))`, `Ok(None)` if this
/// clause is not a unit-rate clause, or `Err(gap_code)` if a unit-rate intent is
/// missing explicit unit or currency.
type DirectUnitRateMatch = (&'static str, i64, Option<&'static str>);

fn parse_direct_unit_rate_clause(clause: &str) -> Result<Option<DirectUnitRateMatch>, String> {
    let lower = clause.to_ascii_lowercase();
    let Some(dim) = detect_dimension_name(&lower) else {
        return Ok(None);
    };
    // Explicit free single dimension ("输出免费", "output free", "input $0 / 1M").
    if lower.contains("免费") || lower.contains("免收费") || lower.contains("free") {
        return Ok(Some((dim, 0, detect_currency_code(&lower))));
    }

    let currency = detect_currency_code(&lower);
    let is_per_1m = lower.contains("每百万")
        || lower.contains("百万")
        || lower.contains("每100万")
        || lower.contains("100万")
        || lower.contains("per 1m")
        || lower.contains("/1m")
        || lower.contains("/ 1m")
        || lower.contains("1m ")
        || lower.contains("1m\t")
        || lower.ends_with("1m")
        || lower.contains("per million")
        || lower.contains("1,000,000")
        || lower.contains("/m");
    let is_per_1k = !is_per_1m
        && (lower.contains("每千")
            || lower.contains("per 1k")
            || lower.contains("/1k")
            || lower.contains("/ 1k")
            || lower.contains("per thousand")
            || lower.contains("1,000"));

    // Strip unit-quantity tokens BEFORE reading the numeric price so "1M" / "100万" / "1K"
    // is never misread as the price amount!
    let stripped_for_amount = lower
        .replace("1,000,000", " ")
        .replace("100万", " ")
        .replace("per 1m", " ")
        .replace("/ 1m", " ")
        .replace("/1m", " ")
        .replace("1m ", " ")
        .replace("1,000", " ")
        .replace("per 1k", " ")
        .replace("/ 1k", " ")
        .replace("/1k", " ")
        .replace("1k ", " ");
    let stripped_for_amount = stripped_for_amount
        .strip_suffix("1m")
        .or_else(|| stripped_for_amount.strip_suffix("1k"))
        .unwrap_or(&stripped_for_amount);

    // If this looks like a percentage multiplier clause (e.g. "输入八折", "输入80%"), let the multiplier branch handle it.
    if (lower.contains('折')
        || lower.contains('%')
        || lower.contains("下浮")
        || lower.contains("上浮"))
        && currency.is_none()
        && !is_per_1m
        && !is_per_1k
    {
        return Ok(None);
    }

    let Some(raw_amount_nanos) = parse_first_decimal_to_nanos(stripped_for_amount) else {
        if is_per_1m || is_per_1k || currency.is_some() {
            return Err(format!("gap:missing_amount:{clause}"));
        }
        return Ok(None);
    };

    if !is_per_1m && !is_per_1k {
        if currency.is_some() {
            return Err(format!("gap:missing_unit:{clause}"));
        }
        return Ok(None);
    }
    let Some(cur) = currency else {
        return Err(format!("gap:missing_currency:{clause}"));
    };

    let per_1m_nanos = if is_per_1k {
        i64::try_from(
            i128::from(raw_amount_nanos)
                .checked_mul(1_000)
                .ok_or_else(|| format!("gap:amount_overflow:{clause}"))?,
        )
        .map_err(|_| format!("gap:amount_overflow:{clause}"))?
    } else {
        raw_amount_nanos
    };
    Ok(Some((dim, per_1m_nanos, Some(cur))))
}

fn parse_chinese_multiplier_bps(clause: &str) -> Option<i64> {
    let lower = clause.to_ascii_lowercase();
    // Explicit "下浮二成" / "下浮20%" / "20% off" -> 8000 bps (0.8)
    if lower.contains("下浮二成") || lower.contains("下浮2成") {
        return Some(8_000);
    }
    if lower.contains("下浮三成") || lower.contains("下浮3成") {
        return Some(7_000);
    }
    if lower.contains("下浮一成") || lower.contains("下浮1成") {
        return Some(9_000);
    }
    if lower.contains("上浮二成") || lower.contains("上浮2成") {
        return Some(12_000);
    }
    if lower.contains("上浮一成") || lower.contains("上浮1成") {
        return Some(11_000);
    }
    if lower.contains("上浮三成") || lower.contains("上浮3成") {
        return Some(13_000);
    }
    if let Some(pos) = lower.find("下浮") {
        let tail = &lower[pos + "下浮".len()..];
        if let Some(pct_pos) = tail.find('%')
            && let Ok(pct) = tail[..pct_pos].trim().parse::<f64>()
            && pct > 0.0
            && pct < 100.0
        {
            return Some(((100.0 - pct) * 100.0).round() as i64);
        }
    }
    if let Some(pos) = lower.find("上浮") {
        let tail = &lower[pos + "上浮".len()..];
        if let Some(pct_pos) = tail.find('%')
            && let Ok(pct) = tail[..pct_pos].trim().parse::<f64>()
            && pct > 0.0
            && pct <= 900.0
        {
            return Some(((100.0 + pct) * 100.0).round() as i64);
        }
    }
    if let Some(pos) = lower.find("% off") {
        let head = lower[..pos].trim();
        let num_str: String = head
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if let Ok(pct) = num_str.parse::<f64>()
            && pct > 0.0
            && pct < 100.0
        {
            return Some(((100.0 - pct) * 100.0).round() as i64);
        }
    }
    if lower.contains("九折") || lower.contains("9折") {
        return Some(9_000);
    }
    if lower.contains("八五折") || lower.contains("85折") || lower.contains("8.5折") {
        return Some(8_500);
    }
    if lower.contains("八折") || lower.contains("8折") {
        return Some(8_000);
    }
    if lower.contains("七五折") || lower.contains("75折") || lower.contains("7.5折") {
        return Some(7_500);
    }
    if lower.contains("七折") || lower.contains("7折") {
        return Some(7_000);
    }
    if lower.contains("六折") || lower.contains("6折") {
        return Some(6_000);
    }
    if lower.contains("五折") || lower.contains("5折") || lower.contains("半价") {
        return Some(5_000);
    }
    if lower.contains("原价") || lower.contains("full price") || lower.contains("100%") {
        return Some(10_000);
    }
    if let Some(pos) = lower.find('%') {
        let head = lower[..pos].trim();
        let num_str: String = head
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        if let Ok(pct) = num_str.parse::<f64>()
            && pct > 0.0
            && pct <= 1000.0
        {
            return Some((pct * 100.0).round() as i64);
        }
    }
    None
}

/// Deterministic natural-language parser for human procurement expressions:
/// - "下浮二成" / "按原价 80%" / "八折" -> `8000 / 10000` (0.8)
/// - "上浮二成" -> `12000 / 10000` (1.2)
/// - "本月输入八折，图片原价" -> explicit `dimension_override(input_tokens = 8000/10000)`
///   and `dimension_override(image_input_tokens = 10000/10000)` keeping other dimensions at 100%
/// - "取消八折" / "cancel discount" -> `intent = "cancel_target"` (NEVER creates a new discount!)
/// - "满一万后另付三百" -> `surcharge_threshold(threshold, extra)` (never collapsed into a multiplier!)
/// - "首百万" / "前三个月" / "每月保底" / "季度返利" -> distinct structured terms
/// - Any negation, conflict, vague phrase ("差不多"/"大约"/"视情况"), or unparseable syntax ->
///   returns `parse_status = "draft_ambiguous"` or `"draft_unsupported"` with exact `parse_gaps`!
pub fn parse_procurement_expression(
    raw: &str,
    default_effective_from: &str,
    default_effective_until: Option<&str>,
) -> ParsedProcurementExpression {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ParsedProcurementExpression {
            raw_expression: trimmed.to_owned(),
            intent: "draft_only".to_owned(),
            parse_status: "draft_ambiguous".to_owned(),
            terms: vec![],
            parse_gaps: vec!["Agreement expression is empty.".to_owned()],
            requires_verified_official_basis: false,
            computation_tree: json!({"status": "empty"}),
        };
    }

    let lower = trimmed.to_ascii_lowercase();

    // 1. Explicit cancellation / negation ("取消八折", "撤销折扣", "cancel 20% off", "不再打折")
    if lower.contains("取消")
        || lower.contains("撤销")
        || lower.contains("不再打折")
        || lower.contains("cancel ")
        || lower.starts_with("cancel")
        || lower.contains("remove discount")
    {
        return ParsedProcurementExpression {
            raw_expression: trimmed.to_owned(),
            intent: "cancel_target".to_owned(),
            parse_status: "deterministic".to_owned(),
            terms: vec![],
            parse_gaps: vec![],
            requires_verified_official_basis: false,
            computation_tree: json!({
                "action": "cancel_target_agreement",
                "creates_new_discount": false,
                "original_phrase": trimmed,
            }),
        };
    }

    // 2. Ambiguous / contradictory / vague wording MUST stay in draft mode!
    let mut parse_gaps: Vec<String> = Vec::new();
    for vague in [
        "大约",
        "差不多",
        "左右",
        "视情况",
        "待定",
        "可能",
        "大概",
        "approx",
        "maybe",
        "tbd",
        "depends",
    ] {
        if lower.contains(vague) {
            parse_gaps.push(format!(
                "Ambiguous qualifier '{vague}' in '{trimmed}' cannot be activated deterministically."
            ));
        }
    }
    if lower.contains("不打折") && (lower.contains("折") && !lower.replace("不打折", "").is_empty())
    {
        // Only flag contradiction if another discount token also appears alongside "不打折".
        let stripped = lower.replace("不打折", "");
        if parse_chinese_multiplier_bps(&stripped).is_some() {
            parse_gaps.push(format!(
                "Conflicting negation ('不打折') and discount in '{trimmed}'."
            ));
        }
    }

    let mut terms: Vec<StructuredProcurementTerm> = Vec::new();
    let mut requires_verified_official_basis = false;
    let mut detected_currencies: std::collections::BTreeSet<&'static str> =
        std::collections::BTreeSet::new();
    let mut has_direct_unit_rate = false;

    // Split multi-clause sentences cleanly on Chinese/ASCII punctuation.
    let clauses: Vec<&str> = trimmed
        .split(['，', ',', '；', ';', '。', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    for clause in &clauses {
        let cl = clause.to_ascii_lowercase();

        // A. Surcharge threshold ("满一万后另付三百" / "满10000另付300")
        if (cl.contains("满") && (cl.contains("另付") || cl.contains("加收")))
            || (cl.contains("over") && cl.contains("plus"))
        {
            let threshold_nanos = if cl.contains("一万") {
                Some(10_000_000_000_000_i64)
            } else {
                parse_first_decimal_to_nanos(&cl)
            };
            let extra_tail = cl
                .split("另付")
                .nth(1)
                .or_else(|| cl.split("加收").nth(1))
                .or_else(|| cl.split("plus").nth(1))
                .unwrap_or("");
            let extra_nanos = if extra_tail.contains("三百") {
                Some(300_000_000_000_i64)
            } else {
                parse_first_decimal_to_nanos(extra_tail)
            };
            if let (Some(th), Some(ex)) = (threshold_nanos, extra_nanos) {
                terms.push(StructuredProcurementTerm {
                    term_kind: "surcharge_threshold".to_owned(),
                    applies_to_dimension: None,
                    multiplier_num: None,
                    multiplier_den: None,
                    threshold_nanos: Some(th),
                    extra_amount_nanos: Some(ex),
                    cap_tokens: None,
                    cap_months: None,
                    minimum_spend_nanos: None,
                    account_shared: true,
                    effective_from: default_effective_from.to_owned(),
                    effective_until: default_effective_until.map(ToOwned::to_owned),
                    metadata: json!({"source_clause": clause}),
                });
                continue;
            } else {
                parse_gaps.push(format!(
                    "Threshold surcharge clause '{clause}' is missing exact threshold or surcharge amount."
                ));
                continue;
            }
        }

        // B. Monthly minimum ("每月保底" / "月最低消费" / "monthly minimum")
        if cl.contains("保底") || cl.contains("最低消费") || cl.contains("monthly minimum") {
            let min_nanos = parse_first_decimal_to_nanos(&cl);
            if let Some(min_spend) = min_nanos {
                terms.push(StructuredProcurementTerm {
                    term_kind: "monthly_minimum".to_owned(),
                    applies_to_dimension: None,
                    multiplier_num: None,
                    multiplier_den: None,
                    threshold_nanos: None,
                    extra_amount_nanos: None,
                    cap_tokens: None,
                    cap_months: None,
                    minimum_spend_nanos: Some(min_spend),
                    account_shared: true, // Counted ONCE per procurement account!
                    effective_from: default_effective_from.to_owned(),
                    effective_until: default_effective_until.map(ToOwned::to_owned),
                    metadata: json!({"source_clause": clause, "counted_once_per_account": true}),
                });
            } else {
                parse_gaps.push(format!(
                    "Monthly minimum clause '{clause}' requires an explicit currency amount."
                ));
            }
            continue;
        }

        // C. Quarterly rebate ("季度返利" / "quarterly rebate") — kept distinct, never offsets immediate payable!
        if cl.contains("季度返利") || cl.contains("返利") || cl.contains("quarterly rebate") {
            let pct_bps = parse_chinese_multiplier_bps(&cl);
            terms.push(StructuredProcurementTerm {
                term_kind: "quarterly_rebate".to_owned(),
                applies_to_dimension: None,
                multiplier_num: pct_bps,
                multiplier_den: pct_bps.map(|_| 10_000),
                threshold_nanos: None,
                extra_amount_nanos: None,
                cap_tokens: None,
                cap_months: None,
                minimum_spend_nanos: None,
                account_shared: true,
                effective_from: default_effective_from.to_owned(),
                effective_until: default_effective_until.map(ToOwned::to_owned),
                metadata: json!({
                    "source_clause": clause,
                    "offsets_immediate_payable": false,
                    "recorded_as_separate_period_adjustment": true,
                }),
            });
            continue;
        }

        // D. Tiered cap ("首百万" / "前三个月" / "first 1m" / "first 3 months")
        if cl.contains("首百万")
            || cl.contains("前100万")
            || cl.contains("first 1m")
            || cl.contains("前三个月")
            || cl.contains("前3个月")
            || cl.contains("first 3 months")
        {
            let cap_tokens =
                if cl.contains("首百万") || cl.contains("前100万") || cl.contains("first 1m") {
                    Some(1_000_000_i64)
                } else {
                    None
                };
            let cap_months = if cl.contains("前三个月")
                || cl.contains("前3个月")
                || cl.contains("first 3 months")
            {
                Some(3_i32)
            } else {
                None
            };
            let mult = parse_chinese_multiplier_bps(&cl);
            if mult.is_some() {
                requires_verified_official_basis = true;
            }
            terms.push(StructuredProcurementTerm {
                term_kind: "tiered_cap".to_owned(),
                applies_to_dimension: None,
                multiplier_num: mult,
                multiplier_den: mult.map(|_| 10_000),
                threshold_nanos: None,
                extra_amount_nanos: None,
                cap_tokens,
                cap_months,
                minimum_spend_nanos: None,
                account_shared: true,
                effective_from: default_effective_from.to_owned(),
                effective_until: default_effective_until.map(ToOwned::to_owned),
                metadata: json!({"source_clause": clause}),
            });
            continue;
        }

        // E. Explicit free / zero upstream fee ("免上游费" / "免费" / "free tier")
        if (cl.contains("免上游费") || cl.contains("免收费") || cl.contains("free of charge"))
            && detect_dimension_name(&cl).is_none()
        {
            terms.push(StructuredProcurementTerm {
                term_kind: "free_allowance".to_owned(),
                applies_to_dimension: None,
                multiplier_num: Some(0),
                multiplier_den: Some(10_000),
                threshold_nanos: None,
                extra_amount_nanos: None,
                cap_tokens: None,
                cap_months: None,
                minimum_spend_nanos: None,
                account_shared: false,
                effective_from: default_effective_from.to_owned(),
                effective_until: default_effective_until.map(ToOwned::to_owned),
                metadata: json!({"source_clause": clause}),
            });
            continue;
        }

        // E2. Explicit direct per-token unit rate ("每百万输入 1 美元，每百万输出 2 美元", "$1 per 1M input", "输出免费")
        match parse_direct_unit_rate_clause(clause) {
            Ok(Some((dim, rate_per_1m_nanos, cur_opt))) => {
                has_direct_unit_rate = true;
                if let Some(cur) = cur_opt {
                    detected_currencies.insert(cur);
                }
                terms.push(StructuredProcurementTerm {
                    term_kind: "fixed_fee".to_owned(),
                    applies_to_dimension: Some(dim.to_owned()),
                    multiplier_num: None,
                    multiplier_den: None,
                    threshold_nanos: None,
                    extra_amount_nanos: Some(rate_per_1m_nanos),
                    cap_tokens: None,
                    cap_months: None,
                    minimum_spend_nanos: None,
                    account_shared: false,
                    effective_from: default_effective_from.to_owned(),
                    effective_until: default_effective_until.map(ToOwned::to_owned),
                    metadata: json!({
                        "source_clause": clause,
                        "rate_unit": "per_1m_tokens",
                        "currency": cur_opt,
                    }),
                });
                continue;
            }
            Err(gap_msg) => {
                parse_gaps.push(gap_msg);
                continue;
            }
            Ok(None) => {}
        }

        // F. Dimension-specific or general percentage multiplier ("本月输入八折", "图片原价", "下浮二成", "上浮二成")
        if let Some(bps) = parse_chinese_multiplier_bps(&cl) {
            let dim = if cl.contains("图片") || cl.contains("image") {
                Some("image_input_tokens".to_owned())
            } else if cl.contains("音频") || cl.contains("audio") {
                Some("audio_input_tokens".to_owned())
            } else if cl.contains("缓存读") || cl.contains("cache read") {
                Some("cached_input_tokens".to_owned())
            } else if cl.contains("缓存写") || cl.contains("cache write") {
                Some("cache_write_tokens".to_owned())
            } else if cl.contains("输入") || cl.contains("input") {
                Some("input_tokens".to_owned())
            } else if cl.contains("输出") || cl.contains("output") {
                Some("output_tokens".to_owned())
            } else {
                None
            };
            if bps != 10_000 {
                requires_verified_official_basis = true;
            }
            terms.push(StructuredProcurementTerm {
                term_kind: if dim.is_some() {
                    "dimension_override".to_owned()
                } else {
                    "multiplier".to_owned()
                },
                applies_to_dimension: dim,
                multiplier_num: Some(bps),
                multiplier_den: Some(10_000),
                threshold_nanos: None,
                extra_amount_nanos: None,
                cap_tokens: None,
                cap_months: None,
                minimum_spend_nanos: None,
                account_shared: false,
                effective_from: default_effective_from.to_owned(),
                effective_until: default_effective_until.map(ToOwned::to_owned),
                metadata: json!({
                    "source_clause": clause,
                    "restores_at_period_end": cl.contains("本月") || cl.contains("本季度") || default_effective_until.is_some(),
                }),
            });
            continue;
        }

        parse_gaps.push(format!("gap:unsupported_clause:{clause}"));
    }

    if detected_currencies.len() > 1 {
        let list: Vec<&str> = detected_currencies.iter().copied().collect();
        parse_gaps.push(format!("gap:mixed_currencies:{}", list.join(",")));
    }
    let detected_currency = if detected_currencies.len() == 1 {
        detected_currencies.iter().next().copied()
    } else {
        None
    };

    // Detect conflicting multipliers or conflicting direct unit rates targeting the same dimension.
    let mut seen_dims = std::collections::BTreeMap::<Option<String>, i64>::new();
    let mut seen_direct_rates = std::collections::BTreeMap::<String, i64>::new();
    for t in &terms {
        if matches!(t.term_kind.as_str(), "multiplier" | "dimension_override")
            && let Some(bps) = t.multiplier_num
            && let Some(prev) = seen_dims.insert(t.applies_to_dimension.clone(), bps)
            && prev != bps
        {
            parse_gaps.push(format!(
                "Conflicting multipliers ({prev} bps vs {bps} bps) for scope {:?}.",
                t.applies_to_dimension
            ));
        }
        if t.term_kind == "fixed_fee"
            && t.metadata.get("rate_unit").and_then(Value::as_str) == Some("per_1m_tokens")
            && let (Some(dim), Some(rate)) = (t.applies_to_dimension.as_ref(), t.extra_amount_nanos)
            && let Some(prev) = seen_direct_rates.insert(dim.clone(), rate)
            && prev != rate
        {
            parse_gaps.push(format!("gap:conflicting_direct_rate:{dim}"));
        }
    }

    let parse_status = if !parse_gaps.is_empty() {
        if terms.is_empty() {
            "draft_unsupported"
        } else {
            "draft_ambiguous"
        }
    } else if terms.is_empty() {
        parse_gaps.push(format!("gap:no_recognized_terms:{trimmed}"));
        "draft_unsupported"
    } else {
        "deterministic"
    };

    let suggested_basis_kind = if requires_verified_official_basis {
        "official_list"
    } else {
        "custom_net"
    };

    ParsedProcurementExpression {
        raw_expression: trimmed.to_owned(),
        intent: if parse_status == "deterministic" {
            "create_or_update".to_owned()
        } else {
            "draft_only".to_owned()
        },
        parse_status: parse_status.to_owned(),
        computation_tree: json!({
            "order": [
                "1_select_verified_base_rate",
                "2_apply_exact_rational_dimension_or_global_multiplier",
                "3_enforce_caps_and_fixed_fees",
                "4_track_account_monthly_minimum_and_separate_rebates"
            ],
            "term_count": terms.len(),
            "requires_verified_official_basis": requires_verified_official_basis,
            "has_direct_unit_rate": has_direct_unit_rate,
            "detected_currency": detected_currency,
            "suggested_basis_kind": suggested_basis_kind,
            "arithmetic": "exact_rational_i128",
        }),
        terms,
        parse_gaps,
        requires_verified_official_basis,
    }
}

fn serialize_opt_i64_as_string<S>(value: &Option<i64>, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    match value {
        Some(v) => serializer.serialize_str(&v.to_string()),
        None => serializer.serialize_none(),
    }
}

#[derive(Debug, Clone, Serialize, FromRow)]
pub struct ProviderEarningBreakdownRecord {
    pub attempt_id: Uuid,
    pub provider_id: Uuid,
    pub vendor_id: Option<Uuid>,
    pub vendor_revision: Option<i64>,
    pub account_scope_key: Option<String>,
    pub model_alias: String,
    pub offer_revision_id: Uuid,
    pub agreement_id: Option<Uuid>,
    pub agreement_revision: Option<i64>,
    pub currency: String,
    pub timezone: String,
    pub applied_time_band: String,
    pub context_minimum_input_tokens: Option<i64>,
    #[serde(serialize_with = "serialize_opt_i64_as_string")]
    pub reserved_bound_nanos: Option<i64>,
    #[serde(serialize_with = "serialize_opt_i64_as_string")]
    pub base_unadjusted_nanos: Option<i64>,
    #[serde(serialize_with = "serialize_opt_i64_as_string")]
    pub settled_payable_nanos: Option<i64>,
    pub settlement_certainty: String,
    pub supported_dimensions: Value,
    pub unsupported_dimensions: Value,
    pub reconciliation_status: String,
    #[serde(serialize_with = "serialize_opt_i64_as_string")]
    pub reconciled_amount_nanos: Option<i64>,
    #[serde(serialize_with = "serialize_opt_i64_as_string")]
    pub variance_nanos: Option<i64>,
    pub variance_reason: Option<String>,
    pub reconciled_by_kind: Option<String>,
    pub reconciled_by_id: Option<Uuid>,
    pub reconciled_at: Option<String>,
    pub computation_tree: Value,
    pub created_at: String,
}

#[derive(Debug, Clone)]
pub struct AttemptProcurementSettlementInput<'a> {
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub cached_input_tokens: Option<i64>,
    pub cache_write_input_tokens: Option<i64>,
    pub reasoning_output_tokens: Option<i64>,
    pub base_request_fee_nanos: i64,
    pub base_prompt_rate: i64,
    pub base_completion_rate: i64,
    pub base_cached_rate: Option<i64>,
    pub base_cache_write_rate: Option<i64>,
    pub base_reasoning_rate: Option<i64>,
    pub context_minimum_input_tokens: Option<i64>,
    pub modality_details: &'a [crate::ModalityTokenDetail],
    pub active_terms: &'a [StructuredProcurementTerm],
    pub modality_rates_json: &'a Value,
    pub time_window_band: &'a str,
}

#[derive(Debug, Clone)]
pub struct AttemptProcurementSettlementOutcome {
    pub base_unadjusted_nanos: Option<i64>,
    pub settled_payable_nanos: Option<i64>,
    pub settlement_certainty: &'static str, // "verified" | "pending_reconciliation" | "uncertain"
    pub reconciliation_status: &'static str, // "not_required" | "pending_reconciliation"
    pub supported_dimensions: Value,
    pub unsupported_dimensions: Value,
    pub computation_tree: Value,
}

fn select_direct_unit_rate(terms: &[StructuredProcurementTerm], dimension: &str) -> Option<i64> {
    for term in terms {
        if term.term_kind == "fixed_fee"
            && term.applies_to_dimension.as_deref() == Some(dimension)
            && term.metadata.get("rate_unit").and_then(Value::as_str) == Some("per_1m_tokens")
            && let Some(rate) = term.extra_amount_nanos
            && rate >= 0
        {
            return Some(rate);
        }
    }
    None
}

fn select_term_multiplier(
    terms: &[StructuredProcurementTerm],
    dimension: &str,
) -> (i64, i64, Option<&'static str>) {
    // 1. Exact dimension_override takes priority over global multipliers.
    for term in terms {
        if term.term_kind == "dimension_override"
            && term.applies_to_dimension.as_deref() == Some(dimension)
            && let (Some(num), Some(den)) = (term.multiplier_num, term.multiplier_den)
            && den > 0
        {
            return (num, den, Some("dimension_override"));
        }
    }
    // 2. Global multiplier, free_allowance, or tiered_cap multiplier.
    for term in terms {
        if matches!(
            term.term_kind.as_str(),
            "multiplier" | "free_allowance" | "tiered_cap"
        ) && term.applies_to_dimension.is_none()
            && let (Some(num), Some(den)) = (term.multiplier_num, term.multiplier_den)
            && den > 0
        {
            return (
                num,
                den,
                Some(match term.term_kind.as_str() {
                    "free_allowance" => "free_allowance",
                    "tiered_cap" => "tiered_cap",
                    _ => "multiplier",
                }),
            );
        }
    }
    (10_000, 10_000, None)
}

fn lookup_modality_rate(modality_rates_json: &Value, over_200k: bool, key: &str) -> Option<i64> {
    let mod_obj = modality_rates_json.get("modality_rates")?;
    if over_200k {
        let over_key = format!("over200k_{key}");
        if let Some(v) = mod_obj.get(&over_key).and_then(Value::as_i64)
            && v >= 0
        {
            return Some(v);
        }
    }
    mod_obj.get(key).and_then(Value::as_i64).filter(|&v| v >= 0)
}

/// Evaluate exact provider payable from base offer rates, real per-modality token
/// breakdown (`request_modality_token_details`), pinned modality rates, and active
/// `procurement_agreements` terms (exact 128-bit integer rational math).
///
/// Strict invariants:
/// - Supported dimensions and unsupported/unpriced dimensions are ALWAYS separated.
/// - Observed tokens in a modality lacking a verified rate (e.g. AUDIO without an
///   audio rate, or DOCUMENT/OTHER without an explicit mapping) NEVER flatten into
///   text pricing and NEVER default to $0 -> `settlement_certainty = "uncertain"` and
///   `settled_payable_nanos = None`.
/// - Period-level terms (monthly minimum, quarterly rebate, surcharge thresholds,
///   capped token allowances, or missing holiday calendar) keep `reconciliation_status`
///   as `"pending_reconciliation"` without distorting single-attempt payables.
pub fn evaluate_attempt_procurement_settlement(
    input: &AttemptProcurementSettlementInput<'_>,
) -> Result<AttemptProcurementSettlementOutcome, StoreError> {
    let prompt = input.prompt_tokens;
    let completion = input.completion_tokens;
    let cached = input.cached_input_tokens.unwrap_or(0);
    let written = input.cache_write_input_tokens.unwrap_or(0);
    let reasoning = input.reasoning_output_tokens.unwrap_or(0);
    if [prompt, completion, cached, written, reasoning]
        .iter()
        .any(|v| *v < 0)
        || cached > prompt
        || written > prompt - cached
        || reasoning > completion
    {
        return Err(StoreError::InvalidPrice);
    }

    let over_200k = input
        .context_minimum_input_tokens
        .is_some_and(|t| t >= 200_000);
    let mut supported_lines: Vec<Value> = Vec::new();
    let mut unsupported_items: Vec<Value> = Vec::new();
    let mut uncertain = false;
    let mut pending_reconciliation = false;

    let mut base_exact_sum: i128 = 0;
    let mut settled_exact_sum: i128 = 0;

    let mut push_line =
        |dimension: &str, modality: &str, tokens: i64, base_rate: i64| -> Result<(), StoreError> {
            if tokens == 0 {
                return Ok(());
            }
            let (eff_rate, num, den, term_source) =
                if let Some(direct_rate) = select_direct_unit_rate(input.active_terms, dimension) {
                    (direct_rate, 10_000, 10_000, Some("direct_unit_rate"))
                } else {
                    let (num, den, src) = select_term_multiplier(input.active_terms, dimension);
                    let eff = apply_exact_rational_nanos(base_rate, num, den)
                        .ok_or(StoreError::InvalidPrice)?;
                    (eff, num, den, src)
                };
            let line_base_exact = i128::from(tokens)
                .checked_mul(i128::from(base_rate))
                .ok_or(StoreError::AggregateOverflow)?;
            let line_eff_exact = i128::from(tokens)
                .checked_mul(i128::from(eff_rate))
                .ok_or(StoreError::AggregateOverflow)?;
            base_exact_sum = base_exact_sum
                .checked_add(line_base_exact)
                .ok_or(StoreError::AggregateOverflow)?;
            settled_exact_sum = settled_exact_sum
                .checked_add(line_eff_exact)
                .ok_or(StoreError::AggregateOverflow)?;
            let line_nanos = i64::try_from((line_eff_exact + 999_999) / 1_000_000)
                .map_err(|_| StoreError::AggregateOverflow)?;
            supported_lines.push(json!({
                "dimension": dimension,
                "modality": modality,
                "tokens": tokens,
                "base_rate_per_1m_nanos": base_rate.to_string(),
                "multiplier_num": num,
                "multiplier_den": den,
                "applied_term_kind": term_source,
                "effective_rate_per_1m_nanos": eff_rate.to_string(),
                "amount_nanos": line_nanos.to_string(),
                "context_minimum_input_tokens": input.context_minimum_input_tokens,
            }));
            Ok(())
        };

    // 1. Input modalities (consuming `request_modality_token_details` when recorded).
    let mut audio_in_total = 0_i64;
    let mut audio_cached_total = 0_i64;
    let mut image_in_total = 0_i64;
    let mut image_cached_total = 0_i64;
    let mut video_in_total = 0_i64;
    let mut video_cached_total = 0_i64;

    let image_video_shares_text = input
        .modality_rates_json
        .pointer("/modality_rates/image_video_shares_text_rate")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    for det in input.modality_details {
        match det.modality.as_str() {
            "AUDIO" => {
                audio_in_total = audio_in_total.saturating_add(det.input_tokens);
                audio_cached_total = audio_cached_total.saturating_add(det.cached_input_tokens);
                if det.output_tokens > 0 {
                    if let Some(audio_out_rate) = lookup_modality_rate(
                        input.modality_rates_json,
                        over_200k,
                        "audio_output_tokens",
                    ) {
                        push_line(
                            "audio_output_tokens",
                            "AUDIO",
                            det.output_tokens,
                            audio_out_rate,
                        )?;
                    } else {
                        uncertain = true;
                        unsupported_items.push(json!({
                            "dimension": "audio_output_tokens",
                            "modality": "AUDIO",
                            "tokens": det.output_tokens,
                            "reason": "audio_output_modality_rate_missing",
                        }));
                    }
                }
            }
            "IMAGE" => {
                image_in_total = image_in_total.saturating_add(det.input_tokens);
                image_cached_total = image_cached_total.saturating_add(det.cached_input_tokens);
                if det.output_tokens > 0 {
                    uncertain = true;
                    unsupported_items.push(json!({
                        "dimension": "image_output_tokens",
                        "modality": "IMAGE",
                        "tokens": det.output_tokens,
                        "reason": "image_output_modality_pending_verification",
                    }));
                }
            }
            "VIDEO" => {
                video_in_total = video_in_total.saturating_add(det.input_tokens);
                video_cached_total = video_cached_total.saturating_add(det.cached_input_tokens);
                if det.output_tokens > 0 {
                    uncertain = true;
                    unsupported_items.push(json!({
                        "dimension": "video_output_tokens",
                        "modality": "VIDEO",
                        "tokens": det.output_tokens,
                        "reason": "video_output_modality_pending_verification",
                    }));
                }
            }
            "TEXT" => {}
            other => {
                if det.input_tokens > 0 || det.output_tokens > 0 {
                    uncertain = true;
                    unsupported_items.push(json!({
                        "dimension": format!("{}_tokens", other.to_ascii_lowercase()),
                        "modality": other,
                        "input_tokens": det.input_tokens,
                        "cached_input_tokens": det.cached_input_tokens,
                        "output_tokens": det.output_tokens,
                        "reason": "unmapped_modality_rate_missing",
                    }));
                }
            }
        }
    }

    // Account for AUDIO input & cached audio input explicitly (NEVER flattening into text!).
    let audio_non_cached = audio_in_total.saturating_sub(audio_cached_total);
    if audio_non_cached > 0 {
        if let Some(audio_rate) =
            lookup_modality_rate(input.modality_rates_json, over_200k, "audio_input_tokens")
        {
            push_line("audio_input_tokens", "AUDIO", audio_non_cached, audio_rate)?;
        } else {
            uncertain = true;
            unsupported_items.push(json!({
                "dimension": "audio_input_tokens",
                "modality": "AUDIO",
                "tokens": audio_non_cached,
                "reason": "audio_modality_rate_missing",
            }));
        }
    }
    if audio_cached_total > 0 {
        if let Some(cached_audio_rate) = lookup_modality_rate(
            input.modality_rates_json,
            over_200k,
            "cached_audio_input_tokens",
        ) {
            push_line(
                "cached_audio_input_tokens",
                "AUDIO",
                audio_cached_total,
                cached_audio_rate,
            )?;
        } else {
            uncertain = true;
            unsupported_items.push(json!({
                "dimension": "cached_audio_input_tokens",
                "modality": "AUDIO",
                "tokens": audio_cached_total,
                "reason": "cached_audio_modality_rate_missing",
            }));
        }
    }

    // Account for IMAGE and VIDEO inputs separately so dimension_overrides like
    // "本月输入八折，图片原价" apply independently to text vs image!
    let image_non_cached = image_in_total.saturating_sub(image_cached_total);
    let video_non_cached = video_in_total.saturating_sub(video_cached_total);
    let mut consumed_non_cached_input = audio_non_cached;
    let mut consumed_cached_input = audio_cached_total;

    if image_non_cached > 0 {
        if image_video_shares_text {
            push_line(
                "image_input_tokens",
                "IMAGE",
                image_non_cached,
                input.base_prompt_rate,
            )?;
            consumed_non_cached_input = consumed_non_cached_input.saturating_add(image_non_cached);
        } else {
            uncertain = true;
            unsupported_items.push(json!({
                "dimension": "image_input_tokens",
                "modality": "IMAGE",
                "tokens": image_non_cached,
                "reason": "image_modality_rate_missing",
            }));
        }
    }
    if video_non_cached > 0 {
        if image_video_shares_text {
            push_line(
                "video_input_tokens",
                "VIDEO",
                video_non_cached,
                input.base_prompt_rate,
            )?;
            consumed_non_cached_input = consumed_non_cached_input.saturating_add(video_non_cached);
        } else {
            uncertain = true;
            unsupported_items.push(json!({
                "dimension": "video_input_tokens",
                "modality": "VIDEO",
                "tokens": video_non_cached,
                "reason": "video_modality_rate_missing",
            }));
        }
    }
    if image_cached_total > 0 && image_video_shares_text {
        let rate = input.base_cached_rate.unwrap_or(input.base_prompt_rate);
        push_line("cached_input_tokens", "IMAGE", image_cached_total, rate)?;
        consumed_cached_input = consumed_cached_input.saturating_add(image_cached_total);
    }
    if video_cached_total > 0 && image_video_shares_text {
        let rate = input.base_cached_rate.unwrap_or(input.base_prompt_rate);
        push_line("cached_input_tokens", "VIDEO", video_cached_total, rate)?;
        consumed_cached_input = consumed_cached_input.saturating_add(video_cached_total);
    }

    // Remaining standard text input, cached input, cache write, output, and reasoning.
    let ordinary_prompt_total = prompt - cached - written;
    let remaining_text_prompt = ordinary_prompt_total.saturating_sub(consumed_non_cached_input);
    let remaining_cached = cached.saturating_sub(consumed_cached_input);
    let ordinary_output = completion - reasoning;

    push_line(
        "input_tokens",
        "TEXT",
        remaining_text_prompt,
        input.base_prompt_rate,
    )?;
    if remaining_cached > 0 {
        let cached_rate = input.base_cached_rate.unwrap_or(input.base_prompt_rate);
        push_line("cached_input_tokens", "TEXT", remaining_cached, cached_rate)?;
    }
    if written > 0 {
        let write_rate = input
            .base_cache_write_rate
            .unwrap_or(input.base_prompt_rate);
        push_line("cache_write_tokens", "TEXT", written, write_rate)?;
    }
    push_line(
        "output_tokens",
        "TEXT",
        ordinary_output,
        input.base_completion_rate,
    )?;
    if reasoning > 0 {
        let reasoning_rate = input
            .base_reasoning_rate
            .unwrap_or(input.base_completion_rate);
        push_line("reasoning_tokens", "TEXT", reasoning, reasoning_rate)?;
    }

    // A net fee is due once for this completed provider attempt. It is
    // independent of token counts, cache categories and context thresholds.
    let fee = input.base_request_fee_nanos;
    if fee < 0 {
        return Err(StoreError::InvalidPrice);
    }
    if fee > 0 {
        let exact = i128::from(fee) * 1_000_000;
        base_exact_sum = base_exact_sum
            .checked_add(exact)
            .ok_or(StoreError::AggregateOverflow)?;
        settled_exact_sum = settled_exact_sum
            .checked_add(exact)
            .ok_or(StoreError::AggregateOverflow)?;
        supported_lines.push(json!({"dimension":"requests","quantity":1,"unit":"request",
            "amount_nanos":fee.to_string(),"applied_term_kind":"net_request_fee"}));
    }

    // 2. Period-level / time-window / deferred contract clauses -> mark pending_reconciliation explicitly.
    for term in input.active_terms {
        match term.term_kind.as_str() {
            "monthly_minimum" => {
                pending_reconciliation = true;
                unsupported_items.push(json!({
                    "dimension": "monthly_minimum",
                    "minimum_spend_nanos": term.minimum_spend_nanos,
                    "account_shared": term.account_shared,
                    "reason": "period_end_true_up_not_double_counted_per_request",
                }));
            }
            "quarterly_rebate" => {
                pending_reconciliation = true;
                unsupported_items.push(json!({
                    "dimension": "quarterly_rebate",
                    "multiplier_num": term.multiplier_num,
                    "multiplier_den": term.multiplier_den,
                    "reason": "rebate_not_offset_against_immediate_payable",
                }));
            }
            "surcharge_threshold" => {
                pending_reconciliation = true;
                unsupported_items.push(json!({
                    "dimension": "surcharge_threshold",
                    "threshold_nanos": term.threshold_nanos,
                    "extra_amount_nanos": term.extra_amount_nanos,
                    "reason": "cumulative_threshold_reconciled_at_period_end",
                }));
            }
            "tiered_cap" => {
                pending_reconciliation = true;
                unsupported_items.push(json!({
                    "dimension": "tiered_cap",
                    "cap_tokens": term.cap_tokens,
                    "cap_months": term.cap_months,
                    "reason": "account_cumulative_cap_reconciliation_required",
                }));
            }
            _ => {}
        }
    }
    if input.time_window_band == "holiday_calendar_absent_peak_bound" {
        pending_reconciliation = true;
        unsupported_items.push(json!({
            "dimension": "time_window_holiday_calendar",
            "applied_band": input.time_window_band,
            "reason": "holiday_calendar_absent_conservative_peak_applied_pending_bill_reconciliation",
        }));
    }

    let base_unadjusted = if uncertain {
        None
    } else {
        Some(
            i64::try_from((base_exact_sum + 999_999) / 1_000_000)
                .map_err(|_| StoreError::AggregateOverflow)?,
        )
    };
    let settled_payable = if uncertain {
        None
    } else {
        Some(
            i64::try_from((settled_exact_sum + 999_999) / 1_000_000)
                .map_err(|_| StoreError::AggregateOverflow)?,
        )
    };
    let (settlement_certainty, reconciliation_status) = if uncertain {
        ("uncertain", "pending_reconciliation")
    } else if pending_reconciliation {
        ("pending_reconciliation", "pending_reconciliation")
    } else {
        ("verified", "not_required")
    };

    Ok(AttemptProcurementSettlementOutcome {
        base_unadjusted_nanos: base_unadjusted,
        settled_payable_nanos: settled_payable,
        settlement_certainty,
        reconciliation_status,
        supported_dimensions: Value::Array(supported_lines),
        unsupported_dimensions: Value::Array(unsupported_items),
        computation_tree: json!({
            "arithmetic": "exact_rational_i128",
            "context_minimum_input_tokens": input.context_minimum_input_tokens,
            "time_window_band": input.time_window_band,
            "active_term_count": input.active_terms.len(),
            "modality_rows_consumed": input.modality_details.len(),
            "certainty": settlement_certainty,
        }),
    })
}

const BREAKDOWN_COLS: &str = "attempt_id, provider_id, vendor_id, vendor_revision, account_scope_key, \
    model_alias, offer_revision_id, agreement_id, agreement_revision, currency, timezone, \
    applied_time_band, context_minimum_input_tokens, reserved_bound_nanos, base_unadjusted_nanos, \
    settled_payable_nanos, settlement_certainty, supported_dimensions, unsupported_dimensions, \
    reconciliation_status, reconciled_amount_nanos, variance_nanos, variance_reason, \
    reconciled_by_kind, reconciled_by_id, \
    CASE WHEN reconciled_at IS NOT NULL THEN to_char(reconciled_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS reconciled_at, \
    computation_tree, \
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at";

const AGREEMENT_COLS: &str = "id, provider_id, vendor_id, vendor_revision, account_scope_key, \
    scope_kind, model_aliases, basis_kind, currency, timezone, \
    CASE WHEN EXTRACT(MICROSECONDS FROM effective_from)::bigint % 1000000 <> 0 \
         THEN rtrim(to_char(effective_from AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US'), '0') || 'Z' \
         ELSE to_char(effective_from AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS effective_from, \
    CASE WHEN effective_until IS NULL THEN NULL \
         WHEN EXTRACT(MICROSECONDS FROM effective_until)::bigint % 1000000 <> 0 \
         THEN rtrim(to_char(effective_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US'), '0') || 'Z' \
         ELSE to_char(effective_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS effective_until, \
    status, pricing_wait_status, revision, raw_expression, parse_status, parse_gaps, \
    terms_json, computation_tree, created_by_kind, created_by_id, \
    to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at, \
    to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS updated_at, \
    CASE WHEN cancelled_at IS NOT NULL THEN to_char(cancelled_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') END AS cancelled_at";

impl Store {
    /// List full procurement agreement schedule for a Provider (optionally filtered to one
    /// credential or account scope), returning active, scheduled/future, and draft entries
    /// with ALL terms (multipliers, caps, monthly minimums, quarterly rebates, restoration dates).
    pub async fn list_procurement_agreements(
        &self,
        provider_id: Uuid,
        vendor_id: Option<Uuid>,
        include_inactive: bool,
    ) -> Result<Vec<ProcurementAgreementRecord>, StoreError> {
        let query = format!(
            "SELECT {AGREEMENT_COLS}
             FROM procurement_agreements
             WHERE provider_id = $1
               AND (
                   $2::uuid IS NULL
                   OR vendor_id = $2
                   OR (
                       scope_kind IN ('account', 'model')
                       AND vendor_id IS NULL
                       AND account_scope_key IS NOT NULL
                       AND account_scope_key = (
                           SELECT account_scope_key FROM vendor_credential_metadata WHERE vendor_id = $2
                       )
                   )
               )
               AND ($3::boolean OR status IN ('active', 'scheduled', 'draft'))
             ORDER BY effective_from ASC, created_at DESC"
        );
        let rows = sqlx::query_as::<_, ProcurementAgreementRecord>(&query)
            .bind(provider_id)
            .bind(vendor_id)
            .bind(include_inactive)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows)
    }

    /// Create or supersede a procurement agreement with strict optimistic concurrency (`expected_revision`),
    /// percentage-on-official-list enforcement, and draft-only protection for ambiguous expressions.
    /// Returns `UpsertProcurementAgreementOutcome::Conflict(active)` so concurrent editors ALWAYS
    /// see the current active agreement & diff instead of silently overwriting a colleague's update.
    pub async fn upsert_procurement_agreement(
        &self,
        input: UpsertProcurementAgreementInput<'_>,
    ) -> Result<UpsertProcurementAgreementOutcome, StoreError> {
        // Percentage multipliers on non-official basis are strictly forbidden!
        let has_percentage_multiplier = input.terms.iter().any(|t| {
            matches!(t.term_kind.as_str(), "multiplier" | "dimension_override")
                && t.multiplier_num.is_some_and(|n| n != 0 && n != 10_000)
        });
        if has_percentage_multiplier && input.basis_kind != "official_list" {
            return Err(StoreError::InvalidPrice);
        }
        if input.status != "draft" && input.parse_status != "deterministic" {
            return Err(StoreError::InvalidPrice);
        }
        let tz = input.timezone.trim();
        if tz.is_empty() {
            return Err(StoreError::InvalidPrice);
        }

        let mut tx = self.begin_bounded_recording().await?;

        // Strictly validate IANA timezone name against PostgreSQL's tz database; never coerce to UTC.
        let tz_valid: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)")
                .bind(tz)
                .fetch_one(&mut *tx)
                .await?;
        if !tz_valid {
            return Err(StoreError::InvalidPrice);
        }

        // Authoritative credential ownership + proven procurement account resolution.
        let mut resolved_account_scope = input
            .account_scope_key
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        if let Some(vid) = input.vendor_id {
            let owned_vendor: Option<(Option<String>,)> = sqlx::query_as(
                "SELECT meta.account_scope_key
                 FROM vendors v
                 LEFT JOIN vendor_credential_metadata meta ON meta.vendor_id = v.id
                 WHERE v.id = $1
                   AND (
                       EXISTS (
                           SELECT 1 FROM vendor_supplier_ownership vso
                           WHERE vso.vendor_id = v.id AND vso.provider_id = $2
                       )
                       OR EXISTS (
                           SELECT 1 FROM provider_offers po
                           WHERE po.vendor_id = v.id AND po.provider_id = $2
                       )
                   )",
            )
            .bind(vid)
            .bind(input.provider_id)
            .fetch_optional(&mut *tx)
            .await?;
            let Some((db_account_scope,)) = owned_vendor else {
                return Err(StoreError::InvalidPrice);
            };
            if let (Some(req_scope), Some(db_scope)) = (
                resolved_account_scope.as_deref(),
                db_account_scope.as_deref(),
            ) && req_scope != db_scope
            {
                return Err(StoreError::InvalidPrice);
            }
            if resolved_account_scope.is_none() {
                resolved_account_scope = db_account_scope;
            }
        }

        // Account-wide agreements MUST bind to a proven non-empty account_scope_key so
        // dispatch never guesses across unproven NULL accounts, and normalize vendor_id = NULL
        // so sibling keys in the same proven account share one canonical optimistic lock lineage.
        let (scoped_vendor_id, scoped_vendor_revision) = if input.scope_kind == "account" {
            if resolved_account_scope.is_none() {
                return Err(StoreError::InvalidPrice);
            }
            (None, None)
        } else {
            (input.vendor_id, input.vendor_revision)
        };
        if input.scope_kind == "credential" && scoped_vendor_id.is_none() {
            return Err(StoreError::InvalidPrice);
        }
        if input.scope_kind == "model" && input.model_aliases.is_empty() {
            return Err(StoreError::InvalidPrice);
        }

        // Idempotent replay check.
        let existing_idem_q = format!(
            "SELECT {AGREEMENT_COLS} FROM procurement_agreements WHERE idempotency_key = $1"
        );
        if let Some(existing) = sqlx::query_as::<_, ProcurementAgreementRecord>(&existing_idem_q)
            .bind(input.idempotency_key)
            .fetch_optional(&mut *tx)
            .await?
        {
            crate::commit_tx(tx).await?;
            return Ok(UpsertProcurementAgreementOutcome::Saved(existing));
        }

        if let Some(fee) = input
            .terms
            .iter()
            .find_map(|term| term.metadata["purchase_request_fee_nanos"].as_i64())
        {
            // A credential-specific agreement cannot silently raise the
            // request fee above an already approved shared route.
            let above: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM provider_offers o JOIN provider_offer_revisions r ON r.id=o.current_revision
                 WHERE o.provider_id=$1 AND o.model_alias=ANY($2) AND o.active
                   AND (r.currency <> $3 OR r.purchase_request_fee_nanos < $4))")
                 .bind(input.provider_id)
            .bind(input.model_aliases)
            .bind(input.currency)
            .bind(fee)
            .fetch_one(&mut *tx)
            .await?;
            if above {
                return Err(StoreError::PurchaseAboveRetail);
            }
        }

        // Derive authoritative status against clock_timestamp() for non-draft agreements so
        // future-dated agreements are stored as 'scheduled' and current/past-start as 'active'.
        let is_future_start: bool =
            sqlx::query_scalar("SELECT $1::timestamptz > clock_timestamp()")
                .bind(input.effective_from)
                .fetch_one(&mut *tx)
                .await
                .map_err(|_| StoreError::InvalidPrice)?;
        let derived_status = if input.status == "draft" {
            "draft"
        } else if is_future_start {
            "scheduled"
        } else {
            "active"
        };

        // Check active/scheduled agreement for the exact same scope whose half-open window
        // overlaps [effective_from, effective_until) OR matches expected_revision.
        // Non-overlapping future/past phases coexist cleanly in the schedule!
        // For credential-scoped agreements, restrict overlap checks to the target key's
        // secret generation (never blocking a newly rotated key because of an old rotated-out
        // key's agreement!).
        let credential_secret_rev: Option<i64> = if let Some(vid) = scoped_vendor_id {
            sqlx::query_scalar(
                "SELECT COALESCE(m.credential_secret_revision, 1)
                 FROM vendors v
                 LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
                 WHERE v.id = $1",
            )
            .bind(vid)
            .fetch_optional(&mut *tx)
            .await?
        } else {
            None
        };
        let current_q = format!(
            "SELECT {AGREEMENT_COLS}
             FROM procurement_agreements
             WHERE provider_id = $1
               AND scope_kind = $2
               AND ($2 <> 'model' OR model_aliases && $9::text[])
               AND status IN ('active', 'scheduled')
               AND (($3::uuid IS NOT NULL AND vendor_id = $3) OR ($3::uuid IS NULL AND vendor_id IS NULL))
               AND (
                   $2 <> 'credential'
                   OR $8::bigint IS NULL
                   OR vendor_revision IS NULL
                   OR vendor_revision >= $8
               )
               AND (($4::text IS NOT NULL AND account_scope_key = $4) OR ($4::text IS NULL AND account_scope_key IS NULL))
               AND (
                   ($7::bigint IS NOT NULL AND revision = $7)
                   OR (
                       (effective_until IS NULL OR effective_until > $5::timestamptz)
                       AND ($6::timestamptz IS NULL OR effective_from < $6::timestamptz)
                   )
               )
             ORDER BY revision DESC
             LIMIT 1
             FOR UPDATE"
        );
        let current_active = sqlx::query_as::<_, ProcurementAgreementRecord>(&current_q)
            .bind(input.provider_id)
            .bind(input.scope_kind)
            .bind(scoped_vendor_id)
            .bind(resolved_account_scope.as_deref())
            .bind(input.effective_from)
            .bind(input.effective_until)
            .bind(input.expected_revision)
            .bind(credential_secret_rev)
            .bind(input.model_aliases)
            .fetch_optional(&mut *tx)
            .await?;

        let next_revision = match (&current_active, input.expected_revision) {
            (Some(active), Some(exp)) if active.revision != exp => {
                crate::commit_tx(tx).await?;
                return Ok(UpsertProcurementAgreementOutcome::Conflict(
                    ProcurementAgreementConflict {
                        active_agreement: active.clone(),
                        message: format!(
                            "Agreement changed in another session (current revision {}, expected {}). Review the active terms before re-authorizing.",
                            active.revision, exp
                        ),
                    },
                ));
            }
            (Some(active), None) if derived_status != "draft" => {
                crate::commit_tx(tx).await?;
                return Ok(UpsertProcurementAgreementOutcome::Conflict(
                    ProcurementAgreementConflict {
                        active_agreement: active.clone(),
                        message: format!(
                            "An active agreement already exists at revision {}. Review it and supply expected_revision to update.",
                            active.revision
                        ),
                    },
                ));
            }
            (Some(active), None) => active.revision + 1,
            (Some(active), Some(_)) => {
                if derived_status != "draft" {
                    sqlx::query(
                        "UPDATE procurement_agreements
                         SET status = 'superseded', updated_at = clock_timestamp()
                         WHERE id = $1",
                    )
                    .bind(active.id)
                    .execute(&mut *tx)
                    .await?;
                }
                active.revision + 1
            }
            (None, Some(exp)) if exp > 0 => {
                return Err(StoreError::Conflict);
            }
            (None, _) => 1,
        };

        let (actor_kind, actor_id) = match input.actor {
            OperatorAuditActor::Installation => ("installation", None),
            OperatorAuditActor::Operator(id) => ("operator", Some(id)),
        };

        let agreement_id = Uuid::new_v4();
        let terms_json = serde_json::to_value(input.terms).unwrap_or_else(|_| json!([]));
        let insert_q = format!(
            "INSERT INTO procurement_agreements (
                id, provider_id, vendor_id, vendor_revision, account_scope_key,
                scope_kind, model_aliases, basis_kind, currency, timezone,
                effective_from, effective_until, status, pricing_wait_status,
                revision, raw_expression, parse_status, parse_gaps,
                terms_json, computation_tree, idempotency_key,
                created_by_kind, created_by_id
            ) VALUES (
                $1, $2, $3, $4, $5,
                $6, $7, $8, $9, $10,
                $11::timestamptz, $12::timestamptz, $13, $14,
                $15, $16, $17, $18,
                $19, $20, $21,
                $22, $23
            ) RETURNING {AGREEMENT_COLS}"
        );
        let saved = sqlx::query_as::<_, ProcurementAgreementRecord>(&insert_q)
            .bind(agreement_id)
            .bind(input.provider_id)
            .bind(scoped_vendor_id)
            .bind(scoped_vendor_revision)
            .bind(resolved_account_scope.as_deref())
            .bind(input.scope_kind)
            .bind(input.model_aliases)
            .bind(input.basis_kind)
            .bind(input.currency)
            .bind(tz)
            .bind(input.effective_from)
            .bind(input.effective_until)
            .bind(derived_status)
            .bind(input.pricing_wait_status)
            .bind(next_revision)
            .bind(input.raw_expression)
            .bind(input.parse_status)
            .bind(input.parse_gaps)
            .bind(&terms_json)
            .bind(input.computation_tree)
            .bind(input.idempotency_key)
            .bind(actor_kind)
            .bind(actor_id)
            .fetch_one(&mut *tx)
            .await?;

        for (idx, term) in input.terms.iter().enumerate() {
            sqlx::query(
                "INSERT INTO procurement_agreement_terms (
                    id, agreement_id, term_order, term_kind, applies_to_dimension,
                    multiplier_num, multiplier_den, threshold_nanos, extra_amount_nanos,
                    cap_tokens, cap_months, minimum_spend_nanos, account_shared,
                    effective_from, effective_until, metadata
                ) VALUES (
                    $1, $2, $3, $4, $5,
                    $6, $7, $8, $9,
                    $10, $11, $12, $13,
                    $14::timestamptz, $15::timestamptz, $16
                )",
            )
            .bind(Uuid::new_v4())
            .bind(agreement_id)
            .bind(i32::try_from(idx).unwrap_or(0))
            .bind(&term.term_kind)
            .bind(&term.applies_to_dimension)
            .bind(term.multiplier_num)
            .bind(term.multiplier_den)
            .bind(term.threshold_nanos)
            .bind(term.extra_amount_nanos)
            .bind(term.cap_tokens)
            .bind(term.cap_months)
            .bind(term.minimum_spend_nanos)
            .bind(term.account_shared)
            .bind(&term.effective_from)
            .bind(&term.effective_until)
            .bind(&term.metadata)
            .execute(&mut *tx)
            .await?;
        }

        crate::commit_tx(tx).await?;
        Ok(UpsertProcurementAgreementOutcome::Saved(saved))
    }

    /// Cancel an existing procurement agreement by ID + optimistic `expected_revision`.
    /// Cancellation ONLY terminates the targeted agreement and NEVER creates a replacement discount.
    pub async fn cancel_procurement_agreement(
        &self,
        provider_id: Uuid,
        agreement_id: Uuid,
        expected_revision: i64,
    ) -> Result<ProcurementAgreementRecord, StoreError> {
        let query = format!(
            "UPDATE procurement_agreements
             SET status = 'cancelled',
                 cancelled_at = clock_timestamp(),
                 updated_at = clock_timestamp()
             WHERE id = $1
               AND provider_id = $2
               AND revision = $3
               AND status IN ('draft', 'active', 'scheduled')
             RETURNING {AGREEMENT_COLS}"
        );
        sqlx::query_as::<_, ProcurementAgreementRecord>(&query)
            .bind(agreement_id)
            .bind(provider_id)
            .bind(expected_revision)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::Conflict)
    }

    /// Read itemized runtime provider payable breakdowns (including uncertain & pending-reconciliation rows).
    pub async fn list_provider_earning_breakdowns(
        &self,
        provider_id: Uuid,
        only_pending: bool,
        limit: i64,
    ) -> Result<Vec<ProviderEarningBreakdownRecord>, StoreError> {
        self.provider_breakdown_page(provider_id, only_pending, limit.clamp(1, 200), None)
            .await
    }

    pub async fn provider_breakdown_page(
        &self,
        provider_id: Uuid,
        only_pending: bool,
        limit: i64,
        after: Option<Uuid>,
    ) -> Result<Vec<ProviderEarningBreakdownRecord>, StoreError> {
        let bounded = limit.clamp(1, 201);
        let query = format!(
            "SELECT {BREAKDOWN_COLS}
             FROM provider_earning_breakdowns
             WHERE provider_id = $1
               AND ($2::boolean = FALSE OR reconciliation_status IN ('pending_reconciliation', 'disputed') OR settlement_certainty <> 'verified')
               AND ($4::uuid IS NULL OR (created_at,attempt_id) < (
                   SELECT b.created_at,b.attempt_id FROM provider_earning_breakdowns b
                   WHERE b.provider_id=$1 AND b.attempt_id=$4
               ))
             ORDER BY created_at DESC, attempt_id DESC
             LIMIT $3"
        );
        let rows = sqlx::query_as::<_, ProviderEarningBreakdownRecord>(&query)
            .bind(provider_id)
            .bind(only_pending)
            .bind(bounded)
            .bind(after)
            .fetch_all(&self.pool)
            .await?;
        Ok(rows)
    }

    /// Audited supplier bill reconciliation for an uncertain or pending-reconciliation attempt.
    /// Records `reconciled_amount_nanos`, exact `variance_nanos`, and `variance_reason`, and posts
    /// verified payable into `provider_earnings` when a formerly uncertain attempt is resolved.
    pub async fn reconcile_provider_attempt_breakdown(
        &self,
        attempt_id: Uuid,
        reconciled_amount_nanos: i64,
        variance_reason: &str,
        actor: OperatorAuditActor,
    ) -> Result<ProviderEarningBreakdownRecord, StoreError> {
        if reconciled_amount_nanos < 0 || variance_reason.trim().is_empty() {
            return Err(StoreError::InvalidPrice);
        }
        let (actor_kind, actor_id) = match actor {
            OperatorAuditActor::Installation => ("installation", None),
            OperatorAuditActor::Operator(id) => ("operator", Some(id)),
        };
        let mut tx = self.begin_bounded_recording().await?;
        let current_q = format!(
            "SELECT {BREAKDOWN_COLS}
             FROM provider_earning_breakdowns
             WHERE attempt_id = $1
             FOR UPDATE"
        );
        let current = sqlx::query_as::<_, ProviderEarningBreakdownRecord>(&current_q)
            .bind(attempt_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(StoreError::Conflict)?;

        // Lock attempt row to serialize with any concurrent late-usage accrual or recovery.
        sqlx::query("SELECT id FROM attempts WHERE id = $1 FOR UPDATE")
            .bind(attempt_id)
            .fetch_optional(&mut *tx)
            .await?;

        let trimmed_reason = variance_reason.trim();
        // Idempotent replay protection: replaying the exact same reconciliation returns
        // the already-reconciled record with zero duplicate adjustments; changing an
        // already-reconciled bill conflicts rather than mutating history.
        if current.reconciliation_status == "reconciled" {
            if current.reconciled_amount_nanos == Some(reconciled_amount_nanos)
                && current.variance_reason.as_deref() == Some(trimmed_reason)
            {
                crate::commit_tx(tx).await?;
                return Ok(current);
            }
            return Err(StoreError::Conflict);
        }

        // Check whether an immutable initial accrual already exists in `provider_earnings`.
        let existing_earning: Option<i64> = sqlx::query_scalar(
            "SELECT amount_nanos FROM provider_earnings WHERE attempt_id = $1 FOR UPDATE",
        )
        .bind(attempt_id)
        .fetch_optional(&mut *tx)
        .await?;

        let baseline_for_variance = existing_earning.or(current.settled_payable_nanos);
        let variance = baseline_for_variance.map(|est| reconciled_amount_nanos - est);

        let update_q = format!(
            "UPDATE provider_earning_breakdowns
             SET reconciliation_status = 'reconciled',
                 reconciled_amount_nanos = $2,
                 variance_nanos = $3,
                 variance_reason = $4,
                 reconciled_by_kind = $5,
                 reconciled_by_id = $6,
                 reconciled_at = clock_timestamp()
             WHERE attempt_id = $1
             RETURNING {BREAKDOWN_COLS}"
        );
        let updated = sqlx::query_as::<_, ProviderEarningBreakdownRecord>(&update_q)
            .bind(attempt_id)
            .bind(reconciled_amount_nanos)
            .bind(variance)
            .bind(trimmed_reason)
            .bind(actor_kind)
            .bind(actor_id)
            .fetch_one(&mut *tx)
            .await?;

        if let Some(initial_amount) = existing_earning {
            // Attempt was already accrued in `provider_earnings` (e.g., pending_reconciliation).
            // Append an immutable reconciliation adjustment so `provider_effective_payables`
            // reflects `reconciled_amount_nanos` identically across reports, unpaid totals,
            // and settlements without mutating the append-only `provider_earnings` row.
            let delta = reconciled_amount_nanos
                .checked_sub(initial_amount)
                .ok_or(StoreError::AggregateOverflow)?;
            if delta != 0 {
                let idempotency_key = format!("reconcile:{attempt_id}:{reconciled_amount_nanos}");
                sqlx::query(
                    "INSERT INTO provider_payable_adjustments (
                        attempt_id, provider_id, currency, delta_nanos,
                        reconciled_amount_nanos, reason, idempotency_key,
                        actor_kind, actor_operator_id
                     ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
                     ON CONFLICT (attempt_id, idempotency_key) DO NOTHING",
                )
                .bind(attempt_id)
                .bind(current.provider_id)
                .bind(&current.currency)
                .bind(delta)
                .bind(reconciled_amount_nanos)
                .bind(trimmed_reason)
                .bind(&idempotency_key)
                .bind(actor_kind)
                .bind(actor_id)
                .execute(&mut *tx)
                .await?;
            }
        } else {
            // Attempt had been held out of `provider_earnings` because usage or modality
            // pricing was uncertain. Post the single verified reconciled payable now.
            let tokens: Option<(i64, i64)> = sqlx::query_as(
                "SELECT COALESCE(prompt_tokens, 0), COALESCE(completion_tokens, 0) FROM attempts WHERE id = $1",
            )
            .bind(attempt_id)
            .fetch_optional(&mut *tx)
            .await?;
            if let Some((prompt_tokens, completion_tokens)) = tokens {
                sqlx::query(
                    "INSERT INTO provider_earnings(
                        attempt_id, provider_id, revision_id, currency, amount_nanos,
                        prompt_tokens, completion_tokens, context_minimum_input_tokens
                     ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                     ON CONFLICT (attempt_id) DO NOTHING",
                )
                .bind(attempt_id)
                .bind(current.provider_id)
                .bind(current.offer_revision_id)
                .bind(&current.currency)
                .bind(reconciled_amount_nanos)
                .bind(prompt_tokens)
                .bind(completion_tokens)
                .bind(current.context_minimum_input_tokens)
                .execute(&mut *tx)
                .await?;
            }
        }

        crate::commit_tx(tx).await?;
        Ok(updated)
    }

    /// Resolve currently effective approved `procurement_agreements` for one
    /// `(provider_id, vendor_id, vendor_revision, account_scope_key, model_alias)`
    /// tuple so onboarding & verification jobs can evaluate direct unit rates
    /// (`fixed_fee` per-1M token rates), `free_allowance`, or official-basis
    /// multipliers without asking the operator to re-enter rates manually.
    pub async fn resolve_active_agreement_rates_for_vendor_model(
        &self,
        provider_id: Uuid,
        vendor_id: Uuid,
        vendor_revision: i64,
        account_scope_key: Option<&str>,
        model_alias: &str,
        upstream_model: &str,
    ) -> Result<Option<ResolvedProcurementAgreementRates>, StoreError> {
        type Row = (
            Uuid,
            i64,
            String,
            String,
            String,
            Vec<String>,
            Value,
            i64,
            Option<i64>,
        );
        let rows: Vec<Row> = sqlx::query_as(
            "WITH target_vendor AS (
                 SELECT v.id, v.revision AS live_revision,
                        COALESCE(m.credential_secret_revision, 1) AS secret_revision
                 FROM vendors v
                 LEFT JOIN vendor_credential_metadata m ON m.vendor_id = v.id
                 WHERE v.id = $2
             )
             SELECT a.id, a.revision, a.scope_kind, a.basis_kind, a.currency, a.model_aliases, a.terms_json,
                    extract(epoch from a.effective_from)::bigint,
                    CASE WHEN a.effective_until IS NOT NULL THEN extract(epoch from a.effective_until)::bigint END
             FROM procurement_agreements a
             LEFT JOIN target_vendor tv ON tv.id = $2
             WHERE a.provider_id = $1
               AND a.status = 'active'
               AND a.parse_status = 'deterministic'
               AND a.effective_from <= clock_timestamp()
               AND (a.effective_until IS NULL OR a.effective_until > clock_timestamp())
               AND (
                   (
                       a.vendor_id = $2
                       AND (
                           a.vendor_revision IS NULL
                           OR a.vendor_revision = $3
                           OR (
                               -- Preserve agreement continuity across pause/resume/config bumps
                               -- on the SAME continuous API-key secret identity, while strictly
                               -- isolating staged rotation candidates ($3 != live_revision) and
                               -- post-rotation credentials (vendor_revision < secret_revision).
                               tv.live_revision IS NOT NULL
                               AND $3 = tv.live_revision
                               AND a.vendor_revision >= tv.secret_revision
                               AND a.vendor_revision <= tv.live_revision
                           )
                       )
                   )
                   OR (
                       a.vendor_id IS NULL
                       AND $4::text IS NOT NULL
                       AND a.account_scope_key = $4
                   )
                   OR (
                       a.vendor_id IS NULL
                       AND a.account_scope_key IS NULL
                       AND a.scope_kind = 'model'
                   )
               )
             ORDER BY
               CASE a.scope_kind WHEN 'model' THEN 0 WHEN 'credential' THEN 1 ELSE 2 END ASC,
               CASE WHEN a.vendor_id = $2 THEN 0 ELSE 1 END ASC,
               COALESCE(a.vendor_revision, 0) DESC,
               a.revision DESC,
               a.created_at DESC",
        )
        .bind(provider_id)
        .bind(vendor_id)
        .bind(vendor_revision)
        .bind(account_scope_key)
        .fetch_all(&self.pool)
        .await?;

        for (
            agreement_id,
            agreement_revision,
            scope_kind,
            basis_kind,
            currency,
            model_aliases,
            terms_val,
            effective_from_epoch,
            effective_until_epoch,
        ) in rows
        {
            if scope_kind == "model"
                && !model_aliases
                    .iter()
                    .any(|m| m == model_alias || m == upstream_model)
            {
                continue;
            }
            let terms: Vec<StructuredProcurementTerm> =
                serde_json::from_value(terms_val).unwrap_or_default();
            if terms.is_empty() {
                continue;
            }
            let has_free_all = terms
                .iter()
                .any(|t| t.term_kind == "free_allowance" && t.applies_to_dimension.is_none());
            if has_free_all {
                return Ok(Some(ResolvedProcurementAgreementRates {
                    agreement_id,
                    agreement_revision,
                    basis_kind,
                    currency,
                    prompt_rate_per_1m_nanos: Some(0),
                    completion_rate_per_1m_nanos: Some(0),
                    cached_prompt_rate_per_1m_nanos: Some(0),
                    effective_from_epoch: Some(effective_from_epoch),
                    effective_until_epoch,
                    terms,
                }));
            }
            let direct_in = select_direct_unit_rate(&terms, "input_tokens");
            let direct_out = select_direct_unit_rate(&terms, "output_tokens");
            let direct_cached = select_direct_unit_rate(&terms, "cached_input_tokens");
            if direct_in.is_some() && direct_out.is_some() {
                return Ok(Some(ResolvedProcurementAgreementRates {
                    agreement_id,
                    agreement_revision,
                    basis_kind,
                    currency,
                    prompt_rate_per_1m_nanos: direct_in,
                    completion_rate_per_1m_nanos: direct_out,
                    cached_prompt_rate_per_1m_nanos: direct_cached,
                    effective_from_epoch: Some(effective_from_epoch),
                    effective_until_epoch,
                    terms,
                }));
            }
            // Official-basis multiplier agreement (caller applies multiplier against verified official rate).
            if basis_kind == "official_list" {
                return Ok(Some(ResolvedProcurementAgreementRates {
                    agreement_id,
                    agreement_revision,
                    basis_kind,
                    currency,
                    prompt_rate_per_1m_nanos: None,
                    completion_rate_per_1m_nanos: None,
                    cached_prompt_rate_per_1m_nanos: None,
                    effective_from_epoch: Some(effective_from_epoch),
                    effective_until_epoch,
                    terms,
                }));
            }
        }
        Ok(None)
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedProcurementAgreementRates {
    pub agreement_id: Uuid,
    pub agreement_revision: i64,
    pub basis_kind: String,
    pub currency: String,
    pub prompt_rate_per_1m_nanos: Option<i64>,
    pub completion_rate_per_1m_nanos: Option<i64>,
    pub cached_prompt_rate_per_1m_nanos: Option<i64>,
    pub effective_from_epoch: Option<i64>,
    pub effective_until_epoch: Option<i64>,
    pub terms: Vec<StructuredProcurementTerm>,
}

impl ResolvedProcurementAgreementRates {
    pub fn direct_meter_rate(&self, dimension: &str) -> Option<i64> {
        select_direct_unit_rate(&self.terms, dimension)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_human_procurement_expressions_deterministically_and_blocks_ambiguity() {
        let p1 = parse_procurement_expression("下浮二成", "2026-12-01T00:00:00Z", None);
        assert_eq!(p1.parse_status, "deterministic");
        assert_eq!(p1.terms.len(), 1);
        assert_eq!(p1.terms[0].multiplier_num, Some(8_000));
        assert_eq!(p1.terms[0].multiplier_den, Some(10_000));
        assert!(p1.requires_verified_official_basis);

        let p2 = parse_procurement_expression("上浮二成", "2026-12-01T00:00:00Z", None);
        assert_eq!(p2.parse_status, "deterministic");
        assert_eq!(p2.terms[0].multiplier_num, Some(12_000));

        let p3 = parse_procurement_expression(
            "本月输入八折，图片原价",
            "2026-12-01T00:00:00Z",
            Some("2027-01-01T00:00:00Z"),
        );
        assert_eq!(p3.parse_status, "deterministic");
        assert_eq!(p3.terms.len(), 2);
        assert_eq!(
            p3.terms[0].applies_to_dimension.as_deref(),
            Some("input_tokens")
        );
        assert_eq!(p3.terms[0].multiplier_num, Some(8_000));
        assert_eq!(
            p3.terms[1].applies_to_dimension.as_deref(),
            Some("image_input_tokens")
        );
        assert_eq!(p3.terms[1].multiplier_num, Some(10_000));

        // Negation / cancellation NEVER creates a new discount!
        let p4 = parse_procurement_expression("取消八折", "2026-12-15T00:00:00Z", None);
        assert_eq!(p4.intent, "cancel_target");
        assert_eq!(p4.parse_status, "deterministic");
        assert!(p4.terms.is_empty());

        // Threshold surcharge keeps threshold and extra amount distinct!
        let p5 = parse_procurement_expression("满一万后另付三百", "2026-12-01T00:00:00Z", None);
        assert_eq!(p5.parse_status, "deterministic");
        assert_eq!(p5.terms[0].term_kind, "surcharge_threshold");
        assert_eq!(p5.terms[0].threshold_nanos, Some(10_000_000_000_000));
        assert_eq!(p5.terms[0].extra_amount_nanos, Some(300_000_000_000));

        // First-1M cap, monthly minimum, quarterly rebate remain distinct structured terms!
        let p6 = parse_procurement_expression(
            "首百万八折，每月保底500，季度返利5%",
            "2026-12-01T00:00:00Z",
            None,
        );
        assert_eq!(p6.parse_status, "deterministic");
        assert_eq!(p6.terms.len(), 3);
        assert_eq!(p6.terms[0].term_kind, "tiered_cap");
        assert_eq!(p6.terms[0].cap_tokens, Some(1_000_000));
        assert_eq!(p6.terms[1].term_kind, "monthly_minimum");
        assert_eq!(p6.terms[1].minimum_spend_nanos, Some(500_000_000_000));
        assert!(p6.terms[1].account_shared);
        assert_eq!(p6.terms[2].term_kind, "quarterly_rebate");

        // Ambiguous wording stays in draft with explicit parse_gaps!
        let p7 =
            parse_procurement_expression("大概八折左右，视情况而定", "2026-12-01T00:00:00Z", None);
        assert_eq!(p7.intent, "draft_only");
        assert_ne!(p7.parse_status, "deterministic");
        assert!(!p7.parse_gaps.is_empty());

        // Exact rational arithmetic never rounds positive base * positive multiplier to 0.
        assert_eq!(
            apply_exact_rational_nanos(100_000_000, 8_000, 10_000),
            Some(80_000_000)
        );
        assert_eq!(apply_exact_rational_nanos(1, 1, 10_000), Some(1));
        assert_eq!(apply_exact_rational_nanos(100_000_000, 0, 10_000), Some(0));

        // Direct per-1M unit rate parsing in Chinese & English (exact integer nanos, zero floats).
        let p8 = parse_procurement_expression(
            "每百万输入 1 美元，每百万输出 2 美元",
            "2026-12-15T00:00:00Z",
            None,
        );
        assert_eq!(p8.parse_status, "deterministic");
        assert!(!p8.requires_verified_official_basis);
        assert_eq!(p8.terms.len(), 2);
        assert_eq!(p8.terms[0].term_kind, "fixed_fee");
        assert_eq!(
            p8.terms[0].applies_to_dimension.as_deref(),
            Some("input_tokens")
        );
        assert_eq!(p8.terms[0].extra_amount_nanos, Some(1_000_000_000));
        assert_eq!(
            p8.terms[1].applies_to_dimension.as_deref(),
            Some("output_tokens")
        );
        assert_eq!(p8.terms[1].extra_amount_nanos, Some(2_000_000_000));
        assert_eq!(p8.computation_tree["detected_currency"], json!("USD"));

        let p9 = parse_procurement_expression(
            "$0.042 per 1M input tokens, output free",
            "2026-12-15T00:00:00Z",
            None,
        );
        assert_eq!(p9.parse_status, "deterministic");
        assert_eq!(p9.terms[0].extra_amount_nanos, Some(42_000_000));
        assert_eq!(p9.terms[1].extra_amount_nanos, Some(0));

        // Non-text VIDEO output tokens MUST mark uncertain pending verification rather than flattening into text output!
        let video_out =
            evaluate_attempt_procurement_settlement(&AttemptProcurementSettlementInput {
                base_request_fee_nanos: 0,
                prompt_tokens: 100,
                completion_tokens: 50,
                cached_input_tokens: None,
                cache_write_input_tokens: None,
                reasoning_output_tokens: None,
                base_prompt_rate: 1_500_000_000,
                base_completion_rate: 9_000_000_000,
                base_cached_rate: None,
                base_cache_write_rate: None,
                base_reasoning_rate: None,
                context_minimum_input_tokens: None,
                modality_details: &[crate::ModalityTokenDetail {
                    modality: "VIDEO".into(),
                    input_tokens: 0,
                    cached_input_tokens: 0,
                    output_tokens: 50,
                }],
                active_terms: &[],
                modality_rates_json: &json!({}),
                time_window_band: "standard",
            })
            .expect("evaluate video output");
        assert_eq!(video_out.settlement_certainty, "uncertain");
        assert_eq!(video_out.settled_payable_nanos, None);
    }

    #[test]
    fn fixed_request_charge_is_once_even_with_zero_token_rates() {
        let data = json!({});
        let mut input = AttemptProcurementSettlementInput {
            base_request_fee_nanos: 500000,
            prompt_tokens: 45,
            completion_tokens: 3,
            cached_input_tokens: None,
            cache_write_input_tokens: None,
            reasoning_output_tokens: None,
            base_prompt_rate: 0,
            base_completion_rate: 0,
            base_cached_rate: None,
            base_cache_write_rate: None,
            base_reasoning_rate: None,
            context_minimum_input_tokens: None,
            modality_details: &[],
            active_terms: &[],
            modality_rates_json: &data,
            time_window_band: "standard",
        };
        assert_eq!(
            evaluate_attempt_procurement_settlement(&input)
                .unwrap()
                .settled_payable_nanos,
            Some(500000)
        );
        input.base_prompt_rate = 100000000;
        input.base_completion_rate = 400000000;
        let priced = evaluate_attempt_procurement_settlement(&input).unwrap();
        assert_eq!(priced.settled_payable_nanos, Some(505700));
        assert_eq!(priced.supported_dimensions[2]["dimension"], "requests");
        input.base_request_fee_nanos = i64::MAX;
        assert!(evaluate_attempt_procurement_settlement(&input).is_err());
    }

    #[test]
    fn provider_earning_breakdown_serializes_i64_max_nanos_as_exact_decimal_strings() {
        let record = ProviderEarningBreakdownRecord {
            attempt_id: Uuid::nil(),
            provider_id: Uuid::nil(),
            vendor_id: None,
            vendor_revision: Some(2),
            account_scope_key: Some("acct:primary".into()),
            model_alias: "gemini-2.5-flash-lite".into(),
            offer_revision_id: Uuid::nil(),
            agreement_id: None,
            agreement_revision: None,
            currency: "USD".into(),
            timezone: "UTC".into(),
            applied_time_band: "holiday_calendar_absent_peak_bound".into(),
            context_minimum_input_tokens: Some(0),
            reserved_bound_nanos: Some(i64::MAX),
            base_unadjusted_nanos: Some(9_007_199_254_740_993),
            settled_payable_nanos: Some(i64::MAX - 1),
            settlement_certainty: "pending_reconciliation".into(),
            supported_dimensions: json!([{
                "dimension": "audio_input_tokens",
                "modality": "AUDIO",
                "tokens": 1200,
                "amount_nanos": i64::MAX.to_string(),
            }]),
            unsupported_dimensions: json!([{
                "dimension": "web_search_grounding",
                "reason": "unsupported_grounding_surcharge",
            }]),
            reconciliation_status: "reconciled".into(),
            reconciled_amount_nanos: Some(i64::MAX),
            variance_nanos: Some(1),
            variance_reason: Some("Supplier statement matched".into()),
            reconciled_by_kind: Some("operator".into()),
            reconciled_by_id: None,
            reconciled_at: None,
            computation_tree: json!({}),
            created_at: "2026-12-15T12:00:00Z".into(),
        };
        let encoded = serde_json::to_value(&record).expect("serialize breakdown");
        assert_eq!(
            encoded["reserved_bound_nanos"],
            json!("9223372036854775807")
        );
        assert_eq!(encoded["base_unadjusted_nanos"], json!("9007199254740993"));
        assert_eq!(
            encoded["settled_payable_nanos"],
            json!("9223372036854775806")
        );
        assert_eq!(
            encoded["reconciled_amount_nanos"],
            json!("9223372036854775807")
        );
        assert_eq!(encoded["variance_nanos"], json!("1"));
    }
}
