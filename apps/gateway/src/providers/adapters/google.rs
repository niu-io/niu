use super::{ProviderAdapter, types::*};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{SystemTime, UNIX_EPOCH};

/// Official Google AI Studio (Gemini API) pricing reader.
///
/// Parses the official machine-readable pricing documentation at
/// `https://aistudio.google.com/docs/pricing.md` (supporting both the live HTML
/// `<table>` blocks and Markdown pipe tables), preserving EVERY published
/// billing dimension without flattening across service tiers, modalities,
/// context thresholds, effective dates, or non-token meters:
/// - Service tiers: Paid Standard (`paid_standard`), Batch (`paid_batch`),
///   Flex (`paid_flex`), Priority (`paid_priority`), and invite-only
///   Contributor (`paid_contributor`). Free Tier is recorded strictly as
///   evidence and is NEVER converted into a `$0` paid commercial rate.
/// - Input modalities: text (`input_tokens`), separate image/video
///   (`image_input_tokens`, `video_input_tokens`) when priced separately from
///   text, and audio (`audio_input_tokens`).
/// - Output modalities: text/thinking (`output_tokens`), audio
///   (`audio_output_tokens`), image (`image_output_tokens` / per-image), and
///   video (`video_output_tokens`).
/// - Context caching reads (`cached_input_tokens`, `cached_audio_input_tokens`)
///   and cache storage (`cache_storage_token_hours`).
/// - Long-context thresholds (`<= 200k` vs `> 200k` tokens).
/// - Date-scheduled rate transitions (`through <Date>` / `starting <Date>`),
///   resolving the active rate for the reference date and surfacing
///   `next_rate_change_at` so expired rates are never reused silently.
/// - Non-token and non-text models/dimensions (embeddings, TTS, image/music
///   per-image/per-song, live audio/video, transcription, zero-output
///   classifiers, and Search/Maps grounding) are preserved explicitly and never
///   misclassified as standard text-generation token rates.
///
/// Fails closed (`unavailable`) when the official document structure changes or
/// yields zero verified USD paid-tier entries.
pub struct GoogleAiStudio;
pub static ADAPTER: GoogleAiStudio = GoogleAiStudio;

pub const GOOGLE_PRICING_SOURCE: &str = "https://aistudio.google.com/docs/pricing.md";

impl ProviderAdapter for GoogleAiStudio {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: "google",
            name: "Google AI Studio",
            protocol: "gemini",
            api_base: "https://generativelanguage.googleapis.com/v1beta",
            website: "https://aistudio.google.com/apikey",
            price_support: PriceSupport::OfficialMarkdown,
            price_source: GOOGLE_PRICING_SOURCE,
            adapter_version: ADAPTER_VERSION,
            capabilities: &[
                "official_endpoint",
                "model_catalog_discovery",
                "official_markdown_prices",
                "multimodal_audio_meters",
                "context_tier_meters",
                "fail_closed_schema",
            ],
            price_currency: Some("USD"),
        }
    }

    fn pricing(&self, document: &Value) -> Pricing {
        self.parse_at_date(document, current_utc_ymd())
            .unwrap_or_else(|| {
                Pricing::unavailable_with_recovery(
                    GOOGLE_PRICING_SOURCE,
                    "official_price_schema_changed",
                    recovery::REVIEW_SOURCE_CONTRACT,
                )
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Ymd {
    year: i32,
    month: u8,
    day: u8,
}

impl Ymd {
    fn to_iso_date(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    fn to_iso_midnight_utc(self) -> String {
        format!(
            "{:04}-{:02}-{:02}T00:00:00Z",
            self.year, self.month, self.day
        )
    }
}

fn current_utc_ymd() -> Ymd {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // Howard Hinnant civil-from-days algorithm (UTC).
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = (y + i64::from(m <= 2)) as i32;
    Ymd {
        year,
        month: m as u8,
        day: d as u8,
    }
}

fn parse_english_date(text: &str) -> Option<Ymd> {
    let months = [
        ("january", 1u8),
        ("february", 2),
        ("march", 3),
        ("april", 4),
        ("may", 5),
        ("june", 6),
        ("july", 7),
        ("august", 8),
        ("september", 9),
        ("october", 10),
        ("november", 11),
        ("december", 12),
    ];
    let lower = text.to_ascii_lowercase();
    for (name, month) in months {
        if let Some(pos) = lower.find(name) {
            let tail = lower[pos + name.len()..].trim();
            let mut parts = tail
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty());
            let day: u8 = parts.next()?.parse().ok()?;
            let year: i32 = parts.next()?.parse().ok()?;
            if (1..=31).contains(&day) && (2020..=2100).contains(&year) {
                return Some(Ymd { year, month, day });
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
struct ScheduledRateEvidence {
    tier: &'static str,
    meter: &'static str,
    amount: String,
    through_date: Option<String>,
    starting_date: Option<String>,
    raw_clause: String,
}

#[derive(Default)]
struct SectionAccumulator {
    heading: String,
    anchor: Option<String>,
    declared_model_ids: Vec<String>,
    rates: Vec<Rate>,
    seen: BTreeSet<(Option<&'static str>, &'static str, &'static str, u64)>,
    unsupported: BTreeSet<String>,
    free_tier_noted: bool,
    implicit_caching_only: bool,
    image_video_shares_text_rate: Option<bool>,
    audio_shares_text_rate: bool,
    explicit_zero_output: bool,
    tiers_observed: BTreeSet<String>,
    raw_rows_by_tier: BTreeMap<String, Vec<Value>>,
    free_tier_rows: Vec<Value>,
    non_token_rates: Vec<Value>,
    scheduled_rates: Vec<ScheduledRateEvidence>,
    next_rate_change_at: Option<Ymd>,
    paid_table_unit_kinds: BTreeSet<String>,
}

impl SectionAccumulator {
    fn push_rate_with_unit(
        &mut self,
        condition: Option<&'static str>,
        meter: &'static str,
        amount: String,
        per_units: u64,
        unit: &'static str,
    ) {
        if self.seen.insert((condition, meter, unit, per_units)) {
            self.rates.push(Rate {
                condition,
                meter,
                amount,
                currency: "USD",
                per_units,
                unit,
            });
        }
    }

    fn push_token_rate(
        &mut self,
        condition: Option<&'static str>,
        meter: &'static str,
        amount: String,
    ) {
        let unit = if meter == "cache_storage_token_hours" {
            "token_hour"
        } else {
            "token"
        };
        self.push_rate_with_unit(condition, meter, amount, 1_000_000, unit);
    }

    fn record_future_change(&mut self, date: Ymd) {
        self.next_rate_change_at = Some(match self.next_rate_change_at {
            Some(existing) => existing.min(date),
            None => date,
        });
    }
}

fn strip_heading_anchor(title: &str) -> (String, Option<String>) {
    let trimmed = title.trim();
    if let Some(open) = trimmed.rfind("{#")
        && let Some(close_rel) = trimmed[open..].find('}')
    {
        let anchor = trimmed[open + 2..open + close_rel].trim().to_owned();
        let clean = trimmed[..open].trim().to_owned();
        return (clean, (!anchor.is_empty()).then_some(anchor));
    }
    (trimmed.to_owned(), None)
}

fn is_non_model_heading(clean_title: &str) -> bool {
    let lower = clean_title.to_ascii_lowercase();
    lower.starts_with("pricing for ")
        || lower == "notes"
        || lower == "overview"
        || lower.starts_with("gemini developer api pricing")
        || lower.starts_with("gemini api pricing")
        || lower.contains("billing")
        || lower.contains("faq")
}

fn is_valid_google_model_id(candidate: &str) -> bool {
    if candidate.is_empty() || candidate.len() > 100 {
        return false;
    }
    if !candidate
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
    {
        return false;
    }
    candidate.starts_with("gemini-")
        || candidate.starts_with("gemma-")
        || candidate.starts_with("lyria-")
        || candidate.starts_with("genie-")
        || candidate.starts_with("imagen-")
        || candidate.starts_with("veo-")
        || candidate.starts_with("text-embedding-")
        || candidate.starts_with("embedding-")
}

fn extract_backtick_model_ids(line: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut parts = line.split('`');
    let _ = parts.next();
    while let Some(code) = parts.next() {
        let _ = parts.next();
        let candidate = code
            .trim()
            .trim_start_matches("models/")
            .to_ascii_lowercase();
        if is_valid_google_model_id(&candidate) && !ids.contains(&candidate) {
            ids.push(candidate);
        }
    }
    ids
}

/// Extract fallback model ID from a heading when no explicit declaration line exists.
/// Strips `{#anchor}` cleanly. Headings with `preview` / `experimental` / `deprecated`
/// require an explicit backtick model ID so Preview sections NEVER synthesize a GA ID.
fn extract_heading_fallback_id(clean_title: &str) -> (String, bool) {
    let explicit = extract_backtick_model_ids(clean_title);
    if let Some(first) = explicit.first() {
        return (first.clone(), false);
    }
    let lower = clean_title.to_ascii_lowercase();
    let has_non_ga_qualifier = lower.contains("preview")
        || lower.contains("experimental")
        || lower.contains("deprecated")
        || lower.contains("(exp)");
    if has_non_ga_qualifier {
        return (String::new(), true);
    }
    if !lower.starts_with("gemini ") && !lower.starts_with("gemini-") {
        return (String::new(), true);
    }
    let core = lower.split('(').next().unwrap_or(&lower).trim();
    let slug: String = core
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let collapsed = slug
        .split('-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if collapsed.starts_with("gemini-")
        && collapsed.len() <= 80
        && collapsed.chars().any(|c| c.is_ascii_digit())
    {
        (collapsed, false)
    } else {
        (String::new(), true)
    }
}

/// Extract declared model IDs ONLY from the model declaration block immediately
/// following a `##` heading (italic `/docs/models/...` links or `Model code: \`...\``),
/// stopping before any `>` caution/note callout or `<table>`.
/// This ensures deprecation notes (e.g. mentioning a replacement model) never
/// contaminate this section's declared IDs.
fn extract_section_declared_ids(preamble: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let mut in_italic_decl = false;
    for raw_line in preamble.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            if in_italic_decl {
                break;
            }
            continue;
        }
        if line.starts_with('>') || line.starts_with("<table") || line.starts_with('|') {
            break;
        }
        let lower = line.to_ascii_lowercase();
        let is_model_link_decl = (line.starts_with("*[`") || in_italic_decl)
            && (line.contains("/docs/models/") || line.contains("`"));
        let is_model_code_line = lower.starts_with("model code:") || lower.starts_with("model id:");
        if is_model_link_decl || is_model_code_line {
            for id in extract_backtick_model_ids(line) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            if line.starts_with("*[`") && !line.ends_with('*') {
                in_italic_decl = true;
            } else if (in_italic_decl && line.ends_with('*'))
                || (!in_italic_decl && !ids.is_empty())
            {
                break;
            }
        } else if !ids.is_empty() {
            break;
        }
    }
    ids
}

fn detect_tier_label_line(line: &str) -> Option<&'static str> {
    let trimmed = line.trim().trim_start_matches('#').trim();
    let (clean, _) = strip_heading_anchor(trimmed);
    let lower = clean.to_ascii_lowercase();
    match lower.as_str() {
        "standard" | "standard tier" | "paid standard" => Some("paid_standard"),
        "batch" | "batch api" | "batch tier" => Some("paid_batch"),
        "flex" | "flex tier" => Some("paid_flex"),
        "priority" | "priority tier" => Some("paid_priority"),
        "contributor" | "contributor tier" => Some("paid_contributor"),
        _ => None,
    }
}

/// Inspect lines immediately preceding a `<table>` (skipping blank lines and
/// blockquote callouts such as Contributor's `> **Note:**`) to determine the
/// exact service tier label.
fn detect_tier_before_table(between_text: &str, is_first_table: bool) -> &'static str {
    for raw_line in between_text.lines().rev() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('>') || line.starts_with('*') {
            continue;
        }
        if let Some(tier) = detect_tier_label_line(line) {
            return tier;
        }
        // Only scan back across callouts; stop at normal prose sentences.
        if line.len() > 40 {
            break;
        }
    }
    if is_first_table {
        "paid_standard"
    } else {
        "paid_unknown_tier"
    }
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&nbsp;", " ")
        .replace("&#39;", "'")
        .replace("&quot;", "\"")
}

/// Strip ONLY known HTML tags while strictly preserving literal `<` / `>` comparisons
/// such as `prompts <= 200k tokens` and `prompts > 200k`!
fn clean_html_cell_text(raw_html: &str) -> String {
    let normalized = raw_html
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("<br>", "\n")
        .replace("<BR/>", "\n")
        .replace("<BR />", "\n")
        .replace("<BR>", "\n")
        .replace("\\\\", "\n");
    let mut out = String::with_capacity(normalized.len());
    let bytes = normalized.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<'
            && let Some(tag_end) = match_known_html_tag(&normalized[i..])
        {
            if normalized[i..i + tag_end]
                .to_ascii_lowercase()
                .starts_with("</p")
                || normalized[i..i + tag_end]
                    .to_ascii_lowercase()
                    .starts_with("</div")
                || normalized[i..i + tag_end]
                    .to_ascii_lowercase()
                    .starts_with("</li")
            {
                out.push('\n');
            }
            i += tag_end;
            continue;
        }
        let Some(ch) = normalized[i..].chars().next() else {
            break;
        };
        out.push(ch);
        i += ch.len_utf8();
    }
    decode_html_entities(&out)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn match_known_html_tag(slice: &str) -> Option<usize> {
    if !slice.starts_with('<') {
        return None;
    }
    let rest = &slice[1..];
    let after_slash = rest.strip_prefix('/').unwrap_or(rest);
    let name_len = after_slash
        .bytes()
        .take_while(|b| b.is_ascii_alphabetic())
        .count();
    if name_len == 0 {
        return None;
    }
    let name = after_slash[..name_len].to_ascii_lowercase();
    let is_known = matches!(
        name.as_str(),
        "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "th"
            | "td"
            | "p"
            | "div"
            | "span"
            | "a"
            | "em"
            | "i"
            | "b"
            | "strong"
            | "sup"
            | "sub"
            | "code"
            | "br"
            | "ul"
            | "ol"
            | "li"
    );
    if !is_known {
        return None;
    }
    let after_name = &after_slash[name_len..];
    if let Some(first_after) = after_name.as_bytes().first()
        && !matches!(first_after, b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r')
    {
        return None;
    }
    let close = slice.find('>')?;
    Some(close + 1)
}

#[derive(Debug)]
struct ParsedTable {
    tier: &'static str,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

fn find_tag_open_ci(haystack: &str, tag: &str) -> Option<(usize, usize)> {
    let lower = haystack.to_ascii_lowercase();
    let needle = format!("<{tag}");
    let mut offset = 0;
    while let Some(rel) = lower[offset..].find(&needle) {
        let start = offset + rel;
        let after = start + needle.len();
        let valid_boundary = lower
            .as_bytes()
            .get(after)
            .is_some_and(|b| matches!(b, b'>' | b' ' | b'\t' | b'\n' | b'\r' | b'/'));
        if valid_boundary && let Some(gt_rel) = lower[after..].find('>') {
            return Some((start, after + gt_rel + 1));
        }
        offset = after;
    }
    None
}

fn find_tag_close_ci(haystack: &str, tag: &str) -> Option<(usize, usize)> {
    let lower = haystack.to_ascii_lowercase();
    let needle = format!("</{tag}>");
    let pos = lower.find(&needle)?;
    Some((pos, pos + needle.len()))
}

fn extract_html_cells(tr_html: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cursor = 0;
    while cursor < tr_html.len() {
        let slice = &tr_html[cursor..];
        let next_th = find_tag_open_ci(slice, "th").map(|(s, e)| ("th", s, e));
        let next_td = find_tag_open_ci(slice, "td").map(|(s, e)| ("td", s, e));
        let chosen = match (next_th, next_td) {
            (Some(a), Some(b)) => {
                if a.1 <= b.1 {
                    Some(a)
                } else {
                    Some(b)
                }
            }
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some((tag, _open_start, open_end)) = chosen else {
            break;
        };
        let inner_start = cursor + open_end;
        let Some((close_start, close_end)) = find_tag_close_ci(&tr_html[inner_start..], tag) else {
            break;
        };
        let cell_html = &tr_html[inner_start..inner_start + close_start];
        cells.push(clean_html_cell_text(cell_html));
        cursor = inner_start + close_end;
    }
    cells
}

fn extract_html_rows(block_html: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut cursor = 0;
    while let Some((_open_s, open_e)) = find_tag_open_ci(&block_html[cursor..], "tr") {
        let inner_start = cursor + open_e;
        let Some((close_s, close_e)) = find_tag_close_ci(&block_html[inner_start..], "tr") else {
            break;
        };
        let tr_inner = &block_html[inner_start..inner_start + close_s];
        let cells = extract_html_cells(tr_inner);
        if !cells.is_empty() {
            rows.push(cells);
        }
        cursor = inner_start + close_e;
    }
    rows
}

fn extract_html_tables_in_section(section_body: &str) -> Vec<ParsedTable> {
    let mut tables = Vec::new();
    let mut cursor = 0;
    let mut prev_table_end = 0;
    while let Some((open_s, open_e)) = find_tag_open_ci(&section_body[cursor..], "table") {
        let abs_open_s = cursor + open_s;
        let abs_open_e = cursor + open_e;
        let Some((close_s, close_e)) = find_tag_close_ci(&section_body[abs_open_e..], "table")
        else {
            break;
        };
        let table_inner = &section_body[abs_open_e..abs_open_e + close_s];
        let between = &section_body[prev_table_end..abs_open_s];
        let tier = detect_tier_before_table(between, tables.is_empty());

        let (headers, rows) = if let Some((_ts, te)) = find_tag_open_ci(table_inner, "thead")
            && let Some((cs, _ce)) = find_tag_close_ci(&table_inner[te..], "thead")
        {
            let thead_rows = extract_html_rows(&table_inner[te..te + cs]);
            let headers = thead_rows.into_iter().next().unwrap_or_default();
            let body_rows = if let Some((_bs, be)) = find_tag_open_ci(table_inner, "tbody")
                && let Some((bcs, _bce)) = find_tag_close_ci(&table_inner[be..], "tbody")
            {
                extract_html_rows(&table_inner[be..be + bcs])
            } else {
                vec![]
            };
            (headers, body_rows)
        } else {
            let mut all_rows = extract_html_rows(table_inner);
            if all_rows.is_empty() {
                (vec![], vec![])
            } else {
                let headers = all_rows.remove(0);
                (headers, all_rows)
            }
        };

        if !headers.is_empty() && !rows.is_empty() {
            tables.push(ParsedTable {
                tier,
                headers,
                rows,
            });
        }
        prev_table_end = abs_open_e + close_e;
        cursor = prev_table_end;
    }
    tables
}

fn split_md_row(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(clean_html_cell_text)
        .collect()
}

fn is_md_separator(cells: &[String]) -> bool {
    !cells.is_empty()
        && cells.iter().all(|cell| {
            let trimmed = cell.trim();
            !trimmed.is_empty() && trimmed.chars().all(|c| matches!(c, '-' | ':' | ' '))
        })
}

fn extract_markdown_pipe_tables_in_section(section_body: &str) -> Vec<ParsedTable> {
    let mut tables = Vec::new();
    let mut current_tier: &'static str = "paid_standard";
    let mut current_headers: Option<Vec<String>> = None;
    let mut current_rows: Vec<Vec<String>> = Vec::new();

    for raw_line in section_body.lines() {
        let line = raw_line.trim();
        if !line.starts_with('|') {
            if let Some(headers) = current_headers.take()
                && !current_rows.is_empty()
            {
                tables.push(ParsedTable {
                    tier: current_tier,
                    headers,
                    rows: std::mem::take(&mut current_rows),
                });
            }
            if let Some(tier) = detect_tier_label_line(line) {
                current_tier = tier;
            }
            continue;
        }
        let cells = split_md_row(line);
        if cells.len() < 2 || is_md_separator(&cells) {
            continue;
        }
        if current_headers.is_none() {
            current_headers = Some(cells);
        } else {
            current_rows.push(cells);
        }
    }
    if let Some(headers) = current_headers.take()
        && !current_rows.is_empty()
    {
        tables.push(ParsedTable {
            tier: current_tier,
            headers,
            rows: current_rows,
        });
    }
    tables
}

fn extract_usd_amount(segment: &str) -> Option<String> {
    let idx = segment.find('$')?;
    let rest = &segment[idx + 1..];
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let cleaned = token.trim_end_matches('.');
    decimal(&Value::String(cleaned.to_owned()))
}

/// Remove parenthetical or `or $.../min` non-token equivalents from a clause,
/// returning `(primary_token_clause, extracted_non_token_notes)`.
fn strip_non_token_equivalents(clause: &str) -> (String, Vec<String>) {
    let mut notes = Vec::new();
    let lower = clause.to_ascii_lowercase();
    // Whole clause is an "Equivalent to $..." or "$X per image/song/10s/second/frame" note.
    if lower.starts_with("equivalent to")
        || lower.contains("per 0.5k image")
        || lower.contains("per 1k image")
        || lower.contains("per 2k image")
        || lower.contains("per 4k image")
        || lower.contains("per 8k image")
        || lower.contains("per 1k/2k image")
        || lower.contains("per 1k resolution image")
        || lower.contains("per 10s audio")
    {
        notes.push(clause.trim().to_owned());
        return (String::new(), notes);
    }

    // Remove inline `or $0.005/min*` before modality parentheses.
    let mut cleaned = clause.to_owned();
    if let Some(or_pos) = cleaned.to_ascii_lowercase().find(" or $") {
        let tail = &cleaned[or_pos..];
        let end_rel = tail.find('(').unwrap_or(tail.len());
        let removed = tail[..end_rel].trim().to_owned();
        if !removed.is_empty() {
            notes.push(removed);
        }
        cleaned = format!("{}{}", cleaned[..or_pos].trim_end(), &tail[end_rel..]);
    }

    // Remove inline `, equivalent to $0.0011 per image*` trailing phrase.
    if let Some(eq_pos) = cleaned.to_ascii_lowercase().find("equivalent to") {
        notes.push(cleaned[eq_pos..].trim().to_owned());
        cleaned = cleaned[..eq_pos]
            .trim()
            .trim_end_matches(',')
            .trim()
            .to_owned();
    }

    // Remove parenthetical `($0.00012 per image)` / `($0.00016 per second)` / `($0.00079 per frame)`.
    while let Some(lp) = cleaned.find("($") {
        if let Some(rp_rel) = cleaned[lp..].find(')') {
            let inside = cleaned[lp..=lp + rp_rel].to_owned();
            notes.push(inside);
            cleaned = format!(
                "{} {}",
                cleaned[..lp].trim_end(),
                cleaned[lp + rp_rel + 1..].trim_start()
            )
            .trim()
            .to_owned();
        } else {
            break;
        }
    }

    (cleaned, notes)
}

fn condition_for_tier(
    tier_prefix: &'static str,
    is_over_200k: bool,
    is_le_200k: bool,
) -> Option<&'static str> {
    match (tier_prefix, is_over_200k, is_le_200k) {
        ("paid_standard", true, _) => Some("paid_standard_over_200k"),
        ("paid_standard", false, true) => Some("paid_standard_le_200k"),
        ("paid_standard", false, false) => Some("paid_standard"),
        ("paid_batch", true, _) => Some("paid_batch_over_200k"),
        ("paid_batch", false, true) => Some("paid_batch_le_200k"),
        ("paid_batch", false, false) => Some("paid_batch"),
        ("paid_flex", true, _) => Some("paid_flex_over_200k"),
        ("paid_flex", false, true) => Some("paid_flex_le_200k"),
        ("paid_flex", false, false) => Some("paid_flex"),
        ("paid_priority", true, _) => Some("paid_priority_over_200k"),
        ("paid_priority", false, true) => Some("paid_priority_le_200k"),
        ("paid_priority", false, false) => Some("paid_priority"),
        ("paid_contributor", true, _) => Some("paid_contributor_over_200k"),
        ("paid_contributor", false, true) => Some("paid_contributor_le_200k"),
        ("paid_contributor", false, false) => Some("paid_contributor"),
        _ => None,
    }
}

/// Split a cell text into independent pricing clauses (each beginning with a `$` rate
/// unless it is a non-token equivalence line). Handles multi-line cells, inline
/// `$0.10 (text/image/video), $0.30 (audio)`, and date-scheduled sentences like
/// `$0.75 through December 31, 2026. $1.50 starting January 1, 2027.`
fn split_cell_clauses(cell: &str) -> Vec<String> {
    let mut clauses = Vec::new();
    for raw_line in cell.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // First strip inline non-token equivalents (`or $0.005/min`, `($0.00012 per image)`)
        // BEFORE counting `$` signs, so `$3.00 or $0.005/min (audio)` stays ONE clause!
        let (pre_cleaned, _) = strip_non_token_equivalents(line);
        if pre_cleaned.is_empty() {
            clauses.push(line.to_owned());
            continue;
        }
        let dollar_positions: Vec<usize> = pre_cleaned.match_indices('$').map(|(i, _)| i).collect();
        if dollar_positions.len() > 1 {
            for (idx, &start) in dollar_positions.iter().enumerate() {
                let end = dollar_positions
                    .get(idx + 1)
                    .copied()
                    .unwrap_or(pre_cleaned.len());
                let slice = pre_cleaned[start..end].trim().trim_end_matches(',').trim();
                if !slice.is_empty() {
                    clauses.push(slice.to_owned());
                }
            }
        } else {
            clauses.push(line.to_owned());
        }
    }
    clauses
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TablePaidUnit {
    Per1MTokens,
    PerRequest,
}

fn classify_paid_header(header: &str) -> Option<TablePaidUnit> {
    let lower = header.to_ascii_lowercase();
    if !lower.contains("paid") {
        return None;
    }
    if lower.contains("per request") && lower.contains("usd") {
        return Some(TablePaidUnit::PerRequest);
    }
    if (lower.contains("per 1m tokens") || lower.contains("1,000,000 tokens"))
        && lower.contains("usd")
    {
        return Some(TablePaidUnit::Per1MTokens);
    }
    // Compatibility for simple Markdown pipe tables whose document header establishes USD / 1M tokens.
    if lower == "paid tier" || lower == "paid" {
        return Some(TablePaidUnit::Per1MTokens);
    }
    None
}

fn parse_paid_cell_rates(
    acc: &mut SectionAccumulator,
    row_kind: &str,
    row_label_lower: &str,
    cell: &str,
    tier_prefix: &'static str,
    paid_unit: TablePaidUnit,
    reference_date: Ymd,
) {
    let cell_lower = cell.to_ascii_lowercase();
    let has_dollar = cell.contains('$');
    if cell_lower.contains("implicit caching only") {
        acc.implicit_caching_only = true;
    }
    if !has_dollar && (cell_lower.contains("not available") || cell_lower.contains("not supported"))
    {
        return;
    }
    if cell_lower.contains("not applicable") && cell_lower.contains("0 output") {
        acc.explicit_zero_output = true;
        return;
    }

    // Handle per-request tables (e.g. Lyria music generation: `$0.08 per song`).
    if paid_unit == TablePaidUnit::PerRequest {
        if let Some(amount) = extract_usd_amount(cell) {
            let unit = if cell_lower.contains("per song") {
                "song"
            } else {
                "request"
            };
            acc.non_token_rates.push(json!({
                "tier": tier_prefix,
                "row": row_label_lower,
                "amount": amount,
                "currency": "USD",
                "unit": unit,
                "raw": cell,
            }));
            acc.unsupported.insert(format!("non_token_{unit}_pricing"));
            if let Some(cond) = condition_for_tier(tier_prefix, false, false) {
                acc.push_rate_with_unit(Some(cond), "request_fee", amount, 1, unit);
            }
        }
        return;
    }

    // Handle explicit per-image primary output (e.g. Gemini 2.5 Flash Image: `$0.039 per image*`).
    if row_kind == "output"
        && cell_lower.contains("per image")
        && !cell_lower.contains("(text")
        && !cell_lower.contains("(images)")
    {
        if let Some(amount) = extract_usd_amount(cell) {
            acc.non_token_rates.push(json!({
                "tier": tier_prefix,
                "row": row_label_lower,
                "amount": amount,
                "currency": "USD",
                "unit": "image",
                "raw": cell,
            }));
            acc.unsupported.insert("image_output_per_image".to_owned());
            if let Some(cond) = condition_for_tier(tier_prefix, false, false) {
                acc.push_rate_with_unit(Some(cond), "image_output", amount, 1, "image");
            }
        }
        return;
    }

    let clauses = split_cell_clauses(cell);

    // Group candidate dated vs undated clauses so we never blindly pick an expired
    // `through <date>` rate or overwrite an active rate with a future `starting <date>` rate!
    struct ParsedClause {
        condition: &'static str,
        meters: Vec<&'static str>,
        amount: String,
        through_date: Option<Ymd>,
        starting_date: Option<Ymd>,
    }
    let mut parsed_clauses: Vec<ParsedClause> = Vec::new();

    for raw_clause in clauses {
        let (cleaned, non_token_notes) = strip_non_token_equivalents(&raw_clause);
        for note in non_token_notes {
            acc.non_token_rates.push(json!({
                "tier": tier_prefix,
                "row": row_label_lower,
                "note": note,
            }));
        }
        if cleaned.is_empty() {
            continue;
        }
        let lower = cleaned.to_ascii_lowercase();
        let Some(amount) = extract_usd_amount(&cleaned) else {
            continue;
        };

        let is_over_200k = lower.contains("> 200k")
            || lower.contains(">200k")
            || lower.contains("over 200k")
            || lower.contains("prompts >");
        let is_le_200k = lower.contains("<= 200k")
            || lower.contains("<=200k")
            || lower.contains("≤ 200k")
            || lower.contains("≤200k")
            || lower.contains("up to 200k");
        let Some(condition) = condition_for_tier(tier_prefix, is_over_200k, is_le_200k) else {
            continue;
        };

        let is_storage =
            lower.contains("per hour") || lower.contains("/ hr") || lower.contains("storage");

        // Extract explicit parenthetical modality label if present (e.g. `(text / image / video)`).
        let paren_label: Option<String> = cleaned.find('(').and_then(|lp| {
            cleaned[lp + 1..]
                .find(')')
                .map(|rp| cleaned[lp + 1..lp + 1 + rp].to_ascii_lowercase())
        });

        let mut meters: Vec<&'static str> = Vec::new();
        match row_kind {
            "text_input" => meters.push("input_tokens"),
            "image_input" => {
                acc.image_video_shares_text_rate = Some(false);
                meters.push("image_input_tokens");
            }
            "audio_input" => meters.push("audio_input_tokens"),
            "video_input" => {
                acc.image_video_shares_text_rate = Some(false);
                meters.push("video_input_tokens");
            }
            "input" => {
                if let Some(ref p) = paren_label {
                    let has_text = p.contains("text");
                    let has_image = p.contains("image");
                    let has_video = p.contains("video");
                    let has_audio = p.contains("audio");
                    if has_text {
                        meters.push("input_tokens");
                        if has_image && has_video {
                            acc.image_video_shares_text_rate = Some(true);
                        } else if !has_image && !has_video {
                            acc.image_video_shares_text_rate = Some(false);
                        }
                        if has_audio {
                            acc.audio_shares_text_rate = true;
                            meters.push("audio_input_tokens");
                        }
                    } else {
                        if has_audio {
                            meters.push("audio_input_tokens");
                        }
                        if has_image {
                            acc.image_video_shares_text_rate = Some(false);
                            meters.push("image_input_tokens");
                        }
                        if has_video {
                            acc.image_video_shares_text_rate = Some(false);
                            meters.push("video_input_tokens");
                        }
                    }
                } else {
                    meters.push("input_tokens");
                    if row_label_lower.contains("audio") {
                        acc.audio_shares_text_rate = true;
                        meters.push("audio_input_tokens");
                    }
                    if row_label_lower.contains("image") && row_label_lower.contains("video") {
                        acc.image_video_shares_text_rate = Some(true);
                    }
                }
            }
            "output" => {
                if let Some(ref p) = paren_label {
                    let has_text = p.contains("text") || p.contains("thinking");
                    let has_audio = p.contains("audio") && !p.contains("video");
                    let has_images = p.contains("image");
                    let has_video = p.contains("video");
                    if has_text {
                        meters.push("output_tokens");
                    }
                    if has_audio {
                        meters.push("audio_output_tokens");
                        acc.unsupported.insert("audio_output_tokens".to_owned());
                    }
                    if has_images {
                        meters.push("image_output_tokens");
                        acc.unsupported
                            .insert("image_output_tokens_or_per_image".to_owned());
                    }
                    if has_video {
                        meters.push("video_output_tokens");
                        acc.unsupported.insert("video_output_tokens".to_owned());
                    }
                } else {
                    meters.push("output_tokens");
                }
            }
            "cache" => {
                if is_storage {
                    meters.push("cache_storage_token_hours");
                } else if let Some(ref p) = paren_label {
                    if p.contains("text") {
                        meters.push("cached_input_tokens");
                        if p.contains("audio") {
                            meters.push("cached_audio_input_tokens");
                        }
                    } else if p.contains("audio") {
                        meters.push("cached_audio_input_tokens");
                    } else {
                        meters.push("cached_input_tokens");
                    }
                } else {
                    meters.push("cached_input_tokens");
                }
            }
            "cache_storage" => meters.push("cache_storage_token_hours"),
            _ => {}
        }

        if meters.is_empty() {
            continue;
        }

        let through_date = lower
            .find("through ")
            .and_then(|pos| parse_english_date(&lower[pos + "through ".len()..]));
        let starting_date = lower
            .find("starting ")
            .and_then(|pos| parse_english_date(&lower[pos + "starting ".len()..]));

        for &m in &meters {
            if through_date.is_some() || starting_date.is_some() {
                acc.scheduled_rates.push(ScheduledRateEvidence {
                    tier: condition,
                    meter: m,
                    amount: amount.clone(),
                    through_date: through_date.map(Ymd::to_iso_date),
                    starting_date: starting_date.map(Ymd::to_iso_date),
                    raw_clause: raw_clause.clone(),
                });
                if let Some(sd) = starting_date
                    && sd > reference_date
                {
                    acc.record_future_change(sd);
                }
            }
        }

        parsed_clauses.push(ParsedClause {
            condition,
            meters,
            amount,
            through_date,
            starting_date,
        });
    }

    // Group by `(condition, meter)` so date-scheduled clauses select the EXACT rate active
    // on `reference_date` (never keeping an expired `through_date` rate!).
    type ScheduledRateEntry = (String, Option<Ymd>, Option<Ymd>);
    let mut grouped: BTreeMap<(&'static str, &'static str), Vec<ScheduledRateEntry>> =
        BTreeMap::new();
    for pc in parsed_clauses {
        for m in pc.meters {
            grouped.entry((pc.condition, m)).or_default().push((
                pc.amount.clone(),
                pc.through_date,
                pc.starting_date,
            ));
        }
    }

    for ((cond, meter), entries) in grouped {
        let any_dated = entries
            .iter()
            .any(|(_, through_d, start_d)| through_d.is_some() || start_d.is_some());
        if !any_dated {
            if let Some((amt, _, _)) = entries.into_iter().next() {
                acc.push_token_rate(Some(cond), meter, amt);
            }
            continue;
        }
        // Pick the clause whose date range covers `reference_date`:
        // - `through D`: valid when `reference_date <= D`
        // - `starting D`: valid when `reference_date >= D` (latest `starting D <= reference_date`)
        let mut active_amount: Option<String> = None;
        let mut best_start: Option<Ymd> = None;
        for (amt, through_d, start_d) in entries {
            match (through_d, start_d) {
                (Some(td), None) if reference_date <= td => {
                    if best_start.is_none() {
                        active_amount = Some(amt);
                    }
                }
                (None, Some(sd)) if reference_date >= sd => {
                    if best_start.is_none_or(|prev| sd >= prev) {
                        best_start = Some(sd);
                        active_amount = Some(amt);
                    }
                }
                (Some(td), Some(sd)) if reference_date >= sd && reference_date <= td => {
                    best_start = Some(sd);
                    active_amount = Some(amt);
                }
                _ => {}
            }
        }
        if let Some(amt) = active_amount {
            acc.push_token_rate(Some(cond), meter, amt);
        }
    }
}

fn classify_model_kind(sec: &SectionAccumulator, model_id: &str) -> &'static str {
    let lower_id = model_id.to_ascii_lowercase();
    let lower_heading = sec.heading.to_ascii_lowercase();
    if lower_id.contains("embedding") || lower_heading.contains("embedding") {
        "embedding"
    } else if lower_id.contains("tts") || lower_heading.contains("tts") {
        "tts"
    } else if lower_id.contains("lyria") || sec.paid_table_unit_kinds.contains("per_request") {
        "music_generation"
    } else if lower_id.contains("image") || lower_id.contains("nano-banana") {
        "image_generation"
    } else if lower_id.contains("transcribe") {
        "audio_transcription"
    } else if lower_id.contains("live") || lower_id.contains("native-audio") {
        "live_audio_video"
    } else if lower_id.contains("genie") {
        "video_generation"
    } else if sec.explicit_zero_output || lower_id.contains("decision") {
        "classifier_zero_output"
    } else {
        "generate_text"
    }
}

impl GoogleAiStudio {
    fn parse_at_date(&self, document: &Value, reference_date: Ymd) -> Option<Pricing> {
        let text = document.as_str()?;
        let lower_all = text.to_ascii_lowercase();
        if !lower_all.contains("per 1m tokens")
            && !lower_all.contains("1,000,000 tokens")
            && !lower_all.contains("paid tier")
        {
            return None;
        }

        // Split into level-2 (`## `) sections while keeping the heading line.
        let mut raw_sections: Vec<(String, String)> = Vec::new();
        let mut cur_heading: Option<String> = None;
        let mut cur_lines: Vec<&str> = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("## ") {
                if let Some(h) = cur_heading.take() {
                    raw_sections.push((h, cur_lines.join("\n")));
                    cur_lines.clear();
                }
                cur_heading = Some(trimmed.trim_start_matches('#').trim().to_owned());
            } else if cur_heading.is_some() {
                cur_lines.push(line);
            }
        }
        if let Some(h) = cur_heading.take() {
            raw_sections.push((h, cur_lines.join("\n")));
        }

        let mut merged: BTreeMap<String, SectionAccumulator> = BTreeMap::new();

        for (raw_heading, body) in raw_sections {
            let (clean_title, anchor) = strip_heading_anchor(&raw_heading);
            if is_non_model_heading(&clean_title) {
                continue;
            }

            let html_tables = extract_html_tables_in_section(&body);
            let tables = if !html_tables.is_empty() {
                html_tables
            } else {
                extract_markdown_pipe_tables_in_section(&body)
            };
            if tables.is_empty() {
                continue;
            }

            let preamble_end = body
                .find("<table")
                .or_else(|| body.find("\n|"))
                .unwrap_or(body.len());
            let preamble = &body[..preamble_end];
            let declared_ids = extract_section_declared_ids(preamble);
            let (fallback_id, requires_explicit) = extract_heading_fallback_id(&clean_title);

            let target_model_ids: Vec<String> = if !declared_ids.is_empty() {
                declared_ids.clone()
            } else if !requires_explicit && !fallback_id.is_empty() {
                vec![fallback_id.clone()]
            } else {
                continue;
            };

            let mut per_model_accs: BTreeMap<String, SectionAccumulator> = BTreeMap::new();
            for mid in &target_model_ids {
                per_model_accs.insert(
                    mid.clone(),
                    SectionAccumulator {
                        heading: clean_title.clone(),
                        anchor: anchor.clone(),
                        declared_model_ids: declared_ids.clone(),
                        ..Default::default()
                    },
                );
            }

            let match_specific_model_for_row = |feature: &str, ids: &[String]| -> Option<String> {
                if ids.len() <= 1 {
                    return None;
                }
                let slug: String = feature
                    .to_ascii_lowercase()
                    .chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '.' {
                            c
                        } else {
                            '-'
                        }
                    })
                    .collect::<String>()
                    .split('-')
                    .filter(|p| !p.is_empty())
                    .collect::<Vec<_>>()
                    .join("-");
                let matches: Vec<&String> =
                    ids.iter().filter(|id| slug.contains(id.as_str())).collect();
                if matches.len() == 1 {
                    Some(matches[0].clone())
                } else {
                    None
                }
            };

            for table in tables {
                let paid_col = table
                    .headers
                    .iter()
                    .enumerate()
                    .find_map(|(idx, h)| classify_paid_header(h).map(|unit| (idx, unit)));
                let Some((paid_idx, paid_unit)) = paid_col else {
                    continue;
                };
                let free_idx = table
                    .headers
                    .iter()
                    .position(|h| h.to_ascii_lowercase().contains("free"));

                for acc in per_model_accs.values_mut() {
                    acc.tiers_observed.insert(table.tier.to_owned());
                    acc.paid_table_unit_kinds.insert(match paid_unit {
                        TablePaidUnit::Per1MTokens => "per_1m_tokens".to_owned(),
                        TablePaidUnit::PerRequest => "per_request".to_owned(),
                    });
                }

                for row in table.rows {
                    if row.len() <= paid_idx {
                        continue;
                    }
                    let feature_raw = row[0].trim();
                    let first_lower = feature_raw.to_ascii_lowercase();
                    let paid_cell = row[paid_idx].trim();
                    let free_cell = free_idx.and_then(|fi| row.get(fi)).map(|s| s.trim());

                    if first_lower.contains("used to improve our products") {
                        continue;
                    }

                    let row_target_id = if paid_unit == TablePaidUnit::PerRequest {
                        match_specific_model_for_row(feature_raw, &target_model_ids)
                    } else {
                        None
                    };

                    for (mid, acc) in per_model_accs.iter_mut() {
                        if let Some(ref only_mid) = row_target_id
                            && mid != only_mid
                        {
                            continue;
                        }

                        if let Some(fc) = free_cell
                            && fc.to_ascii_lowercase().contains("free")
                        {
                            acc.free_tier_noted = true;
                            acc.free_tier_rows.push(json!({
                                "tier": table.tier,
                                "feature": feature_raw,
                                "free_tier": fc,
                            }));
                        }

                        acc.raw_rows_by_tier
                            .entry(table.tier.to_owned())
                            .or_default()
                            .push(json!({
                                "feature": feature_raw,
                                "free_tier": free_cell,
                                "paid_tier": paid_cell,
                            }));

                        if paid_unit == TablePaidUnit::PerRequest {
                            parse_paid_cell_rates(
                                acc,
                                "per_request",
                                &first_lower,
                                paid_cell,
                                table.tier,
                                paid_unit,
                                reference_date,
                            );
                        } else if first_lower == "text input price" {
                            parse_paid_cell_rates(
                                acc,
                                "text_input",
                                &first_lower,
                                paid_cell,
                                table.tier,
                                paid_unit,
                                reference_date,
                            );
                        } else if first_lower == "image input price" {
                            parse_paid_cell_rates(
                                acc,
                                "image_input",
                                &first_lower,
                                paid_cell,
                                table.tier,
                                paid_unit,
                                reference_date,
                            );
                        } else if first_lower == "audio input price" {
                            parse_paid_cell_rates(
                                acc,
                                "audio_input",
                                &first_lower,
                                paid_cell,
                                table.tier,
                                paid_unit,
                                reference_date,
                            );
                        } else if first_lower == "video input price" {
                            parse_paid_cell_rates(
                                acc,
                                "video_input",
                                &first_lower,
                                paid_cell,
                                table.tier,
                                paid_unit,
                                reference_date,
                            );
                        } else if first_lower.contains("input price") || first_lower == "input" {
                            parse_paid_cell_rates(
                                acc,
                                "input",
                                &first_lower,
                                paid_cell,
                                table.tier,
                                paid_unit,
                                reference_date,
                            );
                        } else if first_lower.contains("output price") || first_lower == "output" {
                            parse_paid_cell_rates(
                                acc,
                                "output",
                                &first_lower,
                                paid_cell,
                                table.tier,
                                paid_unit,
                                reference_date,
                            );
                        } else if first_lower.contains("context caching")
                            && first_lower.contains("storage")
                        {
                            parse_paid_cell_rates(
                                acc,
                                "cache_storage",
                                &first_lower,
                                paid_cell,
                                table.tier,
                                paid_unit,
                                reference_date,
                            );
                        } else if first_lower.contains("context caching")
                            || first_lower.contains("cache")
                        {
                            parse_paid_cell_rates(
                                acc,
                                "cache",
                                &first_lower,
                                paid_cell,
                                table.tier,
                                paid_unit,
                                reference_date,
                            );
                        } else if first_lower.contains("grounding")
                            || first_lower.contains("google search")
                            || first_lower.contains("google maps")
                        {
                            acc.unsupported
                                .insert("google_search_or_maps_grounding_per_request".to_owned());
                        } else if first_lower.contains("image") && first_lower.contains("output") {
                            acc.unsupported.insert("image_output_per_image".to_owned());
                        } else if first_lower.contains("video") && first_lower.contains("output") {
                            acc.unsupported.insert("video_output_per_second".to_owned());
                        } else if first_lower.contains("tuning") {
                            acc.unsupported.insert("model_tuning".to_owned());
                        }
                    }
                }
            }

            // Skip Free-only models (zero paid rates across all tiers, e.g. Gemma 4):
            // Free tier MUST NEVER be converted into paid commercial pricing.
            for (model_id, acc) in per_model_accs {
                if acc.rates.is_empty() {
                    continue;
                }
                let entry = merged
                    .entry(model_id.clone())
                    .or_insert_with(|| SectionAccumulator {
                        heading: acc.heading.clone(),
                        anchor: acc.anchor.clone(),
                        declared_model_ids: acc.declared_model_ids.clone(),
                        ..Default::default()
                    });
                entry.free_tier_noted |= acc.free_tier_noted;
                entry.implicit_caching_only |= acc.implicit_caching_only;
                entry.audio_shares_text_rate |= acc.audio_shares_text_rate;
                entry.explicit_zero_output |= acc.explicit_zero_output;
                if let Some(shares) = acc.image_video_shares_text_rate {
                    entry.image_video_shares_text_rate =
                        Some(match entry.image_video_shares_text_rate {
                            Some(existing) => existing && shares,
                            None => shares,
                        });
                }
                for t in &acc.tiers_observed {
                    entry.tiers_observed.insert(t.clone());
                }
                for u in &acc.unsupported {
                    entry.unsupported.insert(u.clone());
                }
                for k in &acc.paid_table_unit_kinds {
                    entry.paid_table_unit_kinds.insert(k.clone());
                }
                for (tier_k, rows) in &acc.raw_rows_by_tier {
                    entry
                        .raw_rows_by_tier
                        .entry(tier_k.clone())
                        .or_default()
                        .extend(rows.iter().cloned());
                }
                entry
                    .free_tier_rows
                    .extend(acc.free_tier_rows.iter().cloned());
                entry
                    .non_token_rates
                    .extend(acc.non_token_rates.iter().cloned());
                entry
                    .scheduled_rates
                    .extend(acc.scheduled_rates.iter().cloned());
                if let Some(d) = acc.next_rate_change_at {
                    entry.record_future_change(d);
                }
                for rate in &acc.rates {
                    entry.push_rate_with_unit(
                        rate.condition,
                        rate.meter,
                        rate.amount.clone(),
                        rate.per_units,
                        rate.unit,
                    );
                }
            }
        }

        let prices: Vec<ModelPrice> = merged
            .into_iter()
            .filter_map(|(model_id, sec)| {
                if sec.rates.is_empty() {
                    return None;
                }
                let model_kind = classify_model_kind(&sec, &model_id);
                let has_audio = sec.rates.iter().any(|r| {
                    matches!(
                        r.meter,
                        "audio_input_tokens" | "cached_audio_input_tokens" | "audio_output_tokens"
                    )
                });
                let has_tiers = sec.rates.iter().any(|r| {
                    r.condition
                        .is_some_and(|c| c.contains("over_200k") || c.contains("le_200k"))
                });
                let scheduled_json: Vec<Value> = sec
                    .scheduled_rates
                    .iter()
                    .map(|sr| {
                        json!({
                            "tier": sr.tier,
                            "meter": sr.meter,
                            "amount": sr.amount,
                            "through_date": sr.through_date,
                            "starting_date": sr.starting_date,
                            "raw_clause": sr.raw_clause,
                        })
                    })
                    .collect();
                let explicit_ids: Vec<String> = if sec.declared_model_ids.is_empty() {
                    vec![model_id.clone()]
                } else {
                    sec.declared_model_ids.clone()
                };
                Some(ModelPrice {
                    model: model_id,
                    rates: sec.rates,
                    unsupported_dimensions: sec.unsupported.into_iter().collect(),
                    source_rules: Some(json!({
                        "model_kind": model_kind,
                        "free_tier_separate": sec.free_tier_noted,
                        "implicit_caching_only": sec.implicit_caching_only,
                        "multimodal_audio_separate": has_audio && !sec.audio_shares_text_rate,
                        "audio_shares_text_rate": sec.audio_shares_text_rate,
                        "image_video_shares_text_rate": sec.image_video_shares_text_rate.unwrap_or(true),
                        "context_threshold_200k": has_tiers,
                        "explicit_zero_output": sec.explicit_zero_output,
                        "explicit_model_ids": explicit_ids,
                        "tiers_observed": sec.tiers_observed.into_iter().collect::<Vec<_>>(),
                        "next_rate_change_at": sec.next_rate_change_at.map(Ymd::to_iso_midnight_utc),
                        "scheduled_rates": scheduled_json,
                        "non_token_rates": sec.non_token_rates,
                        "raw_evidence": {
                            "heading": sec.heading,
                            "anchor": sec.anchor,
                            "rows_by_tier": sec.raw_rows_by_tier,
                            "free_tier_rows": sec.free_tier_rows,
                        },
                    })),
                })
            })
            .collect();

        if prices.is_empty() {
            return None;
        }

        Some(Pricing {
            normalization_version: NORMALIZATION_VERSION,
            source_digest: None,
            source_version: None,
            conditions: vec![
                PriceCondition {
                    id: "paid_standard",
                    description: "Paid Tier standard synchronous requests (USD). Free Tier is separate and never treated as commercial paid pricing.".to_owned(),
                },
                PriceCondition {
                    id: "paid_standard_le_200k",
                    description: "Paid Tier standard requests with prompts <= 200k tokens.".to_owned(),
                },
                PriceCondition {
                    id: "paid_standard_over_200k",
                    description: "Paid Tier standard requests with prompts > 200k tokens.".to_owned(),
                },
                PriceCondition {
                    id: "paid_batch",
                    description: "Paid Tier asynchronous Batch API requests.".to_owned(),
                },
                PriceCondition {
                    id: "paid_flex",
                    description: "Paid Tier Flex requests.".to_owned(),
                },
                PriceCondition {
                    id: "paid_priority",
                    description: "Paid Tier Priority requests.".to_owned(),
                },
                PriceCondition {
                    id: "paid_contributor",
                    description: "Invite-only Paid Contributor Tier preview; never substituted for Standard Tier.".to_owned(),
                },
            ],
            observed_at_ms: None,
            status: "available",
            source: GOOGLE_PRICING_SOURCE,
            basis: "official_list",
            prices,
            native_ratios: vec![],
            group_multipliers: Default::default(),
            discounts: vec![],
            ambiguities: vec![Ambiguity {
                kind: "tier_and_modality_distinction",
                detail: "Google AI Studio publishes separate rates across service tiers (Standard, Batch, Flex, Priority, Contributor, Free), modalities (text, image, video, audio), context thresholds (>200k), scheduled date transitions, and non-token units (per-image, per-song, per-request grounding). Free Tier and non-Standard tiers never substitute for Paid Standard pricing.".to_owned(),
            }],
            recovery: None,
            reason: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_GOOGLE_MARKDOWN: &str = r#"
# Gemini API Pricing

All prices are USD per 1M tokens unless noted otherwise.

## Gemini 2.5 Flash-Lite

Model code: `gemini-2.5-flash-lite`

| Feature | Free Tier | Paid Tier |
| --- | --- | --- |
| Input price | Free of charge | $0.10 (text / image / video)<br>$0.30 (audio) |
| Output price (including thinking tokens) | Free of charge | $0.40 |
| Context caching price | Not available | $0.01 (text / image / video)<br>$0.03 (audio)<br>$1.00 / 1,000,000 tokens per hour (storage) |
| Grounding with Google Search | 500 RPD | $35 / 1,000 requests |

## Gemini 2.5 Pro

Model code: `gemini-2.5-pro`

| Feature | Free Tier | Paid Tier |
| --- | --- | --- |
| Input price | Free of charge | $1.25, prompts <= 200k tokens<br>$2.50, prompts > 200k tokens |
| Output price (including thinking tokens) | Free of charge | $10.00, prompts <= 200k tokens<br>$15.00, prompts > 200k tokens |
| Context caching price | Not available | $0.125, prompts <= 200k tokens<br>$0.25, prompts > 200k tokens<br>$4.50 / 1,000,000 tokens per hour (storage) |
"#;

    const SAMPLE_GOOGLE_HTML_LIVE: &str = r#"
# Gemini Developer API pricing

## Gemini 3.8 Flash {#gemini-3.8-flash}

*[`gemini-3.8-flash`](/docs/models/gemini-3.8-flash)*

Standard

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD</th></tr></thead>
<tbody>
<tr><th>Input price</th><th>Free of charge</th><th>$0.75 through December 31, 2026.
$1.50 starting January 1, 2027.</th></tr>
<tr><td>Output price (including thinking tokens)</td><td>Free of charge</td><td>$3.75 through December 31, 2026.
$7.50 starting January 1, 2027.</td></tr>
<tr><td>Context caching price</td><td>Free of charge</td><td>$0.075 through December 31, 2026.
$0.15 starting January 1, 2027.
$0.50 / 1,000,000 tokens per hour (storage price) through December 31, 2026.
$1.00 / 1,000,000 tokens per hour (storage price) starting January 1, 2027.</td></tr>
</tbody>
</table>

Batch

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD</th></tr></thead>
<tbody>
<tr><th>Input price</th><th>Not available</th><th>$0.375 through December 31, 2026.
$0.75 starting January 1, 2027.</th></tr>
<tr><td>Output price (including thinking tokens)</td><td>Not available</td><td>$1.875 through December 31, 2026.
$3.75 starting January 1, 2027.</td></tr>
</tbody>
</table>

Priority

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD</th></tr></thead>
<tbody>
<tr><th>Input price</th><th>Not available</th><th>$1.35 through December 31, 2026.
$2.70 starting January 1, 2027.</th></tr>
<tr><td>Output price (including thinking tokens)</td><td>Not available</td><td>$6.75 through December 31, 2026.
$13.50 starting January 1, 2027.</td></tr>
</tbody>
</table>

## Gemini 3.1 Pro Preview {#gemini-3.1-pro-preview}

*[`gemini-3.1-pro-preview`](/docs/models/gemini-3.1-pro-preview) and
[`gemini-3.1-pro-preview-customtools`](/docs/models/gemini-3.1-pro-preview#custom)*

Standard

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD</th></tr></thead>
<tbody>
<tr><th>Input price</th><th>Not available</th><th>$2.00, prompts <= 200k tokens
$4.00, prompts > 200k tokens</th></tr>
<tr><td>Output price (including thinking tokens)</td><td>Not available</td><td>$12.00, prompts <= 200k tokens
$18.00, prompts > 200k</td></tr>
<tr><td>Context caching price</td><td>Not available</td><td>$0.20, prompts <= 200k tokens
$0.40, prompts > 200k
$4.50 / 1,000,000 tokens per hour (storage price)</td></tr>
</tbody>
</table>

## Gemini 4 Argon {#gemini-4-argon}

*[`gemini-4-argon`](/docs/models/gemini-4-argon)*

> **Caution:**
> Requests to `gemini-4-argon` will automatically route to `gemini-4-carbon`.

Standard

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD</th></tr></thead>
<tbody>
<tr><th>Input price</th><th>Not available</th><th>$4.00</th></tr>
<tr><td>Output price (including thinking tokens)</td><td>Not available</td><td>$20.00</td></tr>
<tr><td>Context caching price</td><td>Not available</td><td>$0.20
Implicit caching only (explicit caching is not supported).</td></tr>
</tbody>
</table>

Contributor

> **Note:**
> Private preview invite-only tier.

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD*</th></tr></thead>
<tbody>
<tr><th>Input price</th><th>Not available</th><th>$2.00</th></tr>
<tr><td>Output price (including thinking tokens)</td><td>Not available</td><td>$10.00</td></tr>
</tbody>
</table>

## Gemini 2.5 Flash Image {#gemini-2.5-flash-image}

*[`gemini-2.5-flash-image`](/docs/models/gemini-2.5-flash-image)*

Standard

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD</th></tr></thead>
<tbody>
<tr><th>Input price</th><th>Not available</th><th>$0.30 (text / image)</th></tr>
<tr><td>Output price</td><td>Not available</td><td>$0.039 per image*</td></tr>
</tbody>
</table>

## Lyria 3.5 {#lyria-3-5}

*[`lyria-3.5`](/docs/models/lyria-3.5)*

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per request in USD</th></tr></thead>
<tbody>
<tr><th>Lyria 3.5 (Full Song)</th><th>Not available</th><th>$0.08 per song</th></tr>
</tbody>
</table>

## [Gemma 4](https://gemma.ai/models/gemma-4/model-card/) {#gemma-4}

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD</th></tr></thead>
<tbody>
<tr><th>Input price</th><th>Free of charge</th><th>Not available</th></tr>
<tr><td>Output price</td><td>Free of charge</td><td>Not available</td></tr>
</tbody>
</table>

## Pricing for tools {#pricing-for-tools}

<table>
<thead><tr><th>Feature</th><th>Free Tier</th><th>Paid Tier, per 1M tokens in USD</th></tr></thead>
<tbody>
<tr><th>Google Search</th><th>500 RPD</th><th>$14 per 1,000 requests</th></tr>
</tbody>
</table>
"#;

    #[test]
    fn parses_google_multimodal_audio_cache_and_context_tiers_without_flattening() {
        let pricing = ADAPTER.pricing(&Value::String(SAMPLE_GOOGLE_MARKDOWN.to_owned()));
        assert_eq!(pricing.status, "available");
        assert_eq!(pricing.basis, "official_list");
        assert_eq!(
            pricing.source,
            "https://aistudio.google.com/docs/pricing.md"
        );
        assert_eq!(pricing.prices.len(), 2);

        let flash_lite = pricing
            .prices
            .iter()
            .find(|p| p.model == "gemini-2.5-flash-lite")
            .expect("gemini-2.5-flash-lite present");
        let rate = |meter: &str, cond: &str| {
            flash_lite
                .rates
                .iter()
                .find(|r| r.meter == meter && r.condition == Some(cond))
                .map(|r| r.amount.as_str())
        };
        assert_eq!(rate("input_tokens", "paid_standard"), Some("0.10"));
        assert_eq!(rate("audio_input_tokens", "paid_standard"), Some("0.30"));
        assert_eq!(rate("output_tokens", "paid_standard"), Some("0.40"));
        assert_eq!(rate("cached_input_tokens", "paid_standard"), Some("0.01"));
        assert_eq!(
            rate("cached_audio_input_tokens", "paid_standard"),
            Some("0.03")
        );
        assert_eq!(
            rate("cache_storage_token_hours", "paid_standard"),
            Some("1.00")
        );
        assert!(
            flash_lite
                .unsupported_dimensions
                .iter()
                .any(|d| d == "google_search_or_maps_grounding_per_request")
        );

        let pro = pricing
            .prices
            .iter()
            .find(|p| p.model == "gemini-2.5-pro")
            .expect("gemini-2.5-pro present");
        assert!(pro.rates.iter().any(|r| {
            r.meter == "input_tokens"
                && r.condition == Some("paid_standard_le_200k")
                && r.amount == "1.25"
        }));
        assert!(pro.rates.iter().any(|r| {
            r.meter == "input_tokens"
                && r.condition == Some("paid_standard_over_200k")
                && r.amount == "2.50"
        }));
        assert!(pro.rates.iter().any(|r| {
            r.meter == "output_tokens"
                && r.condition == Some("paid_standard_over_200k")
                && r.amount == "15.00"
        }));
        assert!(pro.rates.iter().any(|r| {
            r.meter == "cached_input_tokens"
                && r.condition == Some("paid_standard_over_200k")
                && r.amount == "0.25"
        }));
    }

    #[test]
    fn parses_live_html_tables_tiers_dates_multi_ids_and_excludes_free_only() {
        let dec_2026 = Ymd {
            year: 2026,
            month: 12,
            day: 15,
        };
        let pricing = ADAPTER
            .parse_at_date(&Value::String(SAMPLE_GOOGLE_HTML_LIVE.to_owned()), dec_2026)
            .expect("parses live HTML tables");
        assert_eq!(pricing.status, "available");

        // Date-scheduled rates in Dec 2026 vs Jan 2027.
        let flash38 = pricing
            .prices
            .iter()
            .find(|p| p.model == "gemini-3.8-flash")
            .expect("gemini-3.8-flash present");
        assert!(flash38.rates.iter().any(|r| {
            r.condition == Some("paid_standard") && r.meter == "input_tokens" && r.amount == "0.75"
        }));
        assert!(flash38.rates.iter().any(|r| {
            r.condition == Some("paid_batch") && r.meter == "input_tokens" && r.amount == "0.375"
        }));
        assert!(flash38.rates.iter().any(|r| {
            r.condition == Some("paid_priority") && r.meter == "input_tokens" && r.amount == "1.35"
        }));
        assert_eq!(
            flash38
                .source_rules
                .as_ref()
                .and_then(|v| v.get("next_rate_change_at"))
                .and_then(Value::as_str),
            Some("2027-01-01T00:00:00Z")
        );

        let jan_2027 = Ymd {
            year: 2027,
            month: 1,
            day: 2,
        };
        let pricing_2027 = ADAPTER
            .parse_at_date(&Value::String(SAMPLE_GOOGLE_HTML_LIVE.to_owned()), jan_2027)
            .expect("parses in 2027");
        let flash38_2027 = pricing_2027
            .prices
            .iter()
            .find(|p| p.model == "gemini-3.8-flash")
            .expect("gemini-3.8-flash in 2027");
        assert!(flash38_2027.rates.iter().any(|r| {
            r.condition == Some("paid_standard") && r.meter == "input_tokens" && r.amount == "1.50"
        }));

        // Multi-ID section + literal `<= 200k` / `> 200k` preserved inside HTML `<th>`.
        for id in [
            "gemini-3.1-pro-preview",
            "gemini-3.1-pro-preview-customtools",
        ] {
            let pro = pricing
                .prices
                .iter()
                .find(|p| p.model == id)
                .unwrap_or_else(|| panic!("{id} missing"));
            assert!(pro.rates.iter().any(|r| {
                r.condition == Some("paid_standard_le_200k")
                    && r.meter == "input_tokens"
                    && r.amount == "2.00"
            }));
            assert!(pro.rates.iter().any(|r| {
                r.condition == Some("paid_standard_over_200k")
                    && r.meter == "input_tokens"
                    && r.amount == "4.00"
            }));
        }

        // Caution callout in Argon must NOT synthesize `gemini-4-carbon`, and Contributor stays separate.
        let argon = pricing
            .prices
            .iter()
            .find(|p| p.model == "gemini-4-argon")
            .expect("gemini-4-argon present");
        assert!(!pricing.prices.iter().any(|p| p.model == "gemini-4-carbon"));
        assert!(argon.rates.iter().any(|r| {
            r.condition == Some("paid_standard") && r.meter == "input_tokens" && r.amount == "4.00"
        }));
        assert!(argon.rates.iter().any(|r| {
            r.condition == Some("paid_standard")
                && r.meter == "cached_input_tokens"
                && r.amount == "0.20"
        }));
        assert_eq!(
            argon
                .source_rules
                .as_ref()
                .and_then(|v| v.get("implicit_caching_only"))
                .and_then(Value::as_bool),
            Some(true)
        );
        assert!(argon.rates.iter().any(|r| {
            r.condition == Some("paid_contributor")
                && r.meter == "input_tokens"
                && r.amount == "2.00"
        }));

        // Non-token image & song rates must NEVER be treated as per-1M output_tokens.
        let img = pricing
            .prices
            .iter()
            .find(|p| p.model == "gemini-2.5-flash-image")
            .expect("image model present");
        assert!(!img.rates.iter().any(|r| r.meter == "output_tokens"));
        assert!(img.rates.iter().any(|r| {
            r.meter == "image_output"
                && r.unit == "image"
                && r.per_units == 1
                && r.amount == "0.039"
        }));

        let lyria = pricing
            .prices
            .iter()
            .find(|p| p.model == "lyria-3.5")
            .expect("lyria-3.5 present");
        assert!(lyria.rates.iter().any(|r| {
            r.meter == "request_fee" && r.unit == "song" && r.per_units == 1 && r.amount == "0.08"
        }));

        // Free-only Gemma 4 and non-model "Pricing for tools" must NEVER produce paid entries.
        assert!(!pricing.prices.iter().any(|p| p.model.contains("gemma")));
        assert!(
            !pricing
                .prices
                .iter()
                .any(|p| p.model.contains("pricing-for-tools") || p.model.contains("google-search"))
        );
    }

    #[test]
    fn fails_closed_on_missing_or_changed_google_markdown() {
        for bad in [
            Value::Null,
            Value::String("<html>changed page</html>".to_owned()),
            Value::String("per 1M tokens\n# Unrelated".to_owned()),
        ] {
            let pricing = ADAPTER.pricing(&bad);
            assert_eq!(pricing.status, "unavailable");
            assert_eq!(pricing.reason, Some("official_price_schema_changed"));
            assert!(pricing.prices.is_empty());
        }
    }

    #[test]
    fn preview_sections_never_pollute_ga_models_without_explicit_id() {
        let md = r#"
# Gemini API Pricing (USD per 1M tokens)

## Gemini 2.5 Flash (Preview)

| Feature | Free Tier | Paid Tier |
| --- | --- | --- |
| Input price | Free | $0.15 |
| Output price | Free | $0.60 |

## Gemini 2.5 Flash Preview

Model code: `gemini-2.5-flash-preview-09-2025`

| Feature | Free Tier | Paid Tier |
| --- | --- | --- |
| Input price | Free | $0.30 |
| Output price | Free | $2.50 |
"#;
        let pricing = ADAPTER.pricing(&Value::String(md.to_owned()));
        assert_eq!(pricing.status, "available");
        assert_eq!(pricing.prices.len(), 1);
        assert_eq!(pricing.prices[0].model, "gemini-2.5-flash-preview-09-2025");
        assert!(
            !pricing.prices.iter().any(|p| p.model == "gemini-2.5-flash"),
            "preview section must never synthesize a GA gemini-2.5-flash price"
        );
    }
}
