//! The crumb's chat switcher: the chat title and its caret open a list of this
//! workspace's chats on the canvas (status dot, branch count); arrows / j k move, Enter picks,
//! Esc closes; a double click on the title renames the chat instead. Rows come from the scene,
//! so the list shows exactly the chats drawn. Pure except `list`.

use std::rc::Rc;

use clerse_theme::components as ui;
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, Window};

use crate::canvas::layout::MAIN;
use crate::canvas::scene::{Dot, Scene, TabStatus, WinId, WinKind};

type OnPick = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type OnDismiss = Rc<dyn Fn(&mut Window, &mut App)>;

/// One chat in the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The chat's window (its root node).
    pub win: WinId,
    pub title: String,
    pub branches: usize,
    pub dot: Dot,
    /// What the chat's section shows by its dot (the section's state, so "done" reads as done).
    pub state: ui::SectionState,
    pub word: String,
    /// The selection is in this chat (its window or a branch of it).
    pub current: bool,
}

/// The chats drawn on the canvas, top row first.
pub fn rows(scene: &Scene) -> Vec<Row> {
    let threads = || {
        scene
            .windows
            .iter()
            .filter(|w| w.kind == WinKind::Thread && w.section.is_some_and(|s| s >= MAIN))
    };
    let mut out: Vec<(Option<u32>, Row)> = threads()
        .filter(|w| w.is_chat())
        .map(|w| {
            let mates = || threads().filter(|o| o.section == w.section);
            let dot = match &w.status {
                TabStatus::Waiting => Dot::Waiting,
                s if s.live() => Dot::Running,
                _ => Dot::Idle,
            };
            let state = scene
                .sections
                .iter()
                .find(|s| Some(s.id) == w.section)
                .and_then(|s| s.tiled.as_ref())
                .map_or(ui::SectionState::Idle, |t| t.state);
            let row = Row {
                win: w.id,
                title: w.title.clone(),
                branches: mates().count().saturating_sub(1),
                dot,
                state,
                word: state_word(state).to_string(),
                current: mates().any(|o| Some(o.id) == scene.selected),
            };
            (w.section, row)
        })
        .collect();
    out.sort_by_key(|(s, _)| *s);
    out.into_iter().map(|(_, r)| r).collect()
}

/// The cursor after `key` in a list of `n` rows, or `None` when the key is not a move.
pub fn step(cursor: usize, n: usize, key: &str) -> Option<usize> {
    let n = n.max(1);
    match key {
        "down" | "j" => Some((cursor + 1) % n),
        "up" | "k" => Some((cursor + n - 1) % n),
        _ => None,
    }
}

fn branches(n: usize) -> String {
    match n {
        1 => "1 branch".into(),
        n => format!("{n} branches"),
    }
}

/// A chat's state in words, as the list shows it at the right of the row (UX page `STL`).
fn state_word(state: ui::SectionState) -> &'static str {
    match state {
        ui::SectionState::Working => "working",
        ui::SectionState::Waiting => "waiting on you",
        ui::SectionState::Done => "done",
        ui::SectionState::Idle => "idle",
    }
}

/// The open list: a clay panel hanging at `y` from the canvas's top edge, centred on the
/// canvas (`x`, `w`: its left edge and width). `cursor`: the row the keys are on, once they moved.
pub fn list(
    rows: &[Row],
    cursor: Option<usize>,
    (x, y, w): (f32, f32, f32),
    on_pick: OnPick,
    on_dismiss: OnDismiss,
) -> AnyElement {
    let items = rows
        .iter()
        .map(|r| ui::SwitcherRow {
            title: r.title.clone().into(),
            branches: branches(r.branches).into(),
            status: r.word.clone().into(),
            state: r.state,
            current: r.current,
        })
        .collect();
    let panel = ui::chat_switcher(items, cursor)
        .on_pick(move |i, w, cx| on_pick(i, w, cx))
        .on_dismiss(move |w, cx| on_dismiss(w, cx));
    // Centred on the canvas: a box as wide as it, the panel in the middle of it.
    gpui::div()
        .absolute()
        .left(gpui::px(x))
        .top(gpui::px(y))
        .w(gpui::px(w))
        .flex()
        .justify_center()
        .child(panel)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn steps_wrap_and_other_keys_are_not_moves() {
        assert_eq!(step(0, 3, "down"), Some(1));
        assert_eq!(step(2, 3, "j"), Some(0));
        assert_eq!(step(0, 3, "up"), Some(2));
        assert_eq!(step(0, 3, "enter"), None);
        assert_eq!(step(0, 0, "down"), Some(0));
    }

    #[test]
    fn rows_are_the_main_windows_of_chat_sections_with_their_branch_counts() {
        let mut scene = fixtures::load("canvas-1").unwrap();
        // Two chat rows: window 1 with a branch, window 9 alone; window 9 is selected.
        let mut wins = scene.windows.clone();
        wins.retain(|w| w.kind == WinKind::Thread);
        let mut a = wins[0].clone();
        a.id = 1;
        a.section = Some(MAIN);
        a.branch = Some("main".into());
        a.pane = Some(crate::chat::pane::WindowKind::Chat);
        let mut b = a.clone();
        b.id = 5;
        b.branch = Some("try".into());
        b.pane = Some(crate::chat::pane::WindowKind::Branch);
        let mut c = a.clone();
        c.id = 9;
        c.section = Some(MAIN + 1);
        c.title = "second".into();
        scene.windows = vec![c, a, b];
        scene.selected = Some(9);
        let r = rows(&scene);
        assert_eq!(r.iter().map(|r| r.win).collect::<Vec<_>>(), [1, 9]);
        assert_eq!((r[0].branches, r[1].branches), (1, 0));
        assert!(!r[0].current && r[1].current);
        assert_eq!(branches(1), "1 branch");
    }
}
