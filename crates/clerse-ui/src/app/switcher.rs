use std::rc::Rc;

use clerse_theme::components as ui;
use gpui::{AnyElement, App, IntoElement, ParentElement, Styled, Window};

use crate::canvas::layout::MAIN;
use crate::canvas::scene::{Dot, Rect, Scene, TabStatus, WinId, WinKind};
use crate::chat::side::works;
use crate::state::away::AwayChat;

type OnPick = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type OnDismiss = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub win: WinId,
    pub title: String,
    pub branches: usize,
    pub dot: Dot,
    pub state: ui::SectionState,
    pub word: String,
    pub current: bool,
}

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
                s if s.live() || w.side.helpers > 0 => Dot::Running,
                _ => Dot::Idle,
            };
            let state = scene
                .sections
                .iter()
                .find(|s| Some(s.id) == w.section)
                .and_then(|s| s.tiled.as_ref())
                .map_or(ui::SectionState::Idle, |t| t.state);
            let replies = mates().any(|o| o.status.live());
            let helpers = mates().map(|o| o.side.helpers).sum();
            let word = match state {
                ui::SectionState::Working if !replies && helpers > 0 => works(helpers),
                _ => state_word(state).to_string(),
            };
            let row = Row {
                win: w.id,
                title: w.title.clone(),
                branches: mates().count().saturating_sub(1),
                dot,
                state,
                word,
                current: mates().any(|o| Some(o.id) == scene.selected),
            };
            (w.section, row)
        })
        .collect();
    out.sort_by_key(|(s, _)| *s);
    out.into_iter().map(|(_, r)| r).collect()
}

fn closed_rows(closed: &[AwayChat]) -> impl Iterator<Item = ui::SwitcherRow> {
    closed.iter().enumerate().map(|(i, c)| ui::SwitcherRow {
        group: (i == 0).then(|| "CLOSED".into()),
        title: c.title.clone().into(),
        branches: "".into(),
        status: "".into(),
        state: ui::SectionState::Idle,
        current: false,
    })
}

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

fn state_word(state: ui::SectionState) -> &'static str {
    match state {
        ui::SectionState::Working => "working",
        ui::SectionState::Waiting => "waiting on you",
        ui::SectionState::Done => "done",
        ui::SectionState::Idle => "idle",
    }
}

pub(crate) fn list(
    rows: &[Row],
    closed: &[AwayChat],
    cursor: Option<usize>,
    at: Rect,
    on_pick: OnPick,
    on_dismiss: OnDismiss,
) -> AnyElement {
    let items = rows
        .iter()
        .map(|r| ui::SwitcherRow {
            group: None,
            title: r.title.clone().into(),
            branches: branches(r.branches).into(),
            status: r.word.clone().into(),
            state: r.state,
            current: r.current,
        })
        .chain(closed_rows(closed))
        .collect();
    let panel = ui::chat_switcher(items, cursor, at.h)
        .on_pick(move |i, w, cx| on_pick(i, w, cx))
        .on_dismiss(move |w, cx| on_dismiss(w, cx));
    gpui::div()
        .absolute()
        .left(gpui::px(at.x))
        .top(gpui::px(at.y))
        .w(gpui::px(at.w))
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
