//! Text formatting: context rows, token counts, durations, relative times, crumbs.

use super::*;

/// "11.8k" for 11 800 tokens.
/// The context panel's rows. With a snapshot: a header ("42.3k of 1M · 4%"), then its categories,
/// used ones biggest first, then deferred, the auto-compact buffer and free space last. Without: the header-only
/// view (whatever the last `result` gave) and a line saying the breakdown is missing.
pub fn context_rows(
    snapshot: Option<&clerse_protocol::ContextUsage>,
    tokens: Option<u64>,
    linked: u64,
) -> Vec<(String, String)> {
    use clerse_protocol::ContextKind;
    // The Views linked to the chat ride its next turn (UX "View (linked)").
    let linked_row = (linked > 0).then(|| (LINKED_ROW.to_string(), format_tokens(linked)));
    let Some(u) = snapshot else {
        let mut rows = match tokens {
            Some(t) => vec![
                ("Context".into(), format_tokens(t)),
                ("Breakdown".into(), "not available".into()),
            ],
            None => vec![("Context".into(), "no turn yet".into())],
        };
        rows.extend(linked_row);
        return rows;
    };
    let pct = (u.total_tokens as f64 * 100. / u.max_tokens.max(1) as f64).round();
    let warn = pct >= 75.;
    let mut rows = vec![
        (
            "Context".to_string(),
            format!(
                "{} of {} · {pct}%",
                format_tokens(u.total_tokens),
                format_window(u.max_tokens)
            ),
        ),
        (
            if warn {
                "auto-compact soon · as of the last finished turn"
            } else {
                "As of the last finished turn"
            }
            .into(),
            String::new(),
        ),
    ];
    let rank = |k: ContextKind| match k {
        ContextKind::Deferred => 1, // listed, but not part of the total
        ContextKind::Buffer => 2,
        ContextKind::Free => 3,
        _ => 0,
    };
    let mut cats: Vec<(u8, u64, String)> = (u.categories.iter())
        .map(|c| (rank(c.kind), c.tokens, c.name.clone()))
        .collect();
    if linked > 0 {
        cats.push((0, linked, LINKED_ROW.into()));
    }
    cats.sort_by_key(|c| (c.0, std::cmp::Reverse(c.1)));
    rows.extend(
        cats.into_iter()
            .map(|(_, t, name)| (name, format_tokens(t))),
    );
    rows
}

/// The context popup's row for the Views linked to the chat.
pub const LINKED_ROW: &str = "View (linked)";

/// Build proportional bar segments for the context popover from `context_rows` (M61).
/// Rows 0 and 1 are header/subtitle; rows 2.. are category entries with token counts.
pub fn context_segments(
    rows: &[(String, String)],
) -> Vec<clerse_theme::components::PopoverSegment> {
    use clerse_theme::tokens::{CTX_FREE, CTX_PALETTE, CTX_RESERVE};
    if rows.len() <= 2 {
        return vec![];
    }
    let parsed: Vec<(usize, &str, f32)> = rows
        .iter()
        .enumerate()
        .skip(2)
        .filter_map(|(i, (name, val))| parse_tokens(val).map(|n| (i, name.as_str(), n)))
        .filter(|(_, _, n)| *n > 0.)
        .collect();
    let total: f32 = parsed.iter().map(|(_, _, n)| *n).sum();
    if total <= 0. {
        return vec![];
    }
    let mut cat_idx = 0usize;
    parsed
        .into_iter()
        .map(|(row, name, n)| {
            let lower = name.to_ascii_lowercase();
            let color = if lower.contains("free") {
                CTX_FREE
            } else if lower.contains("buffer") || lower.contains("reserved") {
                CTX_RESERVE
            } else {
                let c = CTX_PALETTE[cat_idx % CTX_PALETTE.len()];
                cat_idx += 1;
                c
            };
            clerse_theme::components::PopoverSegment {
                row,
                fraction: (n / total).clamp(0.01, 1.0),
                color,
            }
        })
        .collect()
}

fn parse_tokens(s: &str) -> Option<f32> {
    let s = s.trim();
    if let Some(n) = s.strip_suffix('M') {
        n.parse::<f32>().ok().map(|v| v * 1_000_000.)
    } else if let Some(n) = s.strip_suffix('k') {
        n.parse::<f32>().ok().map(|v| v * 1_000.)
    } else {
        s.parse::<f32>().ok()
    }
}

/// The name the composer shows for a model, as the page spells it ("Sonnet 5.5"), from whatever the
/// daemon or the settings hold: a picker alias ("sonnet"), or a claude id ("claude-sonnet-5-5",
/// "claude-opus-4-1-20250805", "claude-sonnet-4-6[1m]"). An alias gets its picker row's name; an id
/// gets its family and its own version. Anything else ("default", a name this app does not know)
/// is shown as it is.
pub fn model_display(raw: &str) -> String {
    use crate::app::ui_state::{MODEL_ALIASES, MODELS};
    let lower = raw.trim().to_ascii_lowercase();
    let id = lower.split('[').next().unwrap_or("");
    let parts: Vec<&str> = id
        .split(['-', ' ', '.'])
        .filter(|p| !p.is_empty())
        .collect();
    let Some(family) = MODEL_ALIASES.iter().position(|a| parts.contains(a)) else {
        return raw.trim().to_string();
    };
    // Version digits: short numbers only (a date like 20250805 is not one), the first two.
    let digits: Vec<&str> = parts
        .iter()
        .copied()
        .filter(|p| p.len() <= 2 && p.bytes().all(|b| b.is_ascii_digit()))
        .take(2)
        .collect();
    if digits.is_empty() {
        return MODELS[family].to_string();
    }
    let name = MODELS[family].split(' ').next().unwrap_or(MODELS[family]);
    format!("{name} {}", digits.join("."))
}

/// A context window: "1M", "200k".
pub(super) fn format_window(t: u64) -> String {
    if t >= 1_000_000 {
        let m = format!("{:.1}", t as f64 / 1_000_000.);
        format!("{}M", m.strip_suffix(".0").unwrap_or(&m))
    } else {
        format_tokens(t)
    }
}

pub fn format_tokens(t: u64) -> String {
    if t < 1000 {
        return t.to_string();
    }
    let k = format!("{:.1}", t as f64 / 1000.);
    format!("{}k", k.strip_suffix(".0").unwrap_or(&k))
}

/// How long a turn took or has taken: "4s", "1m 12s" (whole seconds, like a shell prompt timer).
pub fn format_duration(ms: i64) -> String {
    let secs = ms.max(0) / 1000;
    if secs < 60 {
        format!("{secs}s")
    } else {
        format!("{}m {}s", secs / 60, secs % 60)
    }
}

/// "just now", "4 min ago", "1 h ago", "yesterday", "Nov 25" (UTC dates).
pub fn relative_time(at_ms: i64, now_ms: i64) -> String {
    let mins = (now_ms - at_ms).max(0) / 60_000;
    match mins {
        0 => "just now".into(),
        1..60 => format!("{mins} min ago"),
        60..1440 => format!("{} h ago", mins / 60),
        1440..2880 => "yesterday".into(),
        _ => {
            const MONTHS: [&str; 12] = [
                "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
            ];
            let (m, d) = month_day(at_ms.div_euclid(86_400_000));
            format!("{} {d}", MONTHS[m as usize - 1])
        }
    }
}

/// Month (1-12) and day of a day count since 1970-01-01 (Hinnant's civil_from_days).
pub(super) fn month_day(days: i64) -> (i64, i64) {
    let z = days + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (m, d)
}

pub(super) fn crumb(text: &str, mono: bool, current: bool) -> Crumb {
    Crumb {
        text: text.into(),
        mono,
        current,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_shows_the_pages_display_name_not_its_id() {
        assert_eq!(model_display("claude-sonnet-5-5"), "Sonnet 5.5");
        assert_eq!(model_display("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(model_display("claude-fable-5-2"), "Fable 5.2");
        assert_eq!(
            model_display("sonnet"),
            "Sonnet 5.5",
            "an alias is the picker's row"
        );
        assert_eq!(model_display("haiku"), "Haiku 5.5");
        assert_eq!(
            model_display("Opus 5.5"),
            "Opus 5.5",
            "a display name stays"
        );
        assert_eq!(model_display("claude-sonnet-4-6[1m]"), "Sonnet 4.6");
        assert_eq!(
            model_display("claude-opus-4-1-20250805"),
            "Opus 4.1",
            "a date is no version"
        );
        assert_eq!(model_display("claude-3-5-haiku-20241022"), "Haiku 3.5");
        assert_eq!(model_display("default"), "default", "unknown words stay");
    }

    #[test]
    fn context_rows_warns_at_75_percent() {
        let snap = clerse_protocol::ContextUsage {
            node_id: 1,
            captured_at: 0,
            model: "claude-sonnet-4-6".into(),
            total_tokens: 75_000,
            max_tokens: 100_000,
            auto_compact_threshold: None,
            categories: vec![],
        };
        let rows = context_rows(Some(&snap), None, 0);
        assert!(rows[1].0.contains("auto-compact soon"), "{rows:?}");
        let low = clerse_protocol::ContextUsage {
            node_id: 1,
            captured_at: 0,
            model: "claude-sonnet-4-6".into(),
            total_tokens: 74_000,
            max_tokens: 100_000,
            auto_compact_threshold: None,
            categories: vec![],
        };
        let rows_low = context_rows(Some(&low), None, 0);
        assert!(!rows_low[1].0.contains("auto-compact soon"), "{rows_low:?}");
    }

    /// V30: Views linked to the chat show as a "View (linked)" row among the categories, by size.
    #[test]
    fn linked_views_are_a_row_of_the_context_popup() {
        let cat = |name: &str, tokens| clerse_protocol::ContextCategory {
            id: None,
            name: name.into(),
            kind: clerse_protocol::ContextKind::Used,
            tokens,
            items: vec![],
        };
        let snap = clerse_protocol::ContextUsage {
            node_id: 1,
            captured_at: 0,
            model: "claude-sonnet-4-6".into(),
            total_tokens: 20_000,
            max_tokens: 100_000,
            auto_compact_threshold: None,
            categories: vec![cat("Messages", 9_000), cat("Skills", 1_000)],
        };
        let names = |rows: Vec<(String, String)>| -> Vec<String> {
            rows.into_iter().skip(2).map(|r| r.0).collect()
        };
        assert_eq!(
            names(context_rows(Some(&snap), None, 2_500)),
            ["Messages", LINKED_ROW, "Skills"]
        );
        assert_eq!(
            names(context_rows(Some(&snap), None, 0)),
            ["Messages", "Skills"]
        );
        let rows = context_rows(None, Some(3_000), 300);
        assert_eq!(
            rows.last().unwrap(),
            &(LINKED_ROW.to_string(), format_tokens(300))
        );
    }

    #[test]
    fn context_segments_maps_category_rows_proportionally() {
        let rows = vec![
            ("Context".into(), "100k of 1M · 10%".into()),
            ("As of the last finished turn".into(), String::new()),
            ("Messages".into(), "75k".into()),
            ("System tools".into(), "25k".into()),
            ("Free".into(), "900k".into()),
        ];
        let segs = context_segments(&rows);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].row, 2);
        assert!((segs[0].fraction - 0.075).abs() < 0.001);
        assert_eq!(segs[1].row, 3);
        assert_eq!(segs[2].row, 4);
        assert_eq!(segs[2].color, clerse_theme::tokens::CTX_FREE);
    }
}
