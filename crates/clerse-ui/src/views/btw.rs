//! btw (V010-SPEC 5), a child module of the workbench. The panel grows out of the chat's left
//! edge (opened from `+` > Side question, `B`, or the left radial's clock): the question is
//! answered at once by `aside.ask`, nothing goes into the chat, the daemon keeps every answer.
//! Closing (x, Esc) only hides the panel. "Pin to viewer" makes a note View (`view.create`).
//! The btw history is a View-like window of the chat's past btws (rows: question, one-line
//! answer, age); one opens read-only with Back / Pin to viewer / Turn into branch / Delete.
//! Delete has no confirm (`u` restores, `Model::delete_aside`). History is per chat.
//!
//! The panel has its own `TextInput` (the second live text box beside the composer's): while it
//! has the focus the model stays in Normal mode, so `after_model` never pulls the focus to the
//! composer, and `on_key` leaves its keys alone (`btw_focused`).

use std::collections::HashMap;

use clerse_protocol::{
    Aside, AsideId, Call, Node, NodeId, NodeStatus, Role, ViewKind, ViewState, ViewTab,
};
use clerse_theme::components::{self as ui, RingHandler};
use clerse_theme::shapes::Side;
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder, px,
};

use super::super::input::{Submitted, TextInput};
use super::super::live::unix_ms;
use super::Workbench;
use crate::scene::{Rect, WinId, WinKind};
use crate::state::Mode;

/// The open btw panel.
pub(super) struct Panel {
    /// The thread window it grows out of.
    pub win: WinId,
    pub input: Entity<TextInput>,
    /// What was asked from here (the node and the question): the answer is the newest aside
    /// that matches. `None` while the box is still open for typing.
    pub asked: Option<(NodeId, String)>,
    _sub: Subscription,
}

/// The btw history window: the chat (root node) it lists, and the btw opened in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct History {
    pub root: NodeId,
    pub open: Option<AsideId>,
}

#[derive(Default)]
pub(super) struct Btw {
    pub panel: Option<Panel>,
    pub history: Option<History>,
}

// ---------------------------------------------------------------- pure

/// The chat (root node) `id` belongs to.
pub(crate) fn root_of(nodes: &[Node], mut id: NodeId) -> NodeId {
    while let Some(p) = nodes.iter().find(|n| n.id == id).and_then(|n| n.parent_id) {
        id = p;
    }
    id
}

/// The btws of chat `root` (asked from any node in it), newest first.
pub(crate) fn chat_asides<'a>(nodes: &[Node], asides: &'a [Aside], root: NodeId) -> Vec<&'a Aside> {
    let mut v: Vec<&Aside> = asides
        .iter()
        .filter(|a| a.node_id.is_some_and(|n| root_of(nodes, n) == root))
        .collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.id));
    v
}

/// The message a ring action or a btw in window `win` is about: the selection when it is in
/// that window, else the window's newest reply (its newest node if it has no reply yet).
pub(crate) fn pick_node(
    nodes: &[Node],
    win_of_node: &HashMap<NodeId, WinId>,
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
fn one_line(s: &str, max: usize) -> String {
    let line = s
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

/// The note tab "Pin to viewer" makes: the question as its title, question and answer as text.
pub(crate) fn pin_tab(a: &Aside) -> ViewTab {
    ViewTab {
        kind: ViewKind::Note,
        title: one_line(&a.question, 40),
        node_id: None,
        tool_use_id: None,
        path: None,
        text: Some(format!("{}\n\n{}", a.question, a.content.text)),
        media_type: None,
        data: None,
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
    std::rc::Rc::new(move |w: &mut Window, cx: &mut App| {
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
    /// canvas only: under the Hub or read mode the keys are theirs).
    pub(super) fn btw_focused(&self, window: &Window, cx: &App) -> bool {
        self.on_canvas()
            && (self.btw.panel.as_ref()).is_some_and(|p| p.input.read(cx).focus.is_focused(window))
    }

    /// Open the btw panel on the selected chat or branch window (`+` > Side question, `B`).
    pub(super) fn open_btw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(win) = self.scene.selected.filter(|w| self.is_thread(*w)) else {
            if let Some(l) = self.live_mut() {
                l.model.status = "select a chat to ask about".into();
            }
            return cx.notify();
        };
        self.open_btw_on(win, window, cx);
    }

    pub(super) fn open_btw_on(&mut self, win: WinId, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_ref().is_none() {
            return;
        }
        // The box takes the keys in Normal mode: leave the composer first.
        if self
            .live_ref()
            .is_some_and(|l| l.model.mode == Mode::Insert)
        {
            self.model_key("escape", false, window, cx);
        }
        let input = cx.new(|cx| TextInput::new("Ask something about this chat", window, cx));
        let sub = cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
            t.ask_btw(e.0.clone(), w, cx)
        });
        window.focus(&input.read(cx).focus.clone());
        self.btw.panel = Some(Panel {
            win,
            input,
            asked: None,
            _sub: sub,
        });
        self.radial.shown = None;
        if let Some(l) = self.live_mut() {
            l.model.status = "btw: answered now, not added to the chat".into();
        }
        cx.notify();
    }

    /// A refused btw (`busy` at three running, model check): back into the panel's box when the
    /// panel asked it (it shows the box again, not "asking…"), else into the composer it came
    /// from. Nothing lands in the chat's composer from the panel (V010-SPEC 5).
    pub(super) fn return_refused_ask(&mut self, cx: &mut Context<Self>) {
        let Some((node, q)) = self.live_mut().and_then(|l| l.model.refused_ask.take()) else {
            return;
        };
        match &mut self.btw.panel {
            Some(p) if p.asked.as_ref() == Some(&(node, q.clone())) => {
                p.asked = None;
                p.input.update(cx, |i, _| i.set_text(q));
            }
            _ => {
                if let Some(l) = self.live_mut() {
                    l.model.restore_prompt(&q);
                }
            }
        }
    }

    /// x / Esc: hide the panel (the answer is kept by the daemon).
    pub(super) fn close_btw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.btw.panel = None;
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

    /// "Pin to viewer": a note View with the question and its answer, at the btw's turn.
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
                tabs: vec![pin_tab(a)],
            };
            l.send_all(vec![call]);
            l.model.status = "btw pinned as a note View".into();
        });
    }

    /// The left radial's clock, the panel's clock, `ctrl-b`: open / close the btw history of the chat
    /// window `win` belongs to.
    pub(super) fn toggle_btw_history(&mut self, win: WinId, cx: &mut Context<Self>) {
        let Some(root) = self
            .live_ref()
            .map(|l| root_of(&l.model.nodes, win as NodeId))
        else {
            return;
        };
        self.btw.history = match self.btw.history {
            Some(h) if h.root == root => None,
            _ => Some(History { root, open: None }),
        };
        // It and the Views panel share the spot left of the chat: one at a time (preview D5).
        if self.btw.history.is_some()
            && let Some(l) = self.live_mut()
        {
            l.model.collection_open = false;
            l.dirty = true;
        }
        cx.notify();
    }

    fn history_open(&mut self, open: Option<AsideId>, cx: &mut Context<Self>) {
        if let Some(h) = &mut self.btw.history {
            h.open = open;
        }
        cx.notify();
    }

    /// Turn into branch: the branch resumes the btw's session; one that has a branch jumps to it.
    fn history_branch(&mut self, id: AsideId, window: &mut Window, cx: &mut Context<Self>) {
        self.with_live(window, cx, |l| {
            let calls = l.model.aside_branch(id);
            l.send_all(calls);
            l.dirty = true;
        });
    }

    /// Delete: no confirm, `u` brings it back. The list shows again.
    fn history_delete(&mut self, id: AsideId, window: &mut Window, cx: &mut Context<Self>) {
        self.history_open(None, cx);
        self.with_live(window, cx, |l| {
            let calls = l.model.delete_aside(id);
            l.send_all(calls);
            l.model.status = "btw deleted: u brings it back".into();
        });
    }

    fn is_thread(&self, win: WinId) -> bool {
        self.scene
            .windows
            .iter()
            .any(|w| w.id == win && w.kind == WinKind::Thread)
    }

    // ---------------------------------------------------------------- drawing

    /// The btw panel and the history window, in world units (the caller zooms and pans them).
    pub(super) fn btw_items(
        &self,
        rects: &[(WinId, Rect)],
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut out = vec![];
        let rect = |id: WinId| rects.iter().find(|(w, _)| *w == id).map(|(_, r)| *r);
        if let Some(p) = &self.btw.panel
            && let Some(r) = rect(p.win)
        {
            out.push(self.panel_el(p, r, window, cx));
        }
        if let Some(h) = self.btw.history
            && let Some(r) = rect(h.root as WinId)
        {
            out.push(self.history_el(h, r, cx));
        }
        out
    }

    fn panel_el(&self, p: &Panel, r: Rect, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let focused = p.input.read(cx).focus.is_focused(window);
        let this = cx.entity().downgrade();
        let win = p.win;
        let lit = self
            .btw
            .history
            .zip(self.live_ref())
            .is_some_and(|(h, l)| h.root == root_of(&l.model.nodes, win as NodeId));
        let head = div()
            .flex()
            .items_center()
            .gap(u(10.))
            .child(
                ui::text(15., TEXT)
                    .font_weight(WEIGHT_SEMIBOLD)
                    .flex_1()
                    .child("btw"),
            )
            .child(ui::popout_glyph(
                "btw-history",
                clerse_theme::Icon::History,
                lit,
                handler(this.clone(), move |t, _, cx| t.toggle_btw_history(win, cx)),
            ))
            .child(ui::popout_glyph(
                "btw-close",
                clerse_theme::Icon::X,
                false,
                handler(this.clone(), |t, w, cx| t.close_btw(w, cx)),
            ));
        let note = ui::text(12.5, BTW_NOTE)
            .mt(u(-6.))
            .child("Won’t be added to the chat");
        let mut panel = div()
            .id("btw-panel")
            .debug_selector(|| "btw-panel".into())
            .occlude()
            .relative()
            .w_full()
            .flex()
            .flex_col()
            .gap(u(10.))
            .px(u(16.))
            .py(u(14.))
            .child(ui::popout_clay(Side::Left, focused))
            .child(head)
            .child(note);
        match (&p.asked, self.panel_aside()) {
            (None, _) => {
                panel = panel.child(
                    div()
                        .min_h(u(66.))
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
                    None => ui::text(14., BTW_NOTE).child("asking…"),
                    Some(a) if a.status == NodeStatus::Error => ui::text(14., DANGER)
                        .whitespace_normal()
                        .child(a.content.error.clone().unwrap_or("failed".into())),
                    Some(a) if a.content.text.is_empty() => {
                        ui::text(14., BTW_NOTE).child("answering…")
                    }
                    Some(a) => ui::text(14., BTW_ANSWER)
                        .whitespace_normal()
                        .line_height(gpui::relative(1.6))
                        .child(a.content.text.clone()),
                };
                panel = panel.child(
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
                );
                if let Some(a) = a.filter(|a| a.status == NodeStatus::Done) {
                    let id = a.id;
                    panel = panel.child(div().flex().gap(u(8.)).child(ui::popout_button(
                        "btw-pin",
                        "Pin to viewer",
                        true,
                        false,
                        handler(this, move |t, w, cx| t.pin_btw(id, w, cx)),
                    )));
                }
            }
        }
        // Its bottom sits BTW_LIFT above the window's bottom; it grows upward, its right edge
        // 2 px over the window's left border (the preview).
        at(r.x - BTW_W + 2., r.y + r.h - BTW_LIFT)
            .w(u(BTW_W))
            .h(px(0.))
            .child(div().absolute().bottom_0().left_0().w_full().child(panel))
            .into_any_element()
    }

    fn history_el(&self, h: History, r: Rect, cx: &mut Context<Self>) -> AnyElement {
        let this = cx.entity().downgrade();
        let Some(l) = self.live_ref() else {
            return div().into_any_element();
        };
        let list = chat_asides(&l.model.nodes, &l.model.asides, h.root);
        let now = unix_ms();
        let strip = div()
            .flex()
            .items_center()
            .gap(u(8.))
            .px(u(12.))
            .py(u(8.))
            .bg(color(HISTORY_STRIP))
            .rounded_t(u(12.))
            .child(clerse_theme::icons::icon(
                clerse_theme::Icon::History,
                u(14.),
                color(RADIAL_ICON),
            ))
            .child(
                ui::text(13., TEXT)
                    .font_weight(WEIGHT_SEMIBOLD)
                    .flex_1()
                    .child("btw history"),
            )
            .child(ui::popout_glyph(
                "btw-history-close",
                clerse_theme::Icon::X,
                false,
                handler(this.clone(), |t, _, cx| {
                    t.btw.history = None;
                    cx.notify();
                }),
            ));
        let open = h
            .open
            .and_then(|id| list.iter().find(|a| a.id == id).copied());
        let body = match open {
            Some(a) => detail(a, now, &this),
            None if list.is_empty() => ui::text(13., BTW_NOTE)
                .px(u(8.))
                .py(u(10.))
                .whitespace_normal()
                .child("No btw yet in this chat. + > Side question (or B) asks one.")
                .into_any_element(),
            None => div()
                .flex()
                .flex_col()
                .gap(u(2.))
                .children(list.iter().map(|a| row(a, now, &this)))
                .into_any_element(),
        };
        let (x, y) = history_origin(r);
        at(x, y)
            .w(u(HISTORY_W))
            .child(
                div()
                    .id("btw-history")
                    .debug_selector(|| "btw-history".into())
                    .occlude()
                    .flex()
                    .flex_col()
                    .bg(color(POPOUT_BG))
                    .border(u(POPOUT_LINE_W))
                    .border_color(color(POPOUT_LINE))
                    .rounded(u(14.))
                    .child(strip)
                    .child(
                        div()
                            .id("btw-history-body")
                            .max_h(u(HISTORY_MAX_H))
                            .overflow_y_scroll()
                            .p(u(6.))
                            .child(body),
                    ),
            )
            .into_any_element()
    }
}

/// A history row: question, one-line answer, age; the "→ branch" tag jumps to its branch.
fn row(a: &Aside, now: i64, this: &gpui::WeakEntity<Workbench>) -> AnyElement {
    let id = a.id;
    let answer = match a.status {
        NodeStatus::Streaming if a.content.text.is_empty() => "answering…".to_owned(),
        NodeStatus::Error => a.content.error.clone().unwrap_or("failed".into()),
        _ => one_line(&a.content.text, 80),
    };
    let tag = a.branch_node_id.map(|_| {
        let on = handler(this.clone(), move |t, w, cx| t.history_branch(id, w, cx));
        ui::text(11.5, HISTORY_TAG_TEXT)
            .id(("btw-tag", id as u64))
            .font_weight(WEIGHT_SEMIBOLD)
            .mt(u(7.))
            .mr(u(6.))
            .px(u(7.))
            .py(u(2.))
            .rounded(u(5.))
            .bg(color(HISTORY_TAG))
            .cursor_pointer()
            .on_click(move |_, w, cx| {
                cx.stop_propagation();
                on(w, cx)
            })
            .child("→ branch")
    });
    let open = handler(this.clone(), move |t, _, cx| t.history_open(Some(id), cx));
    div()
        .id(("btw-row", id as u64))
        .debug_selector(move || format!("btw-row-{id}"))
        .flex()
        .items_start()
        .gap(u(6.))
        .rounded(u(8.))
        .cursor_pointer()
        .hover(|s| s.bg(color(HISTORY_ROW_HOVER)))
        .on_click(move |_, w, cx| open(w, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(u(2.))
                .px(u(8.))
                .py(u(7.))
                .child(
                    ui::text(13.5, TEXT)
                        .font_weight(WEIGHT_SEMIBOLD)
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(a.question.clone()),
                )
                .child(
                    ui::text(13., HISTORY_ANSWER)
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(answer),
                )
                .child(
                    ui::text(12., BTW_NOTE).child(crate::derive::relative_time(a.created_at, now)),
                ),
        )
        .children(tag)
        .into_any_element()
}

/// One btw opened read-only: Back, the question and its whole answer, then its actions.
fn detail(a: &Aside, now: i64, this: &gpui::WeakEntity<Workbench>) -> AnyElement {
    let id = a.id;
    let done = a.status != NodeStatus::Streaming;
    let back = handler(this.clone(), |t, _, cx| t.history_open(None, cx));
    let mut acts = div().flex().flex_wrap().gap(u(6.)).child(ui::popout_button(
        "btw-detail-back",
        "Back",
        false,
        false,
        back,
    ));
    if done {
        acts = acts
            .child(ui::popout_button(
                "btw-detail-pin",
                "Pin to viewer",
                false,
                false,
                handler(this.clone(), move |t, w, cx| t.pin_btw(id, w, cx)),
            ))
            .child(ui::popout_button(
                "btw-detail-branch",
                "Turn into branch",
                true,
                false,
                handler(this.clone(), move |t, w, cx| t.history_branch(id, w, cx)),
            ))
            .child(ui::popout_button(
                "btw-detail-delete",
                "Delete",
                false,
                true,
                handler(this.clone(), move |t, w, cx| t.history_delete(id, w, cx)),
            ));
    }
    div()
        .flex()
        .flex_col()
        .gap(u(8.))
        .px(u(10.))
        .py(u(8.))
        .child(
            ui::text(13.5, TEXT)
                .font_weight(WEIGHT_SEMIBOLD)
                .whitespace_normal()
                .child(a.question.clone()),
        )
        .child(
            ui::text(13.5, BTW_ANSWER)
                .whitespace_normal()
                .line_height(gpui::relative(1.5))
                .child(if a.content.text.is_empty() {
                    "answering…".to_owned()
                } else {
                    a.content.text.clone()
                }),
        )
        .child(ui::text(12., BTW_NOTE).child(crate::derive::relative_time(a.created_at, now)))
        .when(a.branch_node_id.is_some(), |d| {
            d.child(ui::text(12., HISTORY_TAG).child("→ branch: Turn into branch jumps to it"))
        })
        .child(acts)
        .into_any_element()
}

/// Top-left of the btw history View for chat window `r` (world units): left of the chat, past
/// the left ring that opens it (its button stays reachable), centred on that ring.
fn history_origin(r: Rect) -> (f32, f32) {
    let ring = super::radial::ring_rect(r, Side::Left);
    (
        ring.x - HISTORY_GAP - HISTORY_W,
        ring.y + ring.h / 2. - HISTORY_MAX_H / 2.,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::NodeContent;

    fn node(id: i64, parent: Option<i64>, role: Role) -> Node {
        Node {
            id,
            project_id: 1,
            parent_id: parent,
            role,
            status: NodeStatus::Done,
            content: NodeContent::default(),
            claude_session_id: None,
            x: 0.,
            y: 0.,
            created_at: 0,
        }
    }

    #[test]
    fn history_opens_left_of_the_chat_beside_its_left_ring() {
        let r = Rect {
            x: 400.,
            y: 100.,
            w: 511.,
            h: 773.,
        };
        let (x, y) = history_origin(r);
        let ring = super::super::radial::ring_rect(r, Side::Left);
        assert!(x + HISTORY_W <= ring.x, "clear of the ring and its button");
        assert_eq!(
            y + HISTORY_MAX_H / 2.,
            ring.y + ring.h / 2.,
            "centred on it"
        );
    }

    fn aside(id: i64, node: i64) -> Aside {
        Aside {
            id,
            project_id: 1,
            node_id: Some(node),
            question: format!("q{id}"),
            status: NodeStatus::Done,
            content: NodeContent::default(),
            created_at: 0,
            branch_node_id: None,
        }
    }

    #[test]
    fn history_lists_only_this_chats_btws_newest_first() {
        // Chat 1 (1 -> 2, branch 3 -> 4 under 2) and chat 10 (10 -> 11).
        let nodes = vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            node(3, Some(2), Role::User),
            node(4, Some(3), Role::Assistant),
            node(10, None, Role::User),
            node(11, Some(10), Role::Assistant),
        ];
        let asides = vec![aside(5, 2), aside(6, 11), aside(7, 4)];
        let ids = |root| -> Vec<i64> {
            chat_asides(&nodes, &asides, root)
                .iter()
                .map(|a| a.id)
                .collect()
        };
        assert_eq!(ids(1), [7, 5], "a branch's btw is its chat's");
        assert_eq!(ids(10), [6]);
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
        let win: HashMap<NodeId, WinId> = (1..=5).map(|n| (n, 1)).collect();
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
        let t = pin_tab(&a);
        assert_eq!(t.kind, ViewKind::Note);
        assert_eq!(t.title, "why is the sky blue");
        assert_eq!(t.text.as_deref(), Some("why is the sky blue\n\nRayleigh."));
    }
}
