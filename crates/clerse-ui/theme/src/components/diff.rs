//! Diff parts: lines, columns, split and stacked views, previews.

use super::*;
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, InteractiveElement, IntoElement, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
};

/// How a diff line changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Context,
    Added,
    Removed,
    /// The "n unchanged lines" row between two hunks (UX page `.dv-sep`).
    Gap,
}

/// A numbered diff line.
pub struct DiffLine {
    pub n: u32,
    /// A context line's number in the new file, where it differs from `n`.
    pub new_n: Option<u32>,
    pub text: SharedString,
    pub kind: DiffKind,
    /// The text cut into coloured runs; empty draws it plain.
    pub runs: Vec<CodeRun>,
}

pub fn diff_line(n: u32, text: impl Into<SharedString>, kind: DiffKind) -> DiffLine {
    DiffLine {
        n,
        new_n: None,
        text: text.into(),
        kind,
        runs: Vec::new(),
    }
}

/// One numbered diff line: tinted when added or removed.
fn diff_line_row(l: DiffLine, pl: f32, num_w: f32, gap: f32) -> Div {
    let (bg, c) = match l.kind {
        DiffKind::Context => (None, TEXT_SECONDARY),
        DiffKind::Gap => (Some(DIFF_GAP_BG), DIFF_GAP_INK),
        DiffKind::Added => (Some(DIFF_ADDED_BG), SUCCESS),
        DiffKind::Removed => (Some(DIFF_REMOVED_BG), DANGER),
    };
    let num = mono(TYPE_MONO_DIFF, TEXT_FAINT).w(u(num_w));
    let r = mono(TYPE_MONO_DIFF, c)
        .h(u(20.))
        .flex_none()
        .pl(u(pl))
        .pr(u(8.))
        .flex()
        .items_center()
        .gap(u(gap))
        .child(num.child(SharedString::from(l.n.to_string())))
        .child(SharedString::from(l.text.replace(' ', "\u{a0}")));
    match bg {
        Some(b) => r.bg(color(b)),
        None => r,
    }
}

/// One side of a diff: its head word ("before" / "after") over numbered lines.
fn diff_column(head: &str, rows: Vec<DiffLine>) -> Div {
    let rows = rows.into_iter().map(|l| diff_line_row(l, 8., 18., 10.));
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_col()
        .pt(u(8.))
        .pb(u(6.))
        .child(
            mono(TYPE_MONO_TINY, TEXT_FAINT)
                .h(u(26.))
                .flex_none()
                .px(u(10.))
                .flex()
                .items_center()
                .child(SharedString::from(head.to_string())),
        )
        .children(rows)
}

/// Before / after diff body: two columns, line numbers, added and removed row tints.
pub fn diff_block(before: Vec<DiffLine>, after: Vec<DiffLine>) -> Div {
    div()
        .w_full()
        .flex()
        .child(diff_column("before", before))
        .child(div().w(gpui::px(1.)).bg(color(WINDOW_HAIRLINE)))
        .child(diff_column("after", after))
}

/// The diff lines inside a permission card (UX page `.tperm-diff`): a dark well, no outline, each
/// line a 22 px sign column (`+` green, `−` red, tinted rows) and its text in 12 px mono,
/// syntax-coloured when the line has `runs`. The user decides by them, so a long line wraps
/// (`pre-wrap`); `more`: the [`diff_more`] line, if some were left out.
pub fn diff_preview(rows: Vec<DiffLine>, more: Option<AnyElement>) -> Div {
    let row = |l: DiffLine| {
        let text = if l.runs.is_empty() {
            SharedString::from(l.text.replace(' ', "\u{a0}")).into_any_element()
        } else {
            code_text(&l.runs, 0.).into_any_element()
        };
        let (sign, ink, bg) = match l.kind {
            DiffKind::Added => ("+", PERM_DIFF_ADD, Some(color_a(PERM_DIFF_ADD_BG))),
            DiffKind::Removed => ("\u{2212}", PERM_DIFF_DEL, Some(color_a(PERM_DIFF_DEL_BG))),
            DiffKind::Context => ("", TEXT_FAINT, None),
            DiffKind::Gap => ("", DIFF_GAP_INK, Some(color(DIFF_GAP_BG))),
        };
        // 12 px / 1.55 (UX page `.tperm-diff`): on each cell, as `mono` sets its own height.
        let r = div()
            .w_full()
            .flex()
            .child(
                mono(TYPE_PERM_DIFF, ink)
                    .line_height(gpui::relative(1.55))
                    .flex_none()
                    .w(u(22.))
                    .flex()
                    .justify_center()
                    .child(sign),
            )
            .child(
                mono(TYPE_PERM_DIFF, PERM_CARD_TEXT)
                    .line_height(gpui::relative(1.55))
                    .flex_1()
                    .min_w_0()
                    .pr(u(8.))
                    .whitespace_normal()
                    .child(text),
            );
        match bg {
            Some(b) => r.bg(b),
            None => r,
        }
    };
    div()
        .w_full()
        .flex()
        .flex_col()
        .mt(u(2.))
        .mb(u(8.))
        .py(u(6.))
        .rounded(u(8.))
        .bg(color(PERM_DIFF_BG))
        .overflow_hidden()
        .children(rows.into_iter().map(row))
        .children(more)
}

/// "… N more lines" under a card's diff: a click shows them in place.
pub fn diff_more(
    id: impl Into<ElementId>,
    n: usize,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let s = if n == 1 { "" } else { "s" };
    mono(TYPE_PERM_MORE, PERM_DIFF_MORE)
        .id(id)
        .pt(u(3.))
        .px(u(22.))
        .cursor_pointer()
        .hover(|d| d.text_color(color(PERM_CARD_TEXT)))
        .on_click(on_click)
        .child(SharedString::from(format!("\u{2026} {n} more line{s}")))
}

/// `path` cut from its start to at most `max` characters (the page truncates a path from the
/// left, so the file name stays).
pub fn path_tail(path: &str, max: usize) -> String {
    let n = path.chars().count();
    if n <= max {
        return path.to_string();
    }
    let keep = max.saturating_sub(1);
    let tail: String = path.chars().skip(n - keep).collect();
    format!("\u{2026}{tail}")
}

/// A unified diff's head (`.dv-head`): the file path, a "new file" badge for a whole new file,
/// the `+added −removed` counts and "hunk 1 of n" at the right. `width` is the card's, which
/// says how much of the path fits.
pub fn diff_head(
    path: &str,
    width: f32,
    new_file: bool,
    added: usize,
    removed: usize,
    hunks: usize,
) -> Div {
    let count = |c: u32, t: String| {
        mono(TYPE_MONO_SMALL, c)
            .flex_none()
            .child(SharedString::from(t))
    };
    let added = format!("+{added}");
    let removed = format!("\u{2212}{removed}");
    let nav = format!("hunk 1 of {}", hunks.max(1));
    // Everything after the path, in mono characters, and the gaps and padding between.
    let taken = [&added, &removed, &nav]
        .map(|t| t.chars().count())
        .iter()
        .sum::<usize>()
        + 1
        + if new_file { "new file".len() + 2 } else { 0 };
    let gaps = if new_file { 3. } else { 2. } * DIFF_HEAD_GAP + 14. + 10.;
    let room = (width - gaps) / (TYPE_MONO_SMALL * MONO_ADVANCE) - taken as f32;
    mono(TYPE_MONO_SMALL, CODE_TEXT)
        .flex_none()
        .w_full()
        .pl(u(14.))
        .pr(u(10.))
        .py(u(9.))
        .gap(u(DIFF_HEAD_GAP))
        .flex()
        .items_center()
        .border_b_1()
        .border_color(color(WINDOW_HAIRLINE))
        .child(
            mono(TYPE_MONO_SMALL, CODE_TEXT)
                .flex_none()
                .child(SharedString::from(path_tail(path, room.max(8.) as usize))),
        )
        .children(new_file.then(|| {
            mono(TYPE_MONO_SMALL, SUCCESS)
                .flex_none()
                .px(u(7.))
                .py(u(1.))
                .rounded(u(9.))
                .bg(color_a(DIFF_BADGE_BG))
                .child("new file")
        }))
        // One group, a space apart (`.dv-c`).
        .child(
            div()
                .flex_none()
                .flex()
                .gap(u(TYPE_MONO_SMALL * MONO_ADVANCE))
                .child(count(SUCCESS, added))
                .child(count(DANGER, removed)),
        )
        .child(
            mono(TYPE_MONO_SMALL, TEXT_HINT)
                .flex_none()
                .ml_auto()
                .child(SharedString::from(nav)),
        )
}

/// A note over a diff's rows (`.dv-ban`): an inset card, red when the edit failed (`bad`),
/// neutral when the user rejected it.
pub fn diff_banner(text: &str, bad: bool) -> Div {
    let (bg, ink) = if bad {
        (color_a(DIFF_BANNER_BAD_A), DIFF_BANNER_BAD_INK)
    } else {
        (color(DIFF_BANNER_BG), CODE_TEXT)
    };
    div()
        .flex_none()
        .mx(u(12.))
        .mt(u(10.))
        .mb(u(2.))
        .px(u(11.))
        .py(u(8.))
        .rounded(u(8.))
        .bg(bg)
        .font_family(ui_font())
        .text_size(u(12.5))
        .line_height(gpui::relative(1.45))
        .text_color(color(ink))
        .whitespace_normal()
        .child(SharedString::from(text.to_string()))
}

type Pair = (Option<DiffLine>, Option<DiffLine>);

/// Pairs an edit's rows for two columns: each removed run sits beside the added run after it,
/// the shorter side gets `None`; context lines sit on both sides.
pub fn pair_rows(rows: Vec<DiffLine>) -> Vec<Pair> {
    fn flush(out: &mut Vec<Pair>, del: &mut Vec<DiffLine>, add: &mut Vec<DiffLine>) {
        let (mut d, mut a) = (
            std::mem::take(del).into_iter(),
            std::mem::take(add).into_iter(),
        );
        loop {
            let (l, r) = (d.next(), a.next());
            if l.is_none() && r.is_none() {
                break;
            }
            out.push((l, r));
        }
    }
    let (mut out, mut del, mut add) = (vec![], vec![], vec![]);
    for l in rows {
        match l.kind {
            // A removed line after an added one starts the next run.
            DiffKind::Removed => {
                if !add.is_empty() {
                    flush(&mut out, &mut del, &mut add);
                }
                del.push(l);
            }
            DiffKind::Added => add.push(l),
            DiffKind::Context => {
                flush(&mut out, &mut del, &mut add);
                let n = l.new_n.unwrap_or(l.n);
                let r = diff_line(n, l.text.clone(), DiffKind::Context);
                out.push((Some(l), Some(r)));
            }
            DiffKind::Gap => {
                flush(&mut out, &mut del, &mut add);
                out.push((Some(l), None));
            }
        }
    }
    flush(&mut out, &mut del, &mut add);
    out
}

/// The separator row between two hunks.
fn diff_gap(text: SharedString) -> Div {
    mono(TYPE_DIFF_GAP, DIFF_GAP_INK)
        .w_full()
        .flex_none()
        .my(u(6.))
        .px(u(14.))
        .py(u(3.))
        .bg(color(DIFF_GAP_BG))
        .child(text)
}

/// One half of a split row: number column (right-aligned, fills its 40 px), then the code,
/// which wraps; a hatched blank where this side has no line.
fn diff_half(l: Option<DiffLine>) -> Div {
    let half = div().flex_1().min_w_0().flex().items_start();
    let Some(l) = l else {
        return half.bg(gpui::pattern_slash(color_a(DIFF_NIL_STRIPE), 1., 6.));
    };
    let bg = match l.kind {
        DiffKind::Context => None,
        DiffKind::Gap => Some(color(DIFF_GAP_BG)),
        DiffKind::Added => Some(color_a(DIFF_CARD_ADD_A)),
        DiffKind::Removed => Some(color_a(DIFF_CARD_DEL_A)),
    };
    let runs = if l.runs.is_empty() {
        vec![CodeRun::new(l.text.clone(), CODE_TEXT)]
    } else {
        l.runs
    };
    let fade = if l.kind == DiffKind::Removed {
        DIFF_DEL_FADE
    } else {
        0.
    };
    let cell = |c: u32| mono(CODE_SIZE, c).line_height(gpui::relative(CODE_LINE));
    let half = half
        .child(
            cell(TEXT_FAINT)
                .w(u(DIFF_NUM_W))
                .flex_none()
                .pr(u(DIFF_CODE_PAD))
                .flex()
                .justify_end()
                .child(SharedString::from(l.n.to_string())),
        )
        .child(
            cell(CODE_TEXT)
                .flex_1()
                .min_w_0()
                .pl(u(DIFF_CODE_PAD))
                .pr(u(DIFF_CODE_PAD_R))
                .whitespace_normal()
                .child(code_text(&runs, fade)),
        );
    match bg {
        Some(b) => half.bg(b),
        None => half,
    }
}

/// The rows of an edit side by side (canvas): old left, new right, rows edge to edge, no divider.
pub fn diff_split(rows: Vec<DiffLine>) -> Vec<Div> {
    pair_rows(rows)
        .into_iter()
        .map(|(l, r)| {
            if let Some(gap) = l.as_ref().filter(|l| l.kind == DiffKind::Gap) {
                return diff_gap(gap.text.clone());
            }
            div()
                .w_full()
                .flex_none()
                .flex()
                .child(diff_half(l))
                .child(diff_half(r))
        })
        .collect()
}

/// The rows of an edit for one column: each removed line, then the added line it sits beside in
/// two (UX page `.tview.narrow .dl2`), an unchanged line once.
fn stacked_rows(rows: Vec<DiffLine>) -> impl Iterator<Item = DiffLine> {
    let once = |r: &DiffLine| r.kind != DiffKind::Context;
    (pair_rows(rows).into_iter()).flat_map(move |(l, r)| l.into_iter().chain(r.filter(once)))
}

/// The rows of an edit stacked (a narrow View): one full-width row each.
pub fn diff_stacked(rows: Vec<DiffLine>) -> Vec<Div> {
    stacked_rows(rows)
        .map(|l| {
            if l.kind == DiffKind::Gap {
                return diff_gap(l.text);
            }
            div().w_full().flex_none().flex().child(diff_half(Some(l)))
        })
        .collect()
}

#[cfg(test)]
mod split_tests {
    use super::*;

    fn l(n: u32, k: DiffKind) -> DiffLine {
        diff_line(n, "x", k)
    }

    #[test]
    fn a_long_path_keeps_its_end() {
        assert_eq!(path_tail("src/views/input.rs", 40), "src/views/input.rs");
        assert_eq!(path_tail("src/views/input.rs", 9), "\u{2026}input.rs");
    }

    #[test]
    fn removed_run_pairs_with_the_added_run_after_it() {
        use DiffKind::*;
        let rows = vec![
            l(1, Removed),
            l(2, Removed),
            l(3, Removed),
            l(1, Added),
            l(2, Added),
        ];
        let p = pair_rows(rows);
        let shape: Vec<_> = p.iter().map(|(a, b)| (a.is_some(), b.is_some())).collect();
        assert_eq!(shape, [(true, true), (true, true), (true, false)]);
        // In one column the pairs stay together.
        let rows = [
            l(1, Context),
            l(2, Removed),
            l(3, Removed),
            l(2, Added),
            l(4, Context),
        ];
        let order: Vec<_> = stacked_rows(rows.into()).map(|r| (r.n, r.kind)).collect();
        let want = [
            (1, Context),
            (2, Removed),
            (2, Added),
            (3, Removed),
            (4, Context),
        ];
        assert_eq!(order, want);
        // Pure addition: blank old side.
        let p = pair_rows(vec![l(1, Added)]);
        assert!(p[0].0.is_none() && p[0].1.is_some());
    }
}
