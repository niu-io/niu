//! Expand HTML table spans before flattening markup. An empty price cell
//! must keep its column, even when the adjacent model spans many rows.
use super::Outcome;
use regex::Regex;

fn clean(text: &str, tags: &Regex) -> String {
    tags.replace_all(text, " ")
        .replace(['\u{200b}', '\u{feff}'], "")
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&#36;", "$")
        .replace('|', "｜")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn rows(text: &str) -> Outcome<Vec<String>> {
    let re = |s| Regex::new(s).map_err(|_| "schema");
    let hidden = re(r"(?is)<(?:script|style|noscript)\b[^>]*>.*?</(?:script|style|noscript)>")?
        .replace_all(text, " ");
    if !hidden.to_ascii_lowercase().contains("<tr") {
        return Ok(hidden
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect());
    }
    let tags = re(r"(?s)<[^>]*>")?;
    let table = re(r"(?is)<table\b[^>]*>(.*?)</table>")?;
    let tr = re(r"(?is)<tr\b[^>]*>(.*?)</tr>")?;
    let cell = re(r"(?is)<t[hd]\b([^>]*)>(.*?)</t[hd]>")?;
    let span = re(r#"(?i)\b(row|col)span\s*=\s*["']?(\d+)"#)?;
    let notes = re(r"(?is)<blockquote\b[^>]*>.*?</blockquote>")?;
    let heading = re(r"(?is)<(?:h[1-6]|strong|p)\b[^>]*>(.*?)</(?:h[1-6]|strong|p)>")?;
    let mut title = String::new();
    let mut end = 0;
    let mut output = Vec::new();
    let mut size = 0usize;
    for (index, t) in table.captures_iter(&hidden).enumerate() {
        let m = t.get(0).ok_or("schema")?;
        let before = &hidden[end..m.start()];
        end = m.end();
        // Sticky headers may be a separate table with no intervening text.
        let visible = clean(before, &tags);
        if !visible.is_empty() {
            title = heading
                .captures_iter(before)
                .map(|h| clean(&h[1], &tags))
                .filter(|s| !s.is_empty() && s.len() < 120)
                .last()
                .unwrap_or_default();
            if title.is_empty() || visible.ends_with("计费单价") {
                title = visible
                    .chars()
                    .rev()
                    .take(72)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
            }
        }
        output.push(format!("# Table {} {title}", index + 1));
        let mut pending = vec![(0usize, String::new()); 24];
        for row in tr.captures_iter(&t[1]) {
            let mut cells = vec![];
            let mut invalid = false;
            for c in cell.captures_iter(&row[1]) {
                let (mut height, mut width) = (1, 1);
                for a in span.captures_iter(&c[1]) {
                    let n = a[2].parse::<usize>().unwrap_or(usize::MAX);
                    if a[1].eq_ignore_ascii_case("row") {
                        height = n
                    } else {
                        width = n
                    }
                }
                // Some editors emit zero-span placeholders for covered cells.
                if width == 0 || height == 0 {
                    continue;
                }
                while cells.len() < pending.len() && pending[cells.len()].0 > 0 {
                    let entry = &mut pending[cells.len()];
                    entry.0 -= 1;
                    cells.push(entry.1.clone());
                }
                if width > 24 - cells.len() || height > 512 {
                    invalid = true;
                    break;
                }
                let value = clean(&notes.replace_all(&c[2], " "), &tags);
                if value.len() > 2048 {
                    invalid = true;
                    break;
                }
                for _ in 0..width {
                    let entry = &mut pending[cells.len()];
                    if entry.0 > 0 {
                        invalid = true;
                        break;
                    }
                    // Never assign a merged monetary amount to several meters.
                    let v = if width == 1
                        || (value.chars().any(char::is_alphabetic)
                            && !value.chars().any(char::is_numeric))
                    {
                        value.clone()
                    } else {
                        String::new()
                    };
                    *entry = (height - 1, v.clone());
                    cells.push(v);
                }
                if invalid {
                    break;
                }
            }
            if invalid {
                break;
            }
            while cells.len() < pending.len() && pending[cells.len()].0 > 0 {
                let entry = &mut pending[cells.len()];
                entry.0 -= 1;
                cells.push(entry.1.clone());
            }
            let line = format!("|{}|", cells.join("|"));
            size += line.len();
            if size > 6_000_000 || output.len() > 16000 {
                return Err("size");
            }
            output.push(line)
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::rows;

    #[test]
    fn prices_stay_in_their_columns_across_merged_cells() {
        let html = r#"<table>
            <tr><th>Model</th><th>Context</th><th>Input</th><th>Output</th></tr>
            <tr><td rowspan="2"><p>alpha</p><blockquote>note</blockquote></td><td>short</td><td></td><td>3</td></tr>
            <tr><td>long</td><td>2</td><td>4</td></tr>
            <tr><td>beta</td><td>short</td><td colspan="2">5</td></tr>
        </table>"#;
        let data = rows(html).unwrap_or_default();
        assert_eq!(
            &data[2..],
            ["|alpha|short||3|", "|alpha|long|2|4|", "|beta|short|||"]
        );
    }
}
