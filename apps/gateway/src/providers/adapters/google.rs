use super::{ProviderAdapter, types::*};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Google;
pub static ADAPTER: Google = Google;

/// Official first-party Google AI Studio / Gemini Developer API pricing specification.
/// Canonical no-redirect Markdown endpoint (`https://aistudio.google.com/docs/pricing.md`).
/// Never hardcodes rates or overrides account-specific billing agreements; parses live
/// published Paid Tier rates fail-closed with date windows, context tiers, and modalities.
pub const OFFICIAL_PRICE_SOURCE: &str = "https://aistudio.google.com/docs/pricing.md";

impl ProviderAdapter for Google {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "google",
            name: "Google AI Studio",
            protocol: "gemini",
            api_base: "https://generativelanguage.googleapis.com/v1beta",
            website: "https://aistudio.google.com/apikey",
            api_key_url: Some("https://aistudio.google.com/apikey"),
            api_key_url_kind: Some(ApiKeyHelpKind::Direct),
            model_families: &["google", "gemini", "gemma", "imagen", "veo"],
            known_model_names: Vec::new(),
            price_support: PriceSupport::OfficialMarkdown,
            price_source: OFFICIAL_PRICE_SOURCE,
            adapter_version: ADAPTER_VERSION,
            capabilities: &[
                "official_endpoint",
                "model_catalog_discovery",
                "official_markdown_prices",
                "context_length_tiers",
                "date_window_prices",
                "fail_closed_schema",
            ],
            price_currency: Some("USD"),
        }
    }

    fn pricing(&self, document: &Value) -> Pricing {
        let today = current_utc_date();
        self.parse_for_date(document, today).unwrap_or_else(|| {
            Pricing::unavailable_with_recovery(
                self.descriptor().price_source,
                "official_price_schema_changed",
                recovery::REVIEW_SOURCE_CONTRACT,
            )
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CivilDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl CivilDate {
    fn format_iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// Howard Hinnant's exact civil-from-days conversion (UTC calendar date from epoch seconds).
pub(crate) fn current_utc_date() -> CivilDate {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + i64::from(m <= 2)) as i32;
    CivilDate {
        year,
        month: m as u8,
        day: d as u8,
    }
}

fn parse_english_date(raw: &str) -> Option<CivilDate> {
    let cleaned = raw
        .trim()
        .trim_end_matches(['.', ',', ';', ')'])
        .replace(',', " ");
    let parts: Vec<&str> = cleaned.split_whitespace().collect();
    if parts.len() < 3 {
        return None;
    }
    let month = match parts[0].to_ascii_lowercase().as_str() {
        "january" | "jan" => 1,
        "february" | "feb" => 2,
        "march" | "mar" => 3,
        "april" | "apr" => 4,
        "may" => 5,
        "june" | "jun" => 6,
        "july" | "jul" => 7,
        "august" | "aug" => 8,
        "september" | "sep" | "sept" => 9,
        "october" | "oct" => 10,
        "november" | "nov" => 11,
        "december" | "dec" => 12,
        _ => return None,
    };
    let day: u8 = parts[1].parse().ok()?;
    let year: i32 = parts[2].parse().ok()?;
    if !(1..=31).contains(&day) || !(2020..=2100).contains(&year) {
        return None;
    }
    Some(CivilDate { year, month, day })
}

#[derive(Clone, Debug)]
struct ParsedCellEntry {
    amount: String,
    /// `None` = base tier (`<= threshold` or flat). `Some(min_tokens)` = inclusive threshold (`> 200k` -> `200_001`).
    min_prompt_tokens: Option<u64>,
    effective_until: Option<CivilDate>,
    effective_from: Option<CivilDate>,
    modality_label: Option<String>,
}

#[derive(Default)]
struct ResolvedCell {
    base_amount: Option<String>,
    /// Inclusive prompt threshold -> USD per 1M tokens.
    tiers: BTreeMap<u64, String>,
    effective_until: Option<CivilDate>,
    upcoming_from: Option<CivilDate>,
    upcoming_amount: Option<String>,
    modality_rates: BTreeMap<String, String>,
    has_audio_separate: bool,
    has_image_or_video_separate: bool,
    has_cache_storage: bool,
    audio_only: bool,
    failed_closed: bool,
}

fn strip_markdoc_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("{%") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("%}") {
            rest = &after[end + 2..];
        } else {
            break;
        }
    }
    out.push_str(rest);
    out
}

fn extract_leading_usd_amount(line: &str) -> Option<(String, &str)> {
    let trimmed = line.trim();
    let after_dollar = trimmed.strip_prefix('$')?;
    let mut end = 0usize;
    let mut seen_dot = false;
    for (idx, ch) in after_dollar.char_indices() {
        if ch.is_ascii_digit() {
            end = idx + ch.len_utf8();
        } else if ch == '.' && !seen_dot {
            seen_dot = true;
            end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 {
        return None;
    }
    let raw_num = &after_dollar[..end];
    let normalized = decimal(&Value::String(raw_num.to_owned()))?;
    Some((normalized, &after_dollar[end..]))
}

fn parse_threshold_tokens(raw: &str) -> Option<u64> {
    let cleaned = raw.trim().to_ascii_lowercase().replace(',', "");
    if let Some(num) = cleaned.strip_suffix('k') {
        let base: u64 = num.trim().parse().ok()?;
        return base.checked_mul(1_000);
    }
    if let Some(num) = cleaned.strip_suffix('m') {
        let base: u64 = num.trim().parse().ok()?;
        return base.checked_mul(1_000_000);
    }
    cleaned.parse().ok()
}

fn parse_prompt_tier_constraint(tail: &str) -> Option<Option<u64>> {
    let lower = tail.to_ascii_lowercase();
    if let Some(pos) = lower.find("<=") {
        let after = lower[pos + 2..].trim_start();
        let token = after.split_whitespace().next()?;
        if parse_threshold_tokens(token).is_some() {
            return Some(None); // base tier (`<= N`)
        }
    }
    if let Some(pos) = lower.find('>') {
        let after = lower[pos + 1..].trim_start();
        let token = after.split_whitespace().next()?;
        if let Some(limit) = parse_threshold_tokens(token) {
            // `prompts > 200k` means inclusive `minimum_input_tokens = 200_001`.
            return Some(Some(limit.saturating_add(1)));
        }
    }
    None
}

fn extract_parenthetical_modality(tail: &str) -> Option<String> {
    let open = tail.find('(')?;
    let rest = &tail[open + 1..];
    let close = rest.find(')')?;
    let inside = rest[..close].trim().to_ascii_lowercase();
    if inside.is_empty() {
        return None;
    }
    Some(inside)
}

fn is_text_eligible_modality(label: &str) -> bool {
    label.contains("text")
}

fn parse_paid_cell(raw_cell: &str, today: CivilDate) -> ResolvedCell {
    let mut res = ResolvedCell::default();
    let cleaned = strip_markdoc_inline(raw_cell);
    let mut text_entries: Vec<ParsedCellEntry> = Vec::new();
    let mut saw_any_non_text_modality = false;

    for raw_line in cleaned.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.contains("storage price") || lower.contains("per hour") {
            res.has_cache_storage = true;
            continue;
        }
        if lower.starts_with("not available")
            || lower.starts_with("free of charge")
            || lower.starts_with("implicit caching")
            || lower.starts_with("explicit caching")
            || lower.starts_with("n/a")
            || lower.starts_with("contact sales")
        {
            continue;
        }

        let Some((amount, tail)) = extract_leading_usd_amount(line) else {
            continue;
        };
        let tail_lower = tail.to_ascii_lowercase();
        // Skip per-request / per-image / per-second / per-minute / per-1000 unit lines
        if tail_lower.contains("/ 1,000")
            || tail_lower.contains("per 1,000")
            || tail_lower.contains("/image")
            || tail_lower.contains("per image")
            || tail_lower.contains("/second")
            || tail_lower.contains("per second")
            || tail_lower.contains("/ 1,000,000 tokens per hour")
        {
            continue;
        }

        // Check modality label if present (e.g. `(text / image / video)` vs `(audio)`)
        let modality = extract_parenthetical_modality(tail);
        if let Some(ref m) = modality
            && !m.contains("thinking")
            && !m.contains("prompt")
            && !m.contains("token")
            && !m.contains("storage")
            && !is_text_eligible_modality(m)
        {
            saw_any_non_text_modality = true;
            if m.contains("audio") {
                res.has_audio_separate = true;
            } else {
                res.has_image_or_video_separate = true;
            }
            res.modality_rates.insert(m.clone(), amount);
            continue;
        }

        let min_prompt_tokens = parse_prompt_tier_constraint(tail).flatten();

        // Parse explicit calendar date windows (`through <date>` / `starting <date>`)
        let mut effective_until = None;
        let mut effective_from = None;
        if let Some(pos) = tail_lower.find("through ") {
            effective_until = parse_english_date(&tail[pos + "through ".len()..]);
            if effective_until.is_none() {
                res.failed_closed = true;
                return res;
            }
        }
        if let Some(pos) = tail_lower.find("starting ") {
            effective_from = parse_english_date(&tail[pos + "starting ".len()..]);
            if effective_from.is_none() {
                res.failed_closed = true;
                return res;
            }
        }

        text_entries.push(ParsedCellEntry {
            amount,
            min_prompt_tokens,
            effective_until,
            effective_from,
            modality_label: modality,
        });
    }

    if text_entries.is_empty() {
        if saw_any_non_text_modality {
            res.audio_only = true;
        }
        return res;
    }

    // Group entries by prompt threshold (`None` = base, `Some(min_tokens)` = higher tier)
    // and resolve date windows cleanly per tier!
    let mut by_tier: BTreeMap<Option<u64>, Vec<ParsedCellEntry>> = BTreeMap::new();
    for entry in text_entries {
        by_tier
            .entry(entry.min_prompt_tokens)
            .or_default()
            .push(entry);
    }

    for (tier_key, entries) in by_tier {
        let has_dated = entries
            .iter()
            .any(|e| e.effective_until.is_some() || e.effective_from.is_some());
        if has_dated {
            let mut active_matches: Vec<&ParsedCellEntry> = Vec::new();
            for e in &entries {
                let started = e.effective_from.is_none_or(|d| today >= d);
                let not_ended = e.effective_until.is_none_or(|d| today <= d);
                if started && not_ended {
                    active_matches.push(e);
                } else if let Some(start) = e.effective_from
                    && start > today
                    && res.upcoming_from.is_none_or(|cur| start < cur)
                {
                    res.upcoming_from = Some(start);
                    res.upcoming_amount = Some(e.amount.clone());
                }
            }
            if active_matches.len() != 1 {
                // Fail closed when date windows overlap or no currently valid window exists!
                res.failed_closed = true;
                return res;
            }
            let chosen = active_matches[0];
            if let Some(until) = chosen.effective_until
                && res.effective_until.is_none_or(|cur| until < cur)
            {
                res.effective_until = Some(until);
            }
            match tier_key {
                None => res.base_amount = Some(chosen.amount.clone()),
                Some(min_tokens) => {
                    res.tiers.insert(min_tokens, chosen.amount.clone());
                }
            }
        } else {
            // Multiple undated entries for the same tier must agree (unless modality already split them).
            let first = &entries[0];
            if entries.iter().any(|e| e.amount != first.amount) {
                res.failed_closed = true;
                return res;
            }
            let _ = &first.modality_label;
            match tier_key {
                None => res.base_amount = Some(first.amount.clone()),
                Some(min_tokens) => {
                    res.tiers.insert(min_tokens, first.amount.clone());
                }
            }
        }
    }

    res
}

fn extract_section_model_ids(header_block: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut rest = header_block;
    while let Some(start) = rest.find("[`") {
        let after = &rest[start + 2..];
        let Some(end_tick) = after.find("`](/docs/models/") else {
            rest = after;
            continue;
        };
        let id = after[..end_tick].trim();
        if !id.is_empty()
            && id.len() <= 120
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            && !ids.iter().any(|existing: &String| existing == id)
        {
            ids.push(id.to_owned());
        }
        rest = &after[end_tick + 2..];
    }
    ids
}

fn parse_markdoc_table_rows(table_body: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    for block in table_body.split("\n  ---") {
        let mut cells: Vec<String> = Vec::new();
        for line in block.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed == "---" {
                continue;
            }
            if let Some(after_bullet) = trimmed.strip_prefix("* ") {
                cells.push(after_bullet.trim().to_owned());
            } else if let Some(last) = cells.last_mut() {
                last.push('\n');
                last.push_str(trimmed);
            }
        }
        if !cells.is_empty() {
            rows.push(cells);
        }
    }
    rows
}

fn extract_tables_with_tabs(section: &str) -> Vec<(Option<&'static str>, &str)> {
    let mut out = Vec::new();
    if section.contains("{% tab ") {
        let mut cursor = section;
        while let Some(tab_pos) = cursor.find("{% tab ") {
            let after_tab = &cursor[tab_pos..];
            let Some(tag_end) = after_tab.find("%}") else {
                break;
            };
            let tag = &after_tab[..tag_end + 2];
            let tab_body_start = &after_tab[tag_end + 2..];
            let Some(tab_close) = tab_body_start.find("{% /tab %}") else {
                break;
            };
            let tab_body = &tab_body_start[..tab_close];
            let condition = if tag.contains("title=\"Standard\"") {
                Some(None)
            } else if tag.contains("title=\"Batch\"") {
                Some(Some("batch"))
            } else if tag.contains("title=\"Flex\"") {
                Some(Some("flex"))
            } else if tag.contains("title=\"Priority\"") {
                Some(Some("priority"))
            } else {
                None
            };
            if let Some(cond) = condition
                && let Some(t_start) = tab_body.find("{% table %}")
                && let Some(t_end) = tab_body[t_start..].find("{% /table %}")
            {
                let table_str = &tab_body[t_start + "{% table %}".len()..t_start + t_end];
                out.push((cond, table_str));
            }
            cursor = &tab_body_start[tab_close + "{% /tab %}".len()..];
        }
    } else if let Some(t_start) = section.find("{% table %}")
        && let Some(t_end) = section[t_start..].find("{% /table %}")
    {
        let table_str = &section[t_start + "{% table %}".len()..t_start + t_end];
        out.push((None, table_str));
    }
    out
}

impl Google {
    pub(crate) fn parse_for_date(&self, document: &Value, today: CivilDate) -> Option<Pricing> {
        let text = document.as_str()?;
        if !text.contains("Gemini Developer API pricing")
            || !text.contains("per 1M tokens in USD")
        {
            return None;
        }

        let mut discounts = Vec::new();
        // Capture global upcoming pricing notices (e.g. cache write effective dates)
        if let Some(first_h2) = text.find("\n## ") {
            let preamble = &text[..first_h2];
            let mut cursor = preamble;
            while let Some(start) = cursor.find("{% callout type=\"warning\" %}") {
                let after = &cursor[start + "{% callout type=\"warning\" %}".len()..];
                let Some(end) = after.find("{% /callout %}") else {
                    break;
                };
                let notice = after[..end].trim();
                if !notice.is_empty() && notice.len() <= 1000 {
                    discounts.push(Discount {
                        model: None,
                        kind: "upcoming_schedule_change",
                        description: notice.to_owned(),
                        source_rules: None,
                    });
                }
                cursor = &after[end + "{% /callout %}".len()..];
            }
        }

        let mut prices: Vec<ModelPrice> = Vec::new();
        let mut seen_models = std::collections::BTreeSet::new();

        // Split on top-level `## ` sections
        let sections: Vec<&str> = text.split("\n## ").skip(1).collect();
        for section in sections {
            // Model IDs appear in the header block before `{% hr /%}` or first `{% tabs %}`/`{% table %}`
            let header_end = section
                .find("{% hr /%}")
                .or_else(|| section.find("{% tabs %}"))
                .or_else(|| section.find("{% table %}"))
                .unwrap_or(section.len());
            let model_ids = extract_section_model_ids(&section[..header_end]);
            if model_ids.is_empty() {
                continue;
            }

            let tables = extract_tables_with_tabs(section);
            if tables.is_empty() {
                continue;
            }

            let mut model_rates: Vec<Rate> = Vec::new();
            let mut unsupported: Vec<String> = Vec::new();
            let mut std_context_tiers: Vec<Value> = Vec::new();
            let mut effective_until: Option<CivilDate> = None;
            let mut upcoming_from: Option<CivilDate> = None;
            let mut modality_rules = serde_json::Map::new();
            let mut thinking_included = false;
            let mut standard_failed_closed = false;

            for (condition, table_str) in tables {
                let rows = parse_markdoc_table_rows(table_str);
                let Some(header) = rows.first() else {
                    continue;
                };
                if header.len() < 3 {
                    continue;
                }
                let paid_header = strip_markdoc_inline(&header[2]).to_ascii_lowercase();
                if !paid_header.contains("paid tier")
                    || !paid_header.contains("per 1m tokens in usd")
                {
                    continue;
                }

                let mut input_cell: Option<ResolvedCell> = None;
                let mut output_cell: Option<ResolvedCell> = None;
                let mut cache_cell: Option<ResolvedCell> = None;

                for row in rows.iter().skip(1) {
                    if row.len() < 3 {
                        continue;
                    }
                    let feature_clean = strip_markdoc_inline(&row[0]).to_ascii_lowercase();
                    let paid_val = &row[2];
                    if feature_clean.starts_with("input price") {
                        input_cell = Some(parse_paid_cell(paid_val, today));
                    } else if feature_clean.starts_with("output price") {
                        if feature_clean.contains("thinking") {
                            thinking_included = true;
                        }
                        output_cell = Some(parse_paid_cell(paid_val, today));
                    } else if feature_clean.starts_with("context caching price") {
                        cache_cell = Some(parse_paid_cell(paid_val, today));
                    } else if feature_clean.contains("grounding")
                        && !unsupported.iter().any(|u| u == "grounding_tool_charges_separate")
                    {
                        unsupported.push("grounding_tool_charges_separate".to_owned());
                    }
                }

                let (Some(inp), Some(out)) = (input_cell, output_cell) else {
                    continue;
                };
                if inp.failed_closed || out.failed_closed || cache_cell.as_ref().is_some_and(|c| c.failed_closed) {
                    if condition.is_none() {
                        standard_failed_closed = true;
                    }
                    continue;
                }
                if inp.audio_only || out.audio_only {
                    if !unsupported.iter().any(|u| u == "audio_only_modality") {
                        unsupported.push("audio_only_modality".to_owned());
                    }
                    continue;
                }
                let (Some(base_in), Some(base_out)) = (inp.base_amount, out.base_amount) else {
                    continue;
                };

                // If tiered input exists, corresponding tiered output MUST exist (fail closed!).
                if !inp.tiers.is_empty() && inp.tiers.keys().any(|k| !out.tiers.contains_key(k)) {
                    if condition.is_none() {
                        standard_failed_closed = true;
                    }
                    continue;
                }

                model_rates.push(Rate {
                    condition,
                    meter: "input_tokens",
                    amount: base_in,
                    currency: "USD",
                    per_units: 1_000_000,
                    unit: "token",
                });
                model_rates.push(Rate {
                    condition,
                    meter: "output_tokens",
                    amount: base_out,
                    currency: "USD",
                    per_units: 1_000_000,
                    unit: "token",
                });
                if let Some(ref c) = cache_cell
                    && let Some(ref base_cache) = c.base_amount
                {
                    model_rates.push(Rate {
                        condition,
                        meter: "cached_input_tokens",
                        amount: base_cache.clone(),
                        currency: "USD",
                        per_units: 1_000_000,
                        unit: "token",
                    });
                }

                if condition.is_none() {
                    if (inp.has_audio_separate
                        || cache_cell.as_ref().is_some_and(|c| c.has_audio_separate))
                        && !unsupported.iter().any(|u| u == "audio_input_separate_rate")
                    {
                        unsupported.push("audio_input_separate_rate".to_owned());
                    }
                    if (out.has_audio_separate || out.has_image_or_video_separate)
                        && !unsupported
                            .iter()
                            .any(|u| u == "non_text_output_separate_rate")
                    {
                        unsupported.push("non_text_output_separate_rate".to_owned());
                    }
                    if cache_cell.as_ref().is_some_and(|c| c.has_cache_storage)
                        && !unsupported.iter().any(|u| u == "context_cache_storage_per_hour")
                    {
                        unsupported.push("context_cache_storage_per_hour".to_owned());
                    }
                    for (k, v) in inp.modality_rates {
                        modality_rules.insert(format!("input_{k}"), Value::String(v));
                    }
                    for (k, v) in out.modality_rates {
                        modality_rules.insert(format!("output_{k}"), Value::String(v));
                    }
                    for dt in [
                        inp.effective_until,
                        out.effective_until,
                        cache_cell.as_ref().and_then(|c| c.effective_until),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        if effective_until.is_none_or(|cur| dt < cur) {
                            effective_until = Some(dt);
                        }
                    }
                    for dt in [
                        inp.upcoming_from,
                        out.upcoming_from,
                        cache_cell.as_ref().and_then(|c| c.upcoming_from),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        if upcoming_from.is_none_or(|cur| dt < cur) {
                            upcoming_from = Some(dt);
                        }
                    }
                    for (min_tokens, tier_in) in &inp.tiers {
                        if let Some(tier_out) = out.tiers.get(min_tokens) {
                            let tier_cache = cache_cell
                                .as_ref()
                                .and_then(|c| c.tiers.get(min_tokens))
                                .cloned();
                            std_context_tiers.push(json!({
                                "minimum_input_tokens": min_tokens.to_string(),
                                "prompt_per_1m_usd": tier_in,
                                "completion_per_1m_usd": tier_out,
                                "cached_prompt_per_1m_usd": tier_cache,
                            }));
                        }
                    }
                }
            }

            if standard_failed_closed || model_rates.is_empty() {
                continue;
            }

            let mut rules = serde_json::Map::new();
            rules.insert("paid_tier_only".to_owned(), Value::Bool(true));
            if thinking_included {
                rules.insert(
                    "thinking_tokens_included_in_output".to_owned(),
                    Value::Bool(true),
                );
            }
            if !std_context_tiers.is_empty() {
                rules.insert("context_tiers".to_owned(), Value::Array(std_context_tiers));
            }
            if let Some(until) = effective_until {
                rules.insert(
                    "effective_until_inclusive".to_owned(),
                    Value::String(until.format_iso()),
                );
            }
            if let Some(next_start) = upcoming_from {
                rules.insert(
                    "upcoming_effective_from".to_owned(),
                    Value::String(next_start.format_iso()),
                );
            }
            if !modality_rules.is_empty() {
                rules.insert("modality_rates".to_owned(), Value::Object(modality_rules));
            }

            for model_id in model_ids {
                if !seen_models.insert(model_id.clone()) {
                    continue;
                }
                prices.push(ModelPrice {
                    source_rules: Some(Value::Object(rules.clone())),
                    model: model_id,
                    rates: model_rates.clone(),
                    unsupported_dimensions: unsupported.clone(),
                });
            }
        }

        if prices.is_empty() {
            return None;
        }

        Some(Pricing {
            normalization_version: NORMALIZATION_VERSION,
            source_digest: None,
            source_version: Some(format!("utc-date:{}", today.format_iso())),
            conditions: vec![
                PriceCondition {
                    id: "batch",
                    description: "Gemini Batch API asynchronous tier.".to_owned(),
                },
                PriceCondition {
                    id: "flex",
                    description: "Gemini Flex service tier.".to_owned(),
                },
                PriceCondition {
                    id: "priority",
                    description: "Gemini Priority service tier.".to_owned(),
                },
            ],
            observed_at_ms: None,
            status: "partial",
            source: self.descriptor().price_source,
            basis: "official_list",
            prices,
            native_ratios: vec![],
            group_multipliers: Default::default(),
            discounts,
            ambiguities: vec![Ambiguity {
                kind: "public_list_not_account_invoice",
                detail: "Published Google Gemini Paid Tier list prices; account-specific discounts, free-tier quotas, or enterprise agreements are not inferred from this document."
                    .to_owned(),
            }],
            recovery: None,
            reason: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_DOC: &str = r#"
# Gemini Developer API pricing

{% callout type="warning" %}
  Starting January 12, 2027, cache writes on all Gemini 4 models cost 1.25x your service tier's base input rate.
{% /callout %}

## Gemini 4 Carbon  {% id="gemini-4-carbon" %}
  *[`gemini-4-carbon`](/docs/models/gemini-4-carbon)*
{% hr /%}
{% tabs %}
  {% tab title="Standard" %}
  {% table %}
  * Feature
  * Free Tier
  * Paid Tier, per 1M tokens in USD

  ---

  * Input price
  * Not available
  * $4.00

  ---

  * Output price (including thinking tokens)
  * Not available
  * $20.00

  ---

  * Context caching price
  * Not available
  * $0.20
  Implicit caching only.
  {% /table %}
  {% /tab %}
  {% tab title="Batch" %}
  {% table %}
  * Feature
  * Free Tier
  * Paid Tier, per 1M tokens in USD

  ---

  * Input price
  * Not available
  * $2.00

  ---

  * Output price (including thinking tokens)
  * Not available
  * $10.00
  {% /table %}
  {% /tab %}
{% /tabs %}

## Gemini 3.8 Flash  {% id="gemini-3.8-flash" %}
  *[`gemini-3.8-flash`](/docs/models/gemini-3.8-flash)*
{% hr /%}
{% tabs %}
  {% tab title="Standard" %}
  {% table %}
  * Feature
  * Free Tier
  * Paid Tier, per 1M tokens in USD

  ---

  * Input price
  * Free of charge
  * $0.75 through December 31, 2026.
  $1.50 starting January 1, 2027.

  ---

  * Output price (including thinking tokens)
  * Free of charge
  * $3.75 through December 31, 2026.
  $7.50 starting January 1, 2027.

  ---

  * Context caching price
  * Free of charge
  * $0.075 through December 31, 2026.
  $0.15 starting January 1, 2027.
  $0.50 / 1,000,000 tokens per hour (storage price) through December 31, 2026.
  {% /table %}
  {% /tab %}
{% /tabs %}

## Gemini 3.1 Pro Preview  {% id="gemini-3.1-pro-preview" %}
  *[`gemini-3.1-pro-preview`](/docs/models/gemini-3.1-pro-preview) and
    [`gemini-3.1-pro-preview-customtools`](/docs/models/gemini-3.1-pro-preview#custom)*
{% hr /%}
{% tabs %}
  {% tab title="Standard" %}
  {% table %}
  * Feature
  * Free Tier
  * Paid Tier, per 1M tokens in USD

  ---

  * Input price
  * Not available
  * $2.00, prompts <= 200k tokens
  $4.00, prompts > 200k tokens

  ---

  * Output price (including thinking tokens)
  * Not available
  * $12.00, prompts <= 200k tokens
  $18.00, prompts > 200k

  ---

  * Context caching price
  * Not available
  * $0.20, prompts <= 200k tokens
  $0.40, prompts > 200k
  $4.50 / 1,000,000 tokens per hour (storage price)
  {% /table %}
  {% /tab %}
{% /tabs %}

## Gemini 2.5 Flash-Lite  {% id="gemini-2.5-flash-lite" %}
  *[`gemini-2.5-flash-lite`](/docs/models/gemini-2.5-flash-lite)*
{% hr /%}
{% tabs %}
  {% tab title="Standard" %}
  {% table %}
  * Feature
  * Free Tier
  * Paid Tier, per 1M tokens in USD

  ---

  * Input price (text, image, video)
  * Free of charge
  * $0.10 (text / image / video)
  $0.30 (audio)

  ---

  * Output price (including thinking tokens)
  * Free of charge
  * $0.40

  ---

  * Context caching price
  * Not available
  * $0.01 (text / image / video)
  $0.03 (audio)
  {% /table %}
  {% /tab %}
{% /tabs %}

## Gemini 3.5 Live Translate  {% id="gemini-3.5-live-translate-preview" %}
  *[`gemini-3.5-live-translate-preview`](/docs/models/gemini-3.5-live-translate-preview)*
{% hr /%}
{% tabs %}
  {% tab title="Standard" %}
  {% table %}
  * Feature
  * Free Tier
  * Paid Tier, per 1M tokens in USD

  ---

  * Input price
  * Free of charge
  * $3.50 or $0.0053/min (audio)

  ---

  * Output price (including thinking tokens)
  * Free of charge
  * $21.00 or $0.0315/min (audio)
  {% /table %}
  {% /tab %}
{% /tabs %}
"#;

    #[test]
    fn parses_date_windows_context_tiers_modalities_and_rejects_audio_only() {
        let dec15 = CivilDate {
            year: 2026,
            month: 12,
            day: 15,
        };
        let quote = ADAPTER
            .parse_for_date(&Value::String(SAMPLE_DOC.to_owned()), dec15)
            .expect("should parse valid Google pricing markdown");
        assert_eq!(quote.basis, "official_list");
        assert_eq!(quote.source, OFFICIAL_PRICE_SOURCE);
        assert!(quote.discounts.iter().any(|d| d.kind == "upcoming_schedule_change"));

        // 1. Simple model + Batch conditioned rate preserved separately
        let carbon = quote.prices.iter().find(|p| p.model == "gemini-4-carbon").unwrap();
        let std_in = carbon
            .rates
            .iter()
            .find(|r| r.condition.is_none() && r.meter == "input_tokens")
            .unwrap();
        assert_eq!(std_in.amount, "4.00");
        assert_eq!(std_in.unit, "token");
        assert_eq!(std_in.per_units, 1_000_000);
        assert!(
            carbon
                .rates
                .iter()
                .any(|r| r.condition == Some("batch") && r.meter == "input_tokens" && r.amount == "2.00")
        );

        // 2. Date-windowed Gemini 3.8 Flash on Dec 15, 2026 -> $0.75 / $3.75 / $0.075
        let flash38 = quote.prices.iter().find(|p| p.model == "gemini-3.8-flash").unwrap();
        assert_eq!(
            flash38
                .rates
                .iter()
                .find(|r| r.condition.is_none() && r.meter == "input_tokens")
                .unwrap()
                .amount,
            "0.75"
        );
        assert_eq!(
            flash38.source_rules.as_ref().unwrap()["effective_until_inclusive"],
            "2026-12-31"
        );
        assert_eq!(
            flash38.source_rules.as_ref().unwrap()["upcoming_effective_from"],
            "2027-01-01"
        );

        // Same document on Jan 1, 2027 -> automatically selects $1.50 / $7.50 / $0.15!
        let jan1 = CivilDate {
            year: 2027,
            month: 1,
            day: 1,
        };
        let quote_2027 = ADAPTER
            .parse_for_date(&Value::String(SAMPLE_DOC.to_owned()), jan1)
            .unwrap();
        let flash38_2027 = quote_2027
            .prices
            .iter()
            .find(|p| p.model == "gemini-3.8-flash")
            .unwrap();
        assert_eq!(
            flash38_2027
                .rates
                .iter()
                .find(|r| r.condition.is_none() && r.meter == "input_tokens")
                .unwrap()
                .amount,
            "1.50"
        );

        // 3. Context-length tiered Gemini 3.1 Pro Preview (<= 200k base + > 200k tier!)
        let pro31 = quote
            .prices
            .iter()
            .find(|p| p.model == "gemini-3.1-pro-preview")
            .unwrap();
        assert_eq!(
            pro31
                .rates
                .iter()
                .find(|r| r.condition.is_none() && r.meter == "input_tokens")
                .unwrap()
                .amount,
            "2.00"
        );
        let tiers = pro31.source_rules.as_ref().unwrap()["context_tiers"]
            .as_array()
            .unwrap();
        assert_eq!(tiers.len(), 1);
        assert_eq!(tiers[0]["minimum_input_tokens"], "200001");
        assert_eq!(tiers[0]["prompt_per_1m_usd"], "4.00");
        assert_eq!(tiers[0]["completion_per_1m_usd"], "18.00");
        assert_eq!(tiers[0]["cached_prompt_per_1m_usd"], "0.40");

        // 4. Modality split preserves text rate ($0.10) & flags separate audio rate ($0.30)
        let lite25 = quote
            .prices
            .iter()
            .find(|p| p.model == "gemini-2.5-flash-lite")
            .unwrap();
        assert_eq!(
            lite25
                .rates
                .iter()
                .find(|r| r.condition.is_none() && r.meter == "input_tokens")
                .unwrap()
                .amount,
            "0.10"
        );
        assert!(lite25.unsupported_dimensions.iter().any(|u| u == "audio_input_separate_rate"));

        // 5. Audio-only live translate model MUST NOT be emitted as text token pricing!
        assert!(
            !quote
                .prices
                .iter()
                .any(|p| p.model == "gemini-3.5-live-translate-preview")
        );
    }

    #[test]
    fn fails_closed_on_schema_drift() {
        let bad = ADAPTER.pricing(&Value::String("<html>changed</html>".to_owned()));
        assert_eq!(bad.status, "unavailable");
        assert_eq!(bad.reason, Some("official_price_schema_changed"));
    }
}
