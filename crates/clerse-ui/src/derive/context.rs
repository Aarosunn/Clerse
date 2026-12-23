//! The context panel's numbers (UX page `ctxRows` / `ctxDraw`): the daemon's snapshot of what fills
//! the model's window, turned into the theme's [`ContextData`]. Pure.
//!
//! The daemon sends the CLI's own categories and ids; this picks each one's colour and icon, sorts
//! the used ones biggest first, puts the Views linked to the chat among them, and sets the
//! deferred, free and reserved rows apart below.

use clerse_protocol::{ContextCategory, ContextKind, ContextUsage};
use clerse_theme::{
    Icon,
    components::{ContextData, CtxBar, CtxBarKind, CtxDim, CtxRow, CtxSwatch},
    tokens::*,
};

use super::{format_tokens, format_window};

/// The name of the row for the Views linked to the chat (UX "View (linked)").
pub const LINKED_ROW: &str = "View (linked)";

/// From this share of the window the CLI is about to compact (page `warn`).
const WARN_AT: f64 = 0.75;

/// The colour and icon of a category, by the CLI's id (else its name): the page's own seven, and a
/// quiet grey for one a newer CLI adds.
fn look(c: &ContextCategory) -> (u32, Icon) {
    let key =
        c.id.clone()
            .unwrap_or_else(|| c.name.clone())
            .to_ascii_lowercase();
    let has = |w: &str| key.contains(w);
    if has("message") {
        (CTX_MSG, Icon::CtxMessages)
    } else if has("mcp") {
        (CTX_MCP, Icon::CtxMcp)
    } else if has("tool") {
        (CTX_TOOLS, Icon::CtxTools)
    } else if has("skill") {
        (CTX_SKILLS, Icon::CtxSkills)
    } else if has("prompt") {
        (CTX_PROMPT, Icon::CtxPrompt)
    } else if has("memory") {
        (CTX_MEMORY, Icon::CtxMemory)
    } else if has("agent") {
        (CTX_AGENTS, Icon::CtxAgents)
    } else {
        (CTX_AGENTS, Icon::CtxPrompt)
    }
}

/// What a CLI said of the window after its last full answer.
#[derive(Clone, Copy)]
pub(super) enum Since {
    /// All that fills it.
    All(u64),
    /// What the chat takes of it, now that it was summarised.
    Chat(u64),
}

/// `u` with what was said since: only the chat grew or shrank, the rest is as it was. `None`: `u` does
/// not say how much of it the chat was, and that is needed.
pub(super) fn brought_up(u: &ContextUsage, since: Since) -> Option<ContextUsage> {
    let mut u = u.clone();
    let row = |u: &ContextUsage, is: fn(&ContextCategory) -> bool| {
        u.categories.as_ref()?.iter().position(is)
    };
    let chat = row(&u, |c| c.id.as_deref() == Some("messages"));
    let of_chat = chat.map(|i| u.categories.as_ref().map_or(0, |c| c[i].tokens));
    let was = u.total_tokens;
    u.total_tokens = match since {
        Since::All(now) => now,
        Since::Chat(now) => was.saturating_sub(of_chat?.checked_sub(now)?),
    };
    let moved = |tokens: u64, from: u64, to: u64| tokens.saturating_add(to).saturating_sub(from);
    let free = row(&u, |c| c.kind == ContextKind::Free);
    let now = u.total_tokens;
    if let Some(rows) = &mut u.categories {
        if let Some(i) = chat {
            rows[i].tokens = moved(rows[i].tokens, was, now);
        }
        if let Some(i) = free {
            rows[i].tokens = moved(rows[i].tokens, now, was);
        }
    }
    Some(u)
}

/// The panel for one chat.
///
/// `snapshot` is the daemon's breakdown at the end of the last finished turn; without it the
/// header-only numbers (`tokens`, from the last `result`) stand alone, and without those too the
/// chat has had no turn. `window` is the model's window when no snapshot says it, `linked` the
/// tokens of the Views linked to the chat (they ride its next turn), `model` its display name.
pub fn context_data(
    snapshot: Option<&ContextUsage>,
    tokens: Option<u64>,
    linked: u64,
    window: u64,
    model: &str,
) -> ContextData {
    let window = snapshot.map_or(window, |u| u.max_tokens).max(1);
    let window_text = format_window(window);
    let Some((u, categories)) = snapshot.and_then(|u| Some((u, u.categories.as_ref()?))) else {
        let tokens = snapshot.map(|u| u.total_tokens).or(tokens);
        let used = tokens.unwrap_or(0) + linked;
        let pct = (used as f64 / window as f64).clamp(0., 1.);
        let mut bar = vec![];
        let mut rows = vec![];
        if linked > 0 {
            rows.push(linked_row(linked));
            bar.push(CtxBar {
                kind: CtxBarKind::Row(0),
                frac: (linked as f64 / window as f64) as f32,
            });
        }
        if let Some(t) = tokens {
            bar.insert(
                0,
                CtxBar {
                    kind: CtxBarKind::Used,
                    frac: (t as f64 / window as f64) as f32,
                },
            );
        }
        bar.push(CtxBar {
            kind: CtxBarKind::Free,
            frac: (1. - pct) as f32,
        });
        return ContextData {
            model: model.to_string(),
            used: format_tokens(used),
            window: window_text,
            verdict: match tokens {
                Some(_) => format!("{}% used", (pct * 100.).round()),
                None => "no turn yet".into(),
            },
            warn: pct >= WARN_AT,
            bar,
            rows,
            dim: vec![],
            age: String::new(),
            old: false,
            note: Some(
                match tokens {
                    Some(_) => "The breakdown is not available.",
                    None => "The breakdown appears after the first reply.",
                }
                .into(),
            ),
        };
    };
    let used_total = u.total_tokens + linked;
    let pct = used_total as f64 / window as f64;
    let mut used: Vec<(&ContextCategory, u64)> = categories
        .iter()
        .filter(|c| c.kind == ContextKind::Used || c.kind == ContextKind::Other)
        .map(|c| (c, c.tokens))
        .collect();
    used.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
    let mut rows: Vec<CtxRow> = used
        .iter()
        .map(|(c, t)| {
            let (color, icon) = look(c);
            CtxRow {
                name: c.name.clone(),
                tokens: format_tokens(*t),
                share: 0.,
                color,
                icon,
                items: c
                    .items
                    .iter()
                    .map(|i| (i.name.clone(), format_tokens(i.tokens)))
                    .collect(),
            }
        })
        .collect();
    let mut sizes: Vec<u64> = used.iter().map(|(_, t)| *t).collect();
    if linked > 0 {
        // Among the others by size, as the page sorts it.
        let at = sizes
            .iter()
            .position(|t| *t < linked)
            .unwrap_or(sizes.len());
        sizes.insert(at, linked);
        rows.insert(at, linked_row(linked));
    }
    let biggest = sizes.iter().copied().max().unwrap_or(1).max(1);
    for (r, t) in rows.iter_mut().zip(&sizes) {
        r.share = *t as f32 / biggest as f32;
    }
    let of_kind = |k: ContextKind| {
        categories
            .iter()
            .filter(move |c| c.kind == k)
            .map(|c| (c.name.clone(), c.tokens))
            .collect::<Vec<_>>()
    };
    let reserve: u64 = of_kind(ContextKind::Buffer).iter().map(|c| c.1).sum();
    let free = of_kind(ContextKind::Free).iter().map(|c| c.1).sum::<u64>();
    let free = if free > 0 {
        free
    } else {
        window.saturating_sub(used_total + reserve)
    };
    let frac = |t: u64| (t as f64 / window as f64) as f32;
    let mut bar: Vec<CtxBar> = sizes
        .iter()
        .enumerate()
        .map(|(i, t)| CtxBar {
            kind: CtxBarKind::Row(i),
            frac: frac(*t),
        })
        .collect();
    bar.push(CtxBar {
        kind: CtxBarKind::Free,
        frac: frac(free),
    });
    if reserve > 0 {
        bar.push(CtxBar {
            kind: CtxBarKind::Reserve,
            frac: frac(reserve),
        });
    }
    let mut dim: Vec<CtxDim> = of_kind(ContextKind::Deferred)
        .into_iter()
        .map(|(name, t)| CtxDim {
            name,
            tokens: format_tokens(t),
            swatch: CtxSwatch::Deferred,
        })
        .collect();
    dim.push(CtxDim {
        name: "Free".into(),
        tokens: format_tokens(free),
        swatch: CtxSwatch::Free,
    });
    if reserve > 0 {
        dim.push(CtxDim {
            name: "Reserved for auto-compact".into(),
            tokens: format_tokens(reserve),
            swatch: CtxSwatch::Reserve,
        });
    }
    let shown = (pct * 100.).round();
    ContextData {
        model: model.to_string(),
        used: format_tokens(used_total),
        window: window_text,
        verdict: if pct >= WARN_AT {
            format!("auto-compact soon · {shown}% used")
        } else {
            format!("{shown}% used")
        },
        warn: pct >= WARN_AT,
        bar,
        rows,
        dim,
        age: String::new(),
        old: false,
        note: None,
    }
}

fn linked_row(tokens: u64) -> CtxRow {
    CtxRow {
        name: LINKED_ROW.into(),
        tokens: format_tokens(tokens),
        share: 1.,
        color: CREAM,
        icon: Icon::CtxView,
        items: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::ContextItem;

    fn cat(id: &str, name: &str, tokens: u64, kind: ContextKind) -> ContextCategory {
        ContextCategory {
            id: Some(id.into()),
            name: name.into(),
            tokens,
            kind,
            items: vec![],
        }
    }

    fn snap(total: u64, max: u64, categories: Vec<ContextCategory>) -> ContextUsage {
        ContextUsage {
            node_id: 1,
            captured_at: 0,
            model: "m".into(),
            total_tokens: total,
            max_tokens: max,
            auto_compact_threshold: None,
            categories: Some(categories),
        }
    }

    fn names(d: &ContextData) -> Vec<&str> {
        d.rows.iter().map(|r| r.name.as_str()).collect()
    }

    /// A CLI that gives totals only: its window and its tokens, and no made-up rows.
    #[test]
    fn a_snapshot_without_categories_is_its_totals_and_says_so() {
        let mut s = snap(20_000, 100_000, vec![]);
        s.categories = None;
        let d = context_data(Some(&s), Some(5), 0, 200_000, "m");
        assert_eq!((d.used.as_str(), d.window.as_str()), ("20k", "100k"));
        assert_eq!(d.verdict, "20% used");
        assert!(d.rows.is_empty() && d.dim.is_empty());
        assert_eq!(d.note.as_deref(), Some("The breakdown is not available."));
    }

    #[test]
    fn the_verdict_warns_from_75_percent() {
        let at = |t| context_data(Some(&snap(t, 100_000, vec![])), None, 0, 200_000, "m");
        assert_eq!(at(75_000).verdict, "auto-compact soon · 75% used");
        assert!(at(75_000).warn);
        assert_eq!(at(74_000).verdict, "74% used");
        assert!(!at(74_000).warn);
    }

    #[test]
    fn used_rows_run_biggest_first_with_linked_views_among_them_and_the_rest_dimmed() {
        let s = snap(
            20_000,
            100_000,
            vec![
                cat("free_space", "Free space", 70_000, ContextKind::Free),
                cat("skills", "Skills", 1_000, ContextKind::Used),
                cat("messages", "Messages", 9_000, ContextKind::Used),
                cat("autocompact_buffer", "Buffer", 10_000, ContextKind::Buffer),
                cat(
                    "tools_deferred",
                    "Tools (deferred)",
                    5_000,
                    ContextKind::Deferred,
                ),
            ],
        );
        let d = context_data(Some(&s), None, 2_500, 100_000, "Opus 5.5");
        assert_eq!(names(&d), ["Messages", LINKED_ROW, "Skills"]);
        assert_eq!(d.used, "22.5k", "the linked Views ride the next turn");
        assert_eq!((d.model.as_str(), d.window.as_str()), ("Opus 5.5", "100k"));
        assert_eq!(d.rows[0].share, 1.);
        assert!((d.rows[1].share - 2.5 / 9.).abs() < 1e-6);
        let dim: Vec<_> = d.dim.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            dim,
            ["Tools (deferred)", "Free", "Reserved for auto-compact"]
        );
        // The bar: a segment per used row, then free, then the hatched reserve.
        let kinds: Vec<_> = d.bar.iter().map(|b| b.kind).collect();
        assert_eq!(
            kinds,
            [
                CtxBarKind::Row(0),
                CtxBarKind::Row(1),
                CtxBarKind::Row(2),
                CtxBarKind::Free,
                CtxBarKind::Reserve
            ]
        );
        assert!((d.bar[0].frac - 0.09).abs() < 1e-6);
    }

    #[test]
    fn a_category_is_coloured_and_iconned_by_its_id_and_lists_what_is_in_it() {
        let mut skills = cat("skills", "Skills", 3_000, ContextKind::Used);
        skills.items = vec![ContextItem {
            name: "caveman".into(),
            tokens: 1_800,
        }];
        let s = snap(
            5_000,
            100_000,
            vec![
                skills,
                cat("memory_files", "Memory files", 2_000, ContextKind::Used),
            ],
        );
        let d = context_data(Some(&s), None, 0, 100_000, "m");
        assert_eq!(
            (d.rows[0].color, d.rows[0].icon),
            (CTX_SKILLS, Icon::CtxSkills)
        );
        assert_eq!(
            d.rows[0].items,
            [("caveman".to_string(), "1.8k".to_string())]
        );
        assert_eq!(
            (d.rows[1].color, d.rows[1].icon),
            (CTX_MEMORY, Icon::CtxMemory)
        );
    }

    #[test]
    fn without_a_snapshot_the_header_stands_alone_and_a_new_chat_says_so() {
        let h = context_data(None, Some(11_800), 0, 200_000, "Sonnet 5.5");
        assert_eq!((h.used.as_str(), h.window.as_str()), ("11.8k", "200k"));
        assert_eq!(h.verdict, "6% used");
        assert!(h.rows.is_empty() && h.note.as_deref() == Some("The breakdown is not available."));
        assert_eq!(h.bar[0].kind, CtxBarKind::Used);
        let none = context_data(None, None, 0, 200_000, "Sonnet 5.5");
        assert_eq!(
            (none.used.as_str(), none.verdict.as_str()),
            ("0", "no turn yet")
        );
        assert_eq!(none.bar.len(), 1);
        assert_eq!(none.bar[0].kind, CtxBarKind::Free);
    }
}
