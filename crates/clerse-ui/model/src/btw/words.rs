use clerse_protocol::{Aside, AsideId, NodeStatus};
use clerse_theme::components as ui;
use clerse_theme::sprig::{Piece, plain_words};

use crate::markdown::{Block, Inline};

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryRow {
    pub id: AsideId,
    pub question: String,
    pub answer: String,
    pub failed: bool,
    pub age: String,
    pub has_branch: bool,
    pub done: bool,
}

pub fn is_drawing(b: &Block) -> bool {
    matches!(b, Block::CodeBlock { lang, .. } if ui::is_figure(lang.as_deref()))
}

pub fn history_rows(asides: &[&Aside], now: i64) -> Vec<HistoryRow> {
    asides
        .iter()
        .map(|a| HistoryRow {
            id: a.id,
            question: a.question.clone(),
            answer: match a.status {
                NodeStatus::Error => a.content.error.clone().unwrap_or("failed".into()),
                _ if a.content.text.is_empty() => "answering…".into(),
                _ => a.content.text.clone(),
            },
            failed: a.status == NodeStatus::Error,
            age: crate::derive::relative_time(a.created_at, now),
            has_branch: a.branch_node_id.is_some(),
            done: a.status == NodeStatus::Done,
        })
        .collect()
}

fn first_line(s: &str, max: usize) -> String {
    let shown = crate::terminal_text::shown(s);
    let line = shown
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    if line.chars().count() <= max {
        line.to_owned()
    } else {
        let cut: String = line.chars().take(max.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    }
}

pub fn pinned_name(question: &str) -> String {
    first_line(&plain_words(question), 40)
}

pub fn answer_blocks(text: &str, plain: bool, streaming: bool) -> Vec<Block> {
    let text = crate::terminal_text::shown(text);
    if plain {
        vec![Block::Paragraph(vec![Inline::plain(text)])]
    } else {
        crate::markdown::parse(&text, streaming)
    }
}

pub fn answer_line(r: &HistoryRow) -> String {
    answer_start(&r.answer, r.failed, 80)
}

pub(crate) fn answer_start(answer: &str, plain: bool, max: usize) -> String {
    let cut = answer.char_indices().nth(max * 25);
    let start = &answer[..cut.map_or(answer.len(), |(i, _)| i)];
    let blocks = answer_blocks(start, plain, true);
    let line = (blocks.iter())
        .map(|b| match b {
            b if is_drawing(b) => String::new(),
            Block::CodeBlock { text, .. }
            | Block::Formula(text)
            | Block::Sprig(Piece { source: text, .. }) => text.clone(),
            _ if plain => ui::block_text(b),
            _ => ui::block_text(b).replace('\n', " "),
        })
        .find(|t| !t.trim().is_empty());
    let instead = match blocks.iter().any(is_drawing) {
        true => "a figure",
        false => start,
    };
    first_line(line.as_deref().unwrap_or(instead), max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests;

    fn aside(id: i64, node: i64) -> Aside {
        Aside {
            created_at: 0,
            ..tests::aside(id, Some(node), NodeStatus::Done)
        }
    }

    #[test]
    fn history_rows_say_what_an_unanswered_or_failed_btw_has_instead_of_an_answer() {
        let mut waiting = aside(1, 2);
        waiting.status = NodeStatus::Streaming;
        let mut failed = aside(2, 2);
        failed.status = NodeStatus::Error;
        failed.content.error = Some("no quota".into());
        let mut done = aside(3, 2);
        done.content.text = "Because.".into();
        done.branch_node_id = Some(9);
        let rows = history_rows(&[&waiting, &failed, &done], 60_000);
        let seen: Vec<_> = rows
            .iter()
            .map(|r| (r.answer.as_str(), r.done, r.has_branch))
            .collect();
        assert_eq!(
            seen,
            [
                ("answering…", false, false),
                ("no quota", false, false),
                ("Because.", true, true)
            ]
        );
        assert_eq!(rows[0].age, "1 min ago");
    }

    #[test]
    fn an_answer_is_drawn_as_markdown_and_its_shut_row_has_no_signs() {
        let row = |text: &str, failed: bool| {
            let mut a = aside(1, 2);
            if failed {
                a.status = NodeStatus::Error;
                a.content.error = Some(text.into());
            } else {
                a.content.text = text.into();
            }
            history_rows(&[&a], 0).remove(0)
        };
        for (text, line) in [
            (
                "The `Mutex` is **shared**.\nMore.",
                "The Mutex is shared. More.",
            ),
            ("## Why\n\nBecause.", "Why"),
            ("- `one`\n- two", "one"),
            ("```rust\nlet a = 1;\n```", "let a = 1;"),
            ("See [the docs](https://x.y).", "See the docs."),
            ("| a | b |\n|---|---|\n| 1 | 2 |", "a b"),
            ("---\n\nAfter the rule", "After the rule"),
            ("2 * 3 * 4", "2 * 3 * 4"),
        ] {
            assert_eq!(answer_line(&row(text, false)), line, "{text}");
        }
        assert_eq!(
            answer_line(&row("no `x` __here__", true)),
            "no `x` __here__"
        );
        let long = format!("**{}**", "ab ".repeat(2000));
        let line = answer_line(&row(&long, false));
        assert!(!line.contains('*') && line.chars().count() <= 80, "{line}");
        let code = Inline::plain("Mutex").code();
        assert_eq!(
            answer_blocks("`Mutex`", false, false),
            [Block::Paragraph(vec![code])]
        );
        let raw = Inline::plain("`Mutex`");
        assert_eq!(
            answer_blocks("`Mutex`", true, false),
            [Block::Paragraph(vec![raw])]
        );
    }
}
