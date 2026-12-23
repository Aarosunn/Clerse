//! btw: impls on the workbench. The btw panel is a left popup (`.cside`): it grows
//! out of the chat's left edge (opened from `+` > btw, `B`, or the left radial's clock) and has
//! two modes, the ask box and the history list. The question is answered at once by `aside.ask`,
//! nothing goes into the chat, the daemon keeps every answer. Closing (x, Esc) only hides the
//! panel. "Pin to View" makes a note View (`view.create`).
//!
//! The history is the panel's list mode (the clock in its head toggles it): this window's past
//! btws, newest first (`window_asides`: a branch also lists its parent's up to the turn it forked
//! from). A row opens in place, one at a time, with Pin as note / Turn into branch / Delete.
//! Delete has no confirm (`u` restores, `Model::delete_aside`).
//!
//! The model says which popup is open and in which mode (`Model::left_popup`); `Panel` keeps what
//! the model cannot (the window it hangs from, the text box, what was asked) and lives exactly as
//! long as the model has the btw popup open (`sync_btw_panel`).
//!
//! The panel has its own `TextInput` (the second live text box beside the composer's): while it
//! has the focus the model stays in Normal mode, so `after_model` never pulls the focus to the
//! composer, and `on_key` leaves its keys alone (`btw_focused`).

use crate::state::IdMap;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use clerse_protocol::{
    Aside, AsideId, Call, Node, NodeId, NodeStatus, Role, ViewItem, ViewKind, ViewState,
};
use clerse_theme::components::{self as ui, BtwAction, RingHandler};
use clerse_theme::motion::FLASH_MS;
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Subscription, Window, div,
};

use crate::app::workbench::{FlashAt, Workbench};
use crate::canvas::scene::{Rect, WinId, WinKind};
use crate::chat::input::Submitted;
use crate::chat::live::unix_ms;
use crate::chat::note_editor::{NoteEditor, btw_box};
use crate::markdown::{Block, Inline};
use crate::popups::after_close;
use crate::state::BtwMode;

/// The open btw panel.
pub(crate) struct Panel {
    /// The thread window it grows out of.
    pub win: WinId,
    pub input: Entity<NoteEditor>,
    /// What was asked from here (the node and the question): the answer is the newest aside
    /// that matches. `None` while the box is still open for typing.
    pub asked: Option<(NodeId, String)>,
    /// Keys the shell's open animation: a new opening restarts it.
    serial: usize,
    /// The mode it showed last: what it goes on showing while it closes.
    mode: BtwMode,
    _sub: Subscription,
}

/// A history row as drawn: what the list shows of one btw.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryRow {
    pub id: AsideId,
    pub question: String,
    /// The whole answer, or what stands in for it while there is none.
    pub answer: String,
    /// `answer` is what went wrong: not markdown.
    pub failed: bool,
    pub age: String,
    pub has_branch: bool,
    pub done: bool,
}

/// The `canvas-btw` dev fixture: the history list over fixed rows (it has no model).
struct Fixture {
    open: Option<AsideId>,
    rows: Vec<HistoryRow>,
}

#[derive(Default)]
pub(crate) struct Btw {
    pub panel: Option<Panel>,
    /// The panel just closed, drawn until the shell's wipe is over. It takes no keys.
    leaving: Option<Panel>,
    serial: usize,
    fixture: Option<Fixture>,
    /// What was typed in the box of a panel that closed without asking it, per window.
    pub unsent: HashMap<WinId, String>,
}

impl Btw {
    /// The question typed in the open panel and not asked, with its window.
    pub(crate) fn typed(&self, cx: &App) -> Option<(WinId, String)> {
        let p = self.panel.as_ref().filter(|p| p.asked.is_none())?;
        let text = p.input.read(cx).text();
        (!text.trim().is_empty()).then(|| (p.win, text.to_string()))
    }

    /// Whether a panel is drawn at all (open or still closing).
    #[cfg(test)]
    pub(crate) fn is_drawn(&self) -> bool {
        self.panel.is_some() || self.leaving.is_some()
    }
}

// ---------------------------------------------------------------- pure

/// The chat (root node) `id` belongs to: its first message's first attempt
/// ([`crate::state::Model::root_of`]); `id` itself when it is not loaded.
pub(crate) fn root_of(model: &crate::state::Model, id: NodeId) -> NodeId {
    model.root_of(id).unwrap_or(id)
}

/// The btws window `win` lists, newest first (artifact `btwFor`, owner 2026-12-07: inherit +
/// own). A chat lists the btws asked in it. A branch also lists its parent's, up to the turn it
/// forked from: those asked about a node on the path from the chat's root to the fork node,
/// whichever window that node is in. A btw asked in the parent after the fork stays out.
pub(crate) fn window_asides<'a>(
    nodes: &[Node],
    win_of_node: &IdMap<NodeId, WinId>,
    asides: &'a [Aside],
    win: WinId,
) -> Vec<&'a Aside> {
    let parent_of = |id: NodeId| nodes.iter().find(|n| n.id == id).and_then(|n| n.parent_id);
    // A window's head is its first node; a branch's head hangs from the fork node.
    let mut inherited = HashSet::new();
    let mut at = parent_of(win as NodeId);
    while let Some(id) = at {
        inherited.insert(id);
        at = parent_of(id);
    }
    let mut v: Vec<&Aside> = asides
        .iter()
        .filter(|a| {
            a.node_id
                .is_some_and(|n| win_of_node.get(&n) == Some(&win) || inherited.contains(&n))
        })
        .collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.id));
    v
}

/// The history rows of `asides` (already in list order), ages as of `now`.
pub(crate) fn history_rows(asides: &[&Aside], now: i64) -> Vec<HistoryRow> {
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

/// The message a ring action or a btw in window `win` is about: the selection when it is in
/// that window, else the window's newest reply (its newest node if it has no reply yet).
pub(crate) fn pick_node(
    nodes: &[Node],
    win_of_node: &IdMap<NodeId, WinId>,
    selected: Option<NodeId>,
    win: WinId,
) -> Option<NodeId> {
    if let Some(s) = selected.filter(|s| win_of_node.get(s) == Some(&win)) {
        return Some(s);
    }
    let mine = || {
        nodes
            .iter()
            .filter(|n| win_of_node.get(&n.id) == Some(&win))
    };
    mine()
        .filter(|n| n.role == Role::Assistant)
        .map(|n| n.id)
        .max()
        .or_else(|| mine().map(|n| n.id).max())
}

/// The first line of `s`, at most `max` characters (an ellipsis when cut).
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

/// The name of a note pinned from a btw that asked `question`.
pub(crate) fn pinned_name(question: &str) -> String {
    first_line(question, 40)
}

/// An answer as it is drawn: markdown, or (`plain`) the words as they are.
fn answer_blocks(text: &str, plain: bool, streaming: bool) -> Vec<Block> {
    let text = crate::terminal_text::shown(text);
    if plain {
        vec![Block::Paragraph(vec![Inline::plain(text)])]
    } else {
        crate::markdown::parse(&text, streaming)
    }
}

/// The first line of an answer, for the row that is shut: its words without the markdown signs.
fn answer_line(r: &HistoryRow) -> String {
    answer_start(&r.answer, r.failed, 80)
}

/// The words of the first line of an answer, at most `max` characters. `plain`: it has no markdown.
pub(crate) fn answer_start(answer: &str, plain: bool, max: usize) -> String {
    // Far more than `max`, whatever signs and links are between the words.
    let cut = answer.char_indices().nth(max * 25);
    let start = &answer[..cut.map_or(answer.len(), |(i, _)| i)];
    let line = (answer_blocks(start, plain, true).iter())
        .map(ui::block_text)
        .find(|t| !t.trim().is_empty());
    first_line(line.as_deref().unwrap_or(start), max)
}

/// The note "Pin to View" makes: the question as its title, question and answer as text.
pub(crate) fn pin_item(a: &Aside) -> ViewItem {
    ViewItem {
        kind: ViewKind::Note,
        title: pinned_name(&a.question),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(format!("{}\n\n{}", a.question, a.content.text)),
        media_type: None,
        data: None,
    }
}

/// The text of an empty history list: a chat's, or a branch's own.
fn empty_text(branch: bool) -> &'static str {
    if branch {
        "No btw yet in this branch. The clock above asks one on the side."
    } else {
        "No btw yet in this chat. + > btw asks one on the side."
    }
}

/// Absolute box at a world point, in rems (it zooms with the canvas).
fn at(x: f32, y: f32) -> gpui::Div {
    div().absolute().left(u(x)).top(u(y))
}

fn handler(
    this: gpui::WeakEntity<Workbench>,
    f: impl Fn(&mut Workbench, &mut Window, &mut Context<Workbench>) + 'static,
) -> RingHandler {
    Rc::new(move |w: &mut Window, cx: &mut App| {
        this.update(cx, |t, cx| {
            f(t, w, cx);
            cx.notify();
        })
        .ok();
    })
}

// ---------------------------------------------------------------- actions

impl Workbench {
    /// The btw panel's text box has the focus and is on screen (the panel is drawn on the
    /// canvas only: under the Hub the keys are the Hub's).
    pub(crate) fn btw_focused(&self, window: &Window, cx: &App) -> bool {
        self.on_canvas()
            && self.btw_mode() == Some(BtwMode::Ask)
            && (self.btw.panel.as_ref()).is_some_and(|p| p.input.read(cx).focus.is_focused(window))
    }

    /// The open panel's mode (the model's).
    pub(crate) fn btw_mode(&self) -> Option<BtwMode> {
        self.live_ref().and_then(|l| l.model.btw_mode())
    }

    /// Open the btw panel on the selected chat or branch window (`+` > btw, `B`).
    pub(crate) fn open_btw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(win) = self.scene.selected.filter(|w| self.is_thread(*w)) else {
            if let Some(l) = self.live_mut() {
                l.model.status = "select a chat to ask about".into();
                l.dirty = true;
            }
            return cx.notify();
        };
        self.open_btw_on(win, window, cx);
    }

    pub(crate) fn open_btw_on(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        if self.refuses_btw(win, cx) {
            return;
        }
        self.open_panel(win, BtwMode::Ask, window, cx);
        if self.btw.panel.is_none() {
            return;
        }
        if let Some(l) = self.live_mut() {
            l.model.status = "btw: answered now, not added to the chat".into();
            l.dirty = true;
        }
    }

    /// Whether the CLI of window `win`'s chat answers no side questions; then the status line says so.
    fn refuses_btw(&mut self, win: WinId, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.live_mut() else {
            return false;
        };
        let node = pick_node(&l.model.nodes, &l.win_of_node, l.model.selected, win);
        let why = node.and_then(|n| l.model.lacks(n, crate::derive::Lack::Asides));
        let refuses = why.is_some();
        if let Some(why) = why {
            l.model.notice(why);
            l.dirty = true;
            cx.notify();
        }
        refuses
    }

    /// `C.openBtwHistory`, the one entry point (the left radial's clock, `ctrl-b`): the panel
    /// showing this window's history closes; otherwise it opens on this window, or switches to
    /// the list.
    pub(crate) fn toggle_btw_history(
        &mut self,
        win: WinId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let here = self.btw.panel.as_ref().is_some_and(|p| p.win == win);
        match self.btw_mode() {
            Some(BtwMode::History { .. }) if here => self.close_btw(window, cx),
            Some(BtwMode::Ask) if here => self.toggle_btw_mode(window, cx),
            _ => self.open_panel(win, BtwMode::History { open: None }, window, cx),
        }
    }

    /// Open the panel on `win` in `mode`, a fresh one (a different window's box and answer do
    /// not carry over). It takes the spot of the Views list, and slides a cut-off canvas right.
    pub(crate) fn open_panel(
        &mut self,
        win: WinId,
        mode: BtwMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.live_ref().is_none() {
            return;
        }
        // The box takes the keys in Normal mode: leave the composer first.
        self.leave_box(window, cx);
        let input = cx
            .new(|cx| NoteEditor::composer("Ask something about this chat", btw_box(), window, cx));
        self.btw.unsent.extend(self.btw.typed(cx));
        if let Some(text) = self.btw.unsent.remove(&win) {
            input.update(cx, |i, _| i.fill(text));
        }
        cx.observe(&input, |t, _, _| t.kept.changed = true).detach();
        let sub = cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
            t.ask_btw(e.0.clone(), w, cx)
        });
        self.btw.serial += 1;
        self.btw.leaving = None;
        self.btw.panel = Some(Panel {
            win,
            input,
            asked: None,
            serial: self.btw.serial,
            mode,
            _sub: sub,
        });
        self.focus_btw_mode(mode, window, cx);
        if let Some(l) = self.live_mut() {
            l.model.open_btw(mode);
        }
        self.pan_for_left_popup(win);
        cx.notify();
    }

    /// The box takes the keys in the ask mode; the list leaves them to the canvas.
    fn focus_btw_mode(&mut self, mode: BtwMode, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match (&self.btw.panel, mode) {
            (Some(p), BtwMode::Ask) if p.asked.is_none() => p.input.read(cx).focus.clone(),
            _ => self.focus.clone(),
        };
        window.focus(&focus);
    }

    /// The clock in the panel's head: the box and the history list take turns.
    pub(crate) fn toggle_btw_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let to_box = matches!(self.btw_mode(), Some(BtwMode::History { .. }));
        if to_box
            && let Some(win) = self.btw.panel.as_ref().map(|p| p.win)
            && self.refuses_btw(win, cx)
        {
            return;
        }
        let Some(l) = self.live_mut() else {
            return;
        };
        l.model.toggle_btw_history();
        l.dirty = true;
        if let Some(mode) = l.model.btw_mode() {
            self.focus_btw_mode(mode, window, cx);
        }
        cx.notify();
    }

    /// Keep the panel and the model's left popup in step, every frame: the panel goes when
    /// another popup took the spot, the project changed, or its window left the canvas (a closed
    /// chat, a deleted branch).
    pub(crate) fn sync_btw_panel(&mut self, cx: &mut Context<Self>) {
        let mode = self.btw_mode();
        let Some(p) = &mut self.btw.panel else {
            return;
        };
        p.mode = mode.unwrap_or(p.mode);
        let gone = !self.scene.windows.iter().any(|w| w.id == p.win);
        if gone
            && self.btw_mode().is_some()
            && let Some(l) = self.live_mut()
        {
            l.model.close_left_popup();
        }
        if gone || self.btw_mode().is_none() {
            self.drop_btw_panel(cx);
        }
    }

    /// The panel is shut: it stays drawn while its wipe closes, then goes.
    fn drop_btw_panel(&mut self, cx: &mut Context<Self>) {
        self.btw.unsent.extend(self.btw.typed(cx));
        let Some(p) = self.btw.panel.take() else {
            return;
        };
        let serial = p.serial;
        self.btw.leaving = Some(p);
        after_close(cx, move |t| {
            if t.btw.leaving.as_ref().is_some_and(|p| p.serial == serial) {
                t.btw.leaving = None;
            }
        });
    }

    /// A refused btw (`busy` at three running, model check): back into the panel's box when the
    /// panel asked it (it shows the box again, not "asking…"), else into the composer it came
    /// from. Nothing lands in the chat's composer from the panel.
    pub(crate) fn return_refused_asks(&mut self, cx: &mut Context<Self>) {
        let asks = (self.live_mut()).map(|l| std::mem::take(&mut l.model.refused_asks));
        for ask in asks.unwrap_or_default() {
            self.return_ask(ask, cx);
        }
    }

    fn return_ask(&mut self, (node, q): (NodeId, String), cx: &mut Context<Self>) {
        match &mut self.btw.panel {
            Some(p) if p.asked.as_ref() == Some(&(node, q.clone())) => {
                p.asked = None;
                p.input.update(cx, |i, _| i.fill(q));
            }
            _ => {
                if let Some(l) = self.live_mut() {
                    l.model.returned.push((node, q.as_str().into()));
                }
                self.take_returned(cx);
            }
        }
    }

    /// x / Esc: hide the panel (the answer is kept by the daemon).
    pub(crate) fn close_btw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.model.close_left_popup();
            l.dirty = true;
        }
        self.drop_btw_panel(cx);
        self.btw.fixture = None;
        window.focus(&self.focus);
        cx.notify();
    }

    /// Enter in the panel's box: ask the question about the window's picked (or newest) reply.
    fn ask_btw(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let q = text.trim().to_owned();
        let Some(win) = self.btw.panel.as_ref().map(|p| p.win) else {
            return;
        };
        if q.is_empty() {
            return;
        }
        let Some(node) = self
            .live_ref()
            .and_then(|l| pick_node(&l.model.nodes, &l.win_of_node, l.model.selected, win))
        else {
            return;
        };
        let prompt = q.clone();
        self.with_live(window, cx, |l| {
            l.send_all(vec![Call::AsideAsk {
                node_id: node,
                prompt,
            }]);
        });
        if let Some(p) = &mut self.btw.panel {
            p.asked = Some((node, q));
        }
        window.focus(&self.focus);
        cx.notify();
    }

    /// The aside the panel shows (once the daemon has it).
    fn panel_aside(&self) -> Option<&Aside> {
        let (node, q) = self.btw.panel.as_ref()?.asked.as_ref()?;
        let l = self.live_ref()?;
        l.model
            .asides
            .iter()
            .find(|a| a.node_id == Some(*node) && &a.question == q)
    }

    /// "Pin to View" / "Pin as note": a note View with the question and its answer, at the btw's
    /// turn.
    fn pin_btw(&mut self, id: AsideId, window: &mut Window, cx: &mut Context<Self>) {
        self.with_live(window, cx, |l| {
            let (Some(project_id), Some(a)) =
                (l.model.project, l.model.asides.iter().find(|a| a.id == id))
            else {
                return;
            };
            let call = Call::ViewCreate {
                project_id,
                node_id: a.node_id,
                linked_id: None,
                state: ViewState::Open,
                item: pin_item(a),
            };
            l.send_all(vec![call]);
            l.model.status = "btw pinned as a note View".into();
        });
    }

    /// A click on a history row's part. `ids` are the rows' btws in list order.
    fn history_action(
        &mut self,
        id: AsideId,
        action: BtwAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            BtwAction::Toggle => {
                if let Some(l) = self.live_mut() {
                    l.model.expand_btw(id);
                }
            }
            BtwAction::Pin => self.pin_btw(id, window, cx),
            // The branch resumes the btw's session (one that has a branch jumps to it). The
            // camera goes there: the panel does not stay behind offering "Turn into branch" (F
            // verify4 14).
            BtwAction::Branch | BtwAction::GoToBranch => {
                self.close_btw(window, cx);
                self.flash_window(FlashAt::Aside(id), FLASH_MS, cx);
                self.with_live(window, cx, |l| {
                    let calls = l.model.aside_branch(id);
                    l.send_all(calls);
                    l.dirty = true;
                });
            }
            // No confirm, `u` brings it back. A deleted row is no longer the open one.
            BtwAction::Delete => self.with_live(window, cx, |l| {
                if l.model.btw_mode() == (Some(BtwMode::History { open: Some(id) })) {
                    l.model.expand_btw(id);
                }
                let calls = l.model.delete_aside(id);
                l.send_all(calls);
                l.model.status = "btw deleted: u brings it back".into();
            }),
        }
        cx.notify();
    }

    fn is_thread(&self, win: WinId) -> bool {
        self.scene
            .windows
            .iter()
            .any(|w| w.id == win && w.kind == WinKind::Thread)
    }

    /// Show the history list over fixed rows, the second one open (the `canvas-btw` dev fixture).
    pub fn show_btw_history(&mut self, rows: Vec<HistoryRow>) {
        let open = rows.get(1).map(|r| r.id);
        self.btw.fixture = Some(Fixture { open, rows });
    }

    // ---------------------------------------------------------------- drawing

    /// The btw panel, in world units (the caller zooms and pans it).
    pub(crate) fn btw_items(
        &self,
        rects: &[(WinId, Rect)],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rect = |id: WinId| {
            let (_, r) = rects.iter().find(|(w, _)| *w == id)?;
            Some(self.under_tab(id, *r))
        };
        // The open panel, or the one on its way out.
        let shown = match (&self.btw.panel, self.btw_mode()) {
            (Some(p), Some(mode)) => Some((p, mode, false)),
            _ => self.btw.leaving.as_ref().map(|p| (p, p.mode, true)),
        };
        if let Some((p, mode, closing)) = shown
            && let Some(r) = rect(p.win)
        {
            return vec![self.panel_el(p, mode, r, closing, window, cx)];
        }
        if let Some(f) = &self.btw.fixture
            && let Some(r) = self.scene.selected.and_then(rect)
        {
            return vec![self.fixture_el(f, r, cx)];
        }
        vec![]
    }

    /// The history list's rows and what an empty one says, for panel window `win`.
    fn history_of(&self, win: WinId) -> (Vec<HistoryRow>, &'static str) {
        let Some(l) = self.live_ref() else {
            return (vec![], empty_text(false));
        };
        let list = window_asides(&l.model.nodes, &l.win_of_node, &l.model.asides, win);
        let branch = (l.model.nodes.iter()).any(|n| n.id == win as NodeId && !n.is_chat());
        (history_rows(&list, unix_ms()), empty_text(branch))
    }

    fn panel_el(
        &self,
        p: &Panel,
        mode: BtwMode,
        r: Rect,
        closing: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focused = p.input.read(cx).focus.is_focused(window);
        let this = cx.entity().downgrade();
        let lit = matches!(mode, BtwMode::History { .. });
        let head = self.head_el(lit, Some(&this));
        let body = match mode {
            BtwMode::Ask => self.ask_el(p, focused, &this, cx),
            BtwMode::History { open } => {
                let (rows, empty) = self.history_of(p.win);
                let ids: Vec<AsideId> = rows.iter().map(|r| r.id).collect();
                let on = Rc::new(
                    move |i: usize, a: BtwAction, w: &mut Window, cx: &mut App| {
                        let Some(&id) = ids.get(i) else { return };
                        this.update(cx, |t, cx| t.history_action(id, a, w, cx)).ok();
                    },
                );
                history_el(&rows, open, empty, on)
            }
        };
        let inside = self.scene.expanded.is_some_and(|e| e.win == p.win);
        place(
            r,
            ("btw-panel", p.serial),
            closing,
            focused,
            inside,
            [head, body],
        )
    }

    /// The history over the `canvas-btw` fixture's rows: clicks do nothing.
    fn fixture_el(&self, f: &Fixture, r: Rect, cx: &mut Context<Self>) -> AnyElement {
        let on = Rc::new(|_: usize, _: BtwAction, _: &mut Window, _: &mut App| {});
        let this = cx.entity().downgrade();
        let body = history_el(&f.rows, f.open, empty_text(false), on);
        place(
            r,
            ("btw-panel", 0),
            false,
            false,
            false,
            [self.head_el(true, Some(&this)), body],
        )
    }

    /// The head: the tag, the clock (lit with the list open), the x; then the note.
    fn head_el(&self, history: bool, this: Option<&gpui::WeakEntity<Workbench>>) -> AnyElement {
        let go = |f: fn(&mut Workbench, &mut Window, &mut Context<Workbench>)| -> RingHandler {
            match this {
                Some(this) => handler(this.clone(), f),
                None => Rc::new(|_, _| {}),
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(u(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.))
                    .child(
                        ui::text_w(TYPE_LEFT_POPUP_TAG, TEXT, WEIGHT_BOLD)
                            .flex_1()
                            .child(if history { "btw history" } else { "btw" }),
                    )
                    // `.cside-hb`: 6 px from the x.
                    .child(div().mr(u(-4.)).child(ui::popout_glyph(
                        "btw-history",
                        clerse_theme::Icon::History,
                        "btw history: past side questions of this chat",
                        history,
                        go(|t, w, cx| t.toggle_btw_mode(w, cx)),
                    )))
                    .child(ui::popout_glyph(
                        "btw-close",
                        clerse_theme::Icon::X,
                        "Close btw",
                        false,
                        go(|t, w, cx| t.close_btw(w, cx)),
                    )),
            )
            .child(
                ui::text(12.5, BTW_NOTE)
                    .mt(u(-6.))
                    .child("Won’t be added to the chat"),
            )
            .into_any_element()
    }

    /// The ask mode's body: the box, or the question and its answer with "Pin to View".
    fn ask_el(
        &self,
        p: &Panel,
        focused: bool,
        this: &gpui::WeakEntity<Workbench>,
        cx: &App,
    ) -> AnyElement {
        let mut body = div().flex().flex_col().gap(u(10.));
        match (&p.asked, self.panel_aside()) {
            (None, _) => {
                let focus = p.input.read(cx).focus.clone();
                body = body.child(
                    div()
                        .debug_selector(|| "btw-box".into())
                        .cursor_text()
                        // Beside its text too (the text itself takes its own clicks).
                        .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                            w.focus(&focus);
                            cx.stop_propagation();
                        })
                        // Page `.cside-in`: three 21 px lines in 11 px of padding.
                        .min_h(u(3. * 21. + 22.))
                        .max_h(u(180.))
                        .px(u(13.))
                        .py(u(11.))
                        .rounded(u(12.))
                        .bg(color(if focused { BTW_INPUT_FOCUS } else { BTW_INPUT }))
                        .font_family(ui_font())
                        .text_size(u(14.))
                        .text_color(color(TEXT))
                        .child(p.input.clone()),
                )
            }
            (Some((_, q)), a) => {
                let answer = match a {
                    None => ui::btw_loader().into_any_element(),
                    Some(a) if a.status == NodeStatus::Error => ui::text(14., DANGER)
                        .whitespace_normal()
                        .child(a.content.error.clone().unwrap_or("failed".into()))
                        .into_any_element(),
                    Some(a) if a.content.text.is_empty() => ui::btw_loader().into_any_element(),
                    Some(a) => {
                        let streaming = a.status == NodeStatus::Streaming;
                        ui::markdown(&answer_blocks(&a.content.text, false, streaming), 14.)
                            .color(BTW_ANSWER)
                            .line(1.6)
                            .id("btw-answer")
                            .into_any_element()
                    }
                };
                body = body.child(ui::scroll_list(
                    "btw-body-thumb",
                    div(),
                    div()
                        .id("btw-body")
                        .flex()
                        .flex_col()
                        .gap(u(8.))
                        .max_h(u(220.))
                        .overflow_y_scroll()
                        .child(
                            ui::text(14., TEXT)
                                .font_weight(WEIGHT_SEMIBOLD)
                                .whitespace_normal()
                                .child(q.clone()),
                        )
                        .child(answer),
                ));
                if let Some(a) = a.filter(|a| a.status == NodeStatus::Done) {
                    let id = a.id;
                    body = body.child(div().flex().gap(u(8.)).child(ui::popout_button(
                        "btw-pin",
                        "Pin to View",
                        true,
                        false,
                        handler(this.clone(), move |t, w, cx| t.pin_btw(id, w, cx)),
                    )));
                }
            }
        }
        body.into_any_element()
    }
}

/// The history list's body: the open row shows in full.
fn history_el(
    rows: &[HistoryRow],
    open: Option<AsideId>,
    empty: &'static str,
    on: ui::BtwHandler,
) -> AnyElement {
    let rows = rows
        .iter()
        .map(|r| ui::BtwRow {
            id: r.id,
            question: r.question.clone().into(),
            answer: answer_line(r).into(),
            // Only the open row shows it.
            full: if open == Some(r.id) {
                answer_blocks(&r.answer, r.failed, !r.done)
            } else {
                vec![]
            },
            age: r.age.clone().into(),
            open: open == Some(r.id),
            has_branch: r.has_branch,
            done: r.done,
        })
        .collect();
    ui::btw_history_list(rows, empty, on).into_any_element()
}

/// The popup shell around `parts` (laid out in `.cside`'s column), hung from chat `r` (world
/// units): its bottom `BTW_LIFT` above the chat's bottom, growing up; once its top reaches 10 %
/// of the chat's height it grows down instead (`posSide`), so at full height it is centred.
///
/// `inside`: the chat is in full screen and has no room beside it, so the popup stands over its
/// left side (`.cside.inside`, M47) with a closed outline.
fn place(
    r: Rect,
    reveal: (&'static str, usize),
    closing: bool,
    lit: bool,
    inside: bool,
    parts: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let chat = gpui::Bounds::new(gpui::point(r.x, r.y), gpui::size(r.w, r.h));
    let (top, bottom, max_h) = ui::left_popup_bottom_place(chat, BTW_LIFT);
    let x = ui::left_popup_origin(ui::left_popup_rect(chat, top, 0.)).x;
    let (room_t, room_b) = (ui::LEFT_POPUP_ROOM.1, ui::LEFT_POPUP_ROOM.2);
    // `.cside` pads 14 / 16 and spaces its parts 10 apart. The column takes the popup's width,
    // which is definite, so the list's one-liners cut with an ellipsis instead of widening it.
    let body = div()
        .flex()
        .flex_col()
        .min_h_0()
        .w_full()
        .gap(u(10.))
        // Page `.cside`: 14 px and 16 px of padding inside a 2 px hairline (none on the right,
        // where it meets the chat).
        .py(u(16.))
        .pl(u(18.))
        .pr(u(16.))
        .children(parts);
    let shell = div()
        .debug_selector(|| "btw-panel".into())
        .child(if inside {
            ui::left_popup_inside(reveal, closing, lit, Some(max_h), LEFT_POPUP_BARE, body)
        } else {
            ui::left_popup(reveal, closing, lit, Some(max_h), LEFT_POPUP_BARE, body)
        });
    if inside {
        // No room for joins and shadow to keep: the box rises from the lifted bottom.
        return at(r.x + ui::LEFT_POPUP_INSIDE_INSET, top)
            .flex()
            .flex_col()
            .justify_end()
            .min_h(u(bottom - top))
            .child(shell)
            .into_any_element();
    }
    // A column at least as tall as the room between the chat's 10 % line and the lifted bottom,
    // its popup at the bottom: the popup rises from there and pushes the bottom down once taller.
    at(x, top - room_t)
        .flex()
        .flex_col()
        .justify_end()
        .min_h(u(bottom - top + room_t + room_b))
        .child(shell)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::node;
    use clerse_protocol::NodeContent;

    fn aside(id: i64, node: i64) -> Aside {
        Aside {
            id,
            project_id: 1,
            node_id: Some(node),
            question: format!("q{id}"),
            status: NodeStatus::Done,
            content: NodeContent::default(),
            created_at: 0,
            account_id: 1,
            branch_node_id: None,
        }
    }

    /// Chat 1 (1 -> 2 -> 3 -> 4), a branch 10 (10 -> 11) forked from 2, a branch 20 (20 -> 21)
    /// forked from 11, and chat 30 (30 -> 31).
    fn world() -> (Vec<Node>, IdMap<NodeId, WinId>) {
        let nodes = vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            node(3, Some(2), Role::User),
            node(4, Some(3), Role::Assistant),
            node(10, Some(2), Role::User),
            node(11, Some(10), Role::Assistant),
            node(20, Some(11), Role::User),
            node(21, Some(20), Role::Assistant),
            node(30, None, Role::User),
            node(31, Some(30), Role::Assistant),
        ];
        let win = [
            (1, 1),
            (2, 1),
            (3, 1),
            (4, 1),
            (10, 10),
            (11, 10),
            (20, 20),
            (21, 20),
            (30, 30),
            (31, 30),
        ];
        let win = win.into_iter().collect();
        (nodes, win)
    }

    fn ids(asides: &[Aside], win: WinId) -> Vec<i64> {
        let (nodes, win_of) = world();
        window_asides(&nodes, &win_of, asides, win)
            .iter()
            .map(|a| a.id)
            .collect()
    }

    #[test]
    fn a_chat_lists_only_its_own_btws_newest_first() {
        // 5 and 7 in chat 1, 6 in chat 30, 8 in the branch.
        let asides = [aside(5, 2), aside(6, 31), aside(7, 4), aside(8, 11)];
        assert_eq!(ids(&asides, 1), [7, 5], "not the branch's, not chat 30's");
        assert_eq!(ids(&asides, 30), [6]);
    }

    #[test]
    fn a_branch_lists_its_parents_btws_up_to_the_fork_then_its_own() {
        // 5: before the fork (node 2, the fork node itself). 6: after it (node 4).
        // 7: the branch's own. 8: the sub-branch's.
        let asides = [aside(5, 2), aside(6, 4), aside(7, 11), aside(8, 21)];
        assert_eq!(
            ids(&asides, 10),
            [7, 5],
            "the parent's 6 came after the fork"
        );
        // A branch of the branch: its parent's up to its fork (node 11) and the chat's up to
        // the first fork, then its own.
        assert_eq!(ids(&asides, 20), [8, 7, 5]);
    }

    #[test]
    fn a_btw_about_no_node_belongs_to_no_window() {
        let mut a = aside(5, 2);
        a.node_id = None;
        assert!(ids(&[a], 1).is_empty());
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

    /// The shut row shows the words, not the markdown signs.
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
        // What a CLI said about an error is no markdown.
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

    #[test]
    fn empty_lists_say_chat_or_branch() {
        assert!(empty_text(false).contains("this chat"));
        assert!(empty_text(true).contains("this branch"));
    }

    #[test]
    fn a_ring_action_is_about_the_picked_message_else_the_newest_reply() {
        let nodes = vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            node(3, Some(2), Role::User),
            node(4, Some(3), Role::Assistant),
            node(5, Some(4), Role::User),
        ];
        let win: IdMap<NodeId, WinId> = (1..=5).map(|n| (n, 1)).collect();
        assert_eq!(pick_node(&nodes, &win, Some(2), 1), Some(2));
        // A selection in another window does not count: the newest reply, not the draft.
        assert_eq!(pick_node(&nodes, &win, Some(99), 1), Some(4));
        assert_eq!(pick_node(&nodes, &win, None, 7), None);
    }

    #[test]
    fn a_pinned_btw_is_a_note_with_question_and_answer() {
        let mut a = aside(5, 2);
        a.question = "why is the sky blue".into();
        a.content.text = "Rayleigh.".into();
        let t = pin_item(&a);
        assert_eq!(t.kind, ViewKind::Note);
        assert_eq!(t.title, "why is the sky blue");
        assert_eq!(t.text.as_deref(), Some("why is the sky blue\n\nRayleigh."));
    }
}
