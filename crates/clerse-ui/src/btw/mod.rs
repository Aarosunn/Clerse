mod figure;

use crate::state::IdMap;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use clerse_math::doc::as_typed;
use clerse_protocol::{
    Aside, AsideId, Call, Node, NodeId, NodeStatus, Role, ViewId, ViewItem, ViewKind, ViewState,
};
use clerse_theme::components::{
    self as ui, AgentLook, BtwAction, DrawFigure, LeftPopupLook, RingHandler,
};
use clerse_theme::motion::FLASH_MS;
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    StatefulInteractiveElement, Styled, Subscription, Window, div,
};

use crate::app::workbench::{FlashAt, Workbench};
use crate::canvas::paint::shown_agent;
use crate::canvas::room::Beside;
use crate::canvas::scene::{Rect, WinId, WinKind};
use crate::chat::input::Submitted;
use crate::chat::items::CommandPart;
use crate::chat::live::{Live, unix_ms};
use crate::chat::note_editor::{NoteEditor, btw_box};
use crate::chat::queue::Message;
use crate::derive::question_about;
use crate::figures::{self, Change};
use crate::markdown::{Block, Inline};
use crate::popups::{after_close, popup_beside};
use crate::state::BtwMode;
use crate::state::unsent::Card;
use crate::viewer::{view_of_win, view_win};

const CHAT_GONE: &str = "this chat is gone";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AskOn {
    Chat(WinId),
    Card(Card),
}

impl AskOn {
    pub(crate) fn win(self) -> WinId {
        match self {
            AskOn::Chat(win) => win,
            AskOn::Card(card) => view_win(card.view.id),
        }
    }
}

pub(crate) struct Panel {
    pub win: WinId,
    on: AskOn,
    pub input: Entity<NoteEditor>,
    pub asked: Option<(NodeId, String)>,
    serial: usize,
    mode: BtwMode,
    figures: figures::Shared,
    offered: Option<String>,
    _sub: Subscription,
}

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

struct Fixture {
    open: Option<AsideId>,
    rows: Vec<HistoryRow>,
}

#[derive(Default)]
pub(crate) struct Btw {
    pub panel: Option<Panel>,
    leaving: Option<Panel>,
    serial: usize,
    fixture: Option<Fixture>,
    pub unsent: HashMap<AskOn, String>,
}

impl Btw {
    #[cfg(test)]
    pub(crate) fn typed(&self, cx: &App) -> Option<(WinId, String)> {
        self.typed_on(cx).map(|(on, text)| (on.win(), text))
    }

    pub(crate) fn typed_on(&self, cx: &App) -> Option<(AskOn, String)> {
        let p = self.panel.as_ref().filter(|p| p.asked.is_none())?;
        let text = p.input.read(cx).text();
        let is_typed = !text.trim().is_empty() && p.offered.as_deref() != Some(text);
        is_typed.then(|| (p.on, text.to_string()))
    }

    fn put_typed_away(&mut self, cx: &App) {
        if let Some((on, text)) = self.typed_on(cx) {
            let unsent = self.unsent.entry(on).or_default();
            *unsent = Message::in_front(unsent, &text);
        }
    }

    pub(crate) fn forget(&mut self, gone: impl Fn(AskOn) -> bool, cx: &mut App) {
        self.unsent.retain(|on, _| !gone(*on));
        if let Some(p) = self.panel.as_ref().filter(|p| gone(p.on)) {
            p.input.update(cx, |i, _| i.fill(String::new()));
        }
    }

    pub(crate) fn put_back(&mut self, on: AskOn, text: &str) {
        let unsent = self.unsent.entry(on).or_default();
        *unsent = Message::in_front(text, unsent);
    }

    #[cfg(test)]
    pub(crate) fn is_drawn(&self) -> bool {
        self.panel.is_some() || self.leaving.is_some()
    }
}

pub(crate) fn root_of(model: &crate::state::Model, id: NodeId) -> NodeId {
    model.root_of(id).unwrap_or(id)
}

pub(crate) fn window_asides<'a>(
    nodes: &[Node],
    win_of_node: &IdMap<NodeId, WinId>,
    asides: &'a [Aside],
    win: WinId,
) -> Vec<&'a Aside> {
    let parent_of = |id: NodeId| nodes.iter().find(|n| n.id == id).and_then(|n| n.parent_id);
    let mut inherited = HashSet::new();
    let mut at = parent_of(win as NodeId);
    while let Some(id) = at {
        inherited.insert(id);
        at = parent_of(id);
    }
    let mut v: Vec<&Aside> = asides
        .iter()
        .filter(|a| a.content.formula.is_none())
        .filter(|a| {
            a.node_id
                .is_some_and(|n| win_of_node.get(&n) == Some(&win) || inherited.contains(&n))
        })
        .collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.id));
    v
}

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

pub(crate) fn pinned_name(question: &str) -> String {
    first_line(&as_typed(question), 40)
}

fn answer_blocks(text: &str, plain: bool, streaming: bool) -> Vec<Block> {
    let text = crate::terminal_text::shown(text);
    if plain {
        vec![Block::Paragraph(vec![Inline::plain(text)])]
    } else {
        crate::markdown::parse(&text, streaming)
    }
}

fn answer_line(r: &HistoryRow) -> String {
    answer_start(&r.answer, r.failed, 80)
}

pub(crate) fn answer_start(answer: &str, plain: bool, max: usize) -> String {
    let cut = answer.char_indices().nth(max * 25);
    let start = &answer[..cut.map_or(answer.len(), |(i, _)| i)];
    let blocks = answer_blocks(start, plain, true);
    let line = (blocks.iter())
        .map(|b| match b {
            b if figure::is_drawing(b) => String::new(),
            Block::CodeBlock { text, .. } | Block::Formula(text) => text.clone(),
            _ if plain => ui::block_text(b),
            _ => ui::block_text(b).replace('\n', " "),
        })
        .find(|t| !t.trim().is_empty());
    let instead = match blocks.iter().any(figure::is_drawing) {
        true => "a figure",
        false => start,
    };
    first_line(line.as_deref().unwrap_or(instead), max)
}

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
        versions: vec![],
        data_bytes: None,
    }
}

fn empty_text(branch: bool) -> &'static str {
    if branch {
        "No btw yet in this branch. The clock above asks one on the side."
    } else {
        "No btw yet in this chat. + > btw asks one on the side."
    }
}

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

impl Workbench {
    pub(crate) fn btw_focused(&self, window: &Window, cx: &App) -> bool {
        self.on_canvas()
            && self.btw_mode() == Some(BtwMode::Ask)
            && (self.btw.panel.as_ref()).is_some_and(|p| p.input.read(cx).focus.is_focused(window))
    }

    pub(crate) fn btw_mode(&self) -> Option<BtwMode> {
        self.live_ref().and_then(|l| l.model.btw_mode())
    }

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

    pub(crate) fn open_btw_on(
        &mut self,
        win: WinId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.refuses_btw(win, cx) {
            return false;
        }
        self.open_panel(win, BtwMode::Ask, window, cx);
        if self.btw.panel.is_none() {
            return false;
        }
        if let Some(l) = self.live_mut() {
            l.model.status = "btw: answered now, not added to the chat".into();
            l.dirty = true;
        }
        true
    }

    pub(crate) fn ask_about_part(
        &mut self,
        win: WinId,
        part: &CommandPart,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_thread(win) {
            self.refuse_btw(CHAT_GONE.into(), cx);
            return;
        }
        if !self.open_btw_on(win, window, cx) {
            return;
        }
        let Some(p) = &mut self.btw.panel else {
            return;
        };
        let question = question_about(&part.named, &part.command);
        p.input.update(cx, |i, cx| {
            let text = Message::in_front(&question.text, i.text());
            i.fill_at(text, question.asks_until);
            cx.notify();
        });
        p.offered = Some(question.text);
    }

    fn refuses_btw(&mut self, win: WinId, cx: &mut Context<Self>) -> bool {
        let Some(node) = self.btw_node(win) else {
            return self.figure_lost_its_chat(win, cx);
        };
        let lacks = |l: &Live| l.model.lacks(node, crate::derive::Lack::Asides);
        let why = self.live_ref().and_then(lacks);
        why.is_some_and(|why| self.refuse_btw(why, cx))
    }

    fn refuse_btw(&mut self, why: String, cx: &mut Context<Self>) -> bool {
        if let Some(l) = self.live_mut() {
            l.model.notice(why);
            l.dirty = true;
        }
        cx.notify();
        true
    }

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

    pub(crate) fn open_panel(
        &mut self,
        win: WinId,
        mode: BtwMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_ref() else {
            return;
        };
        let on = match view_of_win(win) {
            None => Some(AskOn::Chat(win)),
            Some(view) => l.model.figure_card(view).map(AskOn::Card),
        };
        let Some(on) = on else {
            return;
        };
        self.leave_box(window, cx);
        let about = match view_of_win(win) {
            Some(_) => "Ask about this figure, or for a change",
            None => "Ask something about this chat",
        };
        let input = cx.new(|cx| NoteEditor::composer(about, btw_box(), window, cx));
        self.btw.put_typed_away(cx);
        if let Some(text) = self.btw.unsent.remove(&on) {
            input.update(cx, |i, _| i.fill(text));
        }
        cx.observe(&input, |t, _, _| t.kept.changed = true).detach();
        let sub = cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
            t.ask_btw(e.0.clone(), w, cx);
        });
        self.btw.serial += 1;
        self.btw.leaving = None;
        self.btw.panel = Some(Panel {
            win,
            on,
            input,
            asked: None,
            serial: self.btw.serial,
            mode,
            figures: Default::default(),
            offered: None,
            _sub: sub,
        });
        self.focus_btw_mode(mode, window, cx);
        if let Some(l) = self.live_mut() {
            l.model.open_btw(mode);
        }
        self.pan_for_left_popup(win);
        cx.notify();
    }

    fn focus_btw_mode(&mut self, mode: BtwMode, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match (&self.btw.panel, mode) {
            (Some(p), BtwMode::Ask) if p.asked.is_none() => p.input.read(cx).focus.clone(),
            _ => self.focus.clone(),
        };
        window.focus(&focus, cx);
    }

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

    pub(crate) fn sync_btw_panel(&mut self, cx: &mut Context<Self>) {
        let mode = self.btw_mode();
        let Some(p) = &mut self.btw.panel else {
            return;
        };
        p.mode = mode.unwrap_or(p.mode);
        let agent = shown_agent(&self.windows, p.win, cx);
        p.input.update(cx, |i, cx| i.follow_agent(agent, cx));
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

    fn drop_btw_panel(&mut self, cx: &mut Context<Self>) {
        self.btw.put_typed_away(cx);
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

    pub(crate) fn return_refused_asks(&mut self, cx: &mut Context<Self>) {
        let asks = (self.live_mut()).map(|l| std::mem::take(&mut l.model.refused_asks));
        for ask in asks.unwrap_or_default() {
            self.return_ask(ask, cx);
        }
    }

    fn return_ask(
        &mut self,
        (node, card, q): (NodeId, Option<Card>, String),
        cx: &mut Context<Self>,
    ) {
        let on = card.map(AskOn::Card);
        let same = |p: &Panel| match p.on {
            AskOn::Chat(_) => on.is_none(),
            AskOn::Card(_) => on == Some(p.on),
        };
        match &mut self.btw.panel {
            Some(p) if p.asked.as_ref() == Some(&(node, q.clone())) && same(p) => {
                p.asked = None;
                p.input.update(cx, |i, _| i.fill(q));
            }
            Some(p) if p.asked.is_none() && on == Some(p.on) => {
                p.input.update(cx, |i, _| {
                    let both = Message::in_front(&q, i.text());
                    i.fill(both);
                });
            }
            _ if let Some(on) = on => {
                self.btw.put_back(on, &q);
                self.kept.changed = true;
            }
            _ => {
                if let Some(l) = self.live_mut() {
                    l.model.returned.push((node, q.as_str().into()));
                }
                self.take_returned(cx);
            }
        }
    }

    pub(crate) fn close_btw(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.model.close_left_popup();
            l.dirty = true;
        }
        self.drop_btw_panel(cx);
        self.btw.fixture = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn ask_btw(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let q = text.trim().to_owned();
        let Some(win) = self.btw.panel.as_ref().map(|p| p.win) else {
            return;
        };
        if q.is_empty() {
            return;
        }
        if self.figure_waits(win, cx) {
            return self.fill_btw(q, cx);
        }
        let Some(node) = self.btw_node(win) else {
            self.figure_lost_its_chat(win, cx);
            return self.fill_btw(q, cx);
        };
        let prompt = q.clone();
        self.with_live(window, cx, |l| {
            l.send_all(vec![Call::AsideAsk {
                node_id: node,
                prompt,
                view_id: view_of_win(win),
                formula: None,
            }]);
        });
        if let Some(p) = &mut self.btw.panel {
            p.asked = Some((node, q));
            p.offered = None;
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn fill_btw(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(p) = &self.btw.panel {
            p.input.update(cx, |i, _| i.fill(text));
        }
    }

    fn panel_aside(&self) -> Option<&Aside> {
        let p = self.btw.panel.as_ref()?;
        let ((node, q), view) = (p.asked.as_ref()?, view_of_win(p.win));
        let l = self.live_ref()?;
        l.model
            .asides
            .iter()
            .filter(|a| a.content.formula.is_none())
            .find(|a| a.node_id == Some(*node) && a.view_id == view && &a.question == q)
    }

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
            BtwAction::Branch | BtwAction::GoToBranch => {
                self.close_btw(window, cx);
                self.flash_window(FlashAt::Aside(id), FLASH_MS, cx);
                self.with_live(window, cx, |l| {
                    let calls = l.model.aside_branch(id);
                    l.send_all(calls);
                    l.dirty = true;
                });
            }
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

    pub fn show_btw_history(&mut self, rows: Vec<HistoryRow>) {
        let open = rows.get(1).map(|r| r.id);
        self.btw.fixture = Some(Fixture { open, rows });
    }

    pub(crate) fn btw_items(
        &self,
        rects: &[(WinId, Rect)],
        beside: &mut Vec<Beside>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rect = |id: WinId| {
            let (_, r) = rects.iter().find(|(w, _)| *w == id)?;
            Some(self.under_tab(id, *r))
        };
        let shown = match (&self.btw.panel, self.btw_mode()) {
            (Some(p), Some(mode)) => Some((p, mode, false)),
            _ => self.btw.leaving.as_ref().map(|p| (p, p.mode, true)),
        };
        if let Some((p, mode, closing)) = shown
            && let Some(r) = rect(p.win)
        {
            let (panel, by) = self.panel_el(p, mode, r, closing, window, cx);
            beside.extend(by);
            return vec![panel];
        }
        if let Some(f) = &self.btw.fixture
            && let Some((win, r)) = self.scene.selected.and_then(|w| Some((w, rect(w)?)))
        {
            let (panel, by) = self.fixture_el(f, win, r, cx);
            beside.extend(by);
            return vec![panel];
        }
        vec![]
    }

    pub(crate) fn history_of(&self, win: WinId) -> (Vec<HistoryRow>, &'static str) {
        let Some(l) = self.live_ref() else {
            return (vec![], empty_text(false));
        };
        if let Some(view) = view_of_win(win) {
            let mine = l.model.asides.iter().filter(|a| a.view_id == Some(view));
            let list: Vec<&Aside> = mine.collect();
            return (history_rows(&list, unix_ms()), figure::EMPTY);
        }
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
    ) -> (AnyElement, Option<Beside>) {
        let focused = p.input.read(cx).focus.is_focused(window);
        let this = cx.entity().downgrade();
        let lit = matches!(mode, BtwMode::History { .. });
        let agent = shown_agent(&self.windows, p.win, cx);
        let head = self.head_el(lit, view_of_win(p.win), agent, Some(&this));
        let body = match mode {
            BtwMode::Ask => self.ask_el(p, focused, agent, &this, cx),
            BtwMode::History { open } => {
                let (rows, empty) = self.history_of(p.win);
                let ids: Vec<AsideId> = rows.iter().map(|r| r.id).collect();
                let on = Rc::new(
                    move |i: usize, a: BtwAction, w: &mut Window, cx: &mut App| {
                        let Some(&id) = ids.get(i) else { return };
                        this.update(cx, |t, cx| t.history_action(id, a, w, cx)).ok();
                    },
                );
                let opened = rows.iter().find(|r| open == Some(r.id));
                let figures = opened.and_then(|r| self.figures_of(p, r.id, !r.done));
                history_el(&rows, open, figures, empty, agent, on)
            }
        };
        let inside = self.scene.expanded.is_some_and(|e| e.win == p.win);
        let look = LeftPopupLook {
            reveal: ("btw-panel", p.serial).into(),
            closing,
            lit: focused,
            pad: LEFT_POPUP_BARE,
            agent,
        };
        place(p.win, r, look, inside, [head, body])
    }

    fn figures_of(&self, p: &Panel, aside: AsideId, goes_on: bool) -> Option<DrawFigure> {
        (self.draws_figures()).then(|| figures::of_aside(&p.figures, aside, goes_on))
    }

    fn fixture_el(
        &self,
        f: &Fixture,
        win: WinId,
        r: Rect,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<Beside>) {
        let on = Rc::new(|_: usize, _: BtwAction, _: &mut Window, _: &mut App| {});
        let this = cx.entity().downgrade();
        let agent = shown_agent(&self.windows, win, cx);
        let head = self.head_el(true, None, agent, Some(&this));
        let body = history_el(&f.rows, f.open, None, empty_text(false), agent, on);
        let look = LeftPopupLook {
            reveal: ("btw-panel", 0_usize).into(),
            closing: false,
            lit: false,
            pad: LEFT_POPUP_BARE,
            agent,
        };
        place(win, r, look, false, [head, body])
    }

    fn head_el(
        &self,
        history: bool,
        figure: Option<ViewId>,
        agent: AgentLook,
        this: Option<&gpui::WeakEntity<Workbench>>,
    ) -> AnyElement {
        let hint = match figure {
            Some(_) => "btw history: past side questions about this figure",
            None => "btw history: past side questions of this chat",
        };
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
                    .child(div().mr(u(-4.)).child(ui::popout_glyph(
                        "btw-history",
                        clerse_theme::Icon::History,
                        hint,
                        history,
                        agent,
                        go(super::app::workbench::Workbench::toggle_btw_mode),
                    )))
                    .child(ui::popout_glyph(
                        "btw-close",
                        clerse_theme::Icon::X,
                        "Close btw",
                        false,
                        agent,
                        go(super::app::workbench::Workbench::close_btw),
                    )),
            )
            .child(
                ui::text(12.5, BTW_NOTE)
                    .mt(u(-6.))
                    .child("Won’t be added to the chat"),
            )
            .into_any_element()
    }

    fn ask_el(
        &self,
        p: &Panel,
        focused: bool,
        agent: AgentLook,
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
                        .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                            w.focus(&focus, cx);
                            cx.stop_propagation();
                        })
                        .min_h(u(3. * 21. + 22.))
                        .max_h(u(180.))
                        .px(u(13.))
                        .py(u(11.))
                        .rounded(u(12.))
                        .bg(color(agent.grey(match focused {
                            true => BTW_INPUT_FOCUS,
                            false => BTW_INPUT,
                        })))
                        .font_family(ui_font())
                        .text_size(u(14.))
                        .text_color(color(TEXT))
                        .child(p.input.clone()),
                );
                body = body.children(self.figure_buttons(p, None, this));
            }
            (Some((_, q)), a) => {
                let shown = |a: &Aside| {
                    let mut blocks =
                        answer_blocks(&a.content.text, false, a.status == NodeStatus::Streaming);
                    if view_of_win(p.win).is_some() {
                        blocks.retain(|b| !figure::is_drawing(b));
                    }
                    blocks
                };
                let answer = match a {
                    None => ui::btw_loader().into_any_element(),
                    Some(a) if a.status == NodeStatus::Error => ui::text(14., DANGER)
                        .whitespace_normal()
                        .child(a.content.error.clone().unwrap_or("failed".into()))
                        .into_any_element(),
                    Some(a) if a.status == NodeStatus::Streaming && shown(a).is_empty() => {
                        ui::btw_loader().into_any_element()
                    }
                    Some(a) => ui::markdown(&shown(a), 14.)
                        .agent(agent)
                        .color(BTW_ANSWER)
                        .line(1.6)
                        .growing(a.status == NodeStatus::Streaming)
                        .figures(self.figures_of(p, a.id, a.status == NodeStatus::Streaming))
                        .id("btw-answer")
                        .into_any_element(),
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
                                .debug_selector(|| "btw-question".into())
                                .whitespace_normal()
                                .child(match ui::FormulaText::of("btw-question", q, agent) {
                                    Some(formulas) => {
                                        formulas.tiny_ones_as_typed().into_any_element()
                                    }
                                    None => q.clone().into_any_element(),
                                }),
                        )
                        .child(answer)
                        .children(a.and_then(|a| self.figure_said(a))),
                ));
                let change = a.and_then(|a| self.figure_change(a));
                if change.is_some_and(|c| *c != Change::NotSaved) {
                    body = body.children(self.figure_buttons(p, change, this));
                } else if let Some(a) = a.filter(|a| self.can_be_pinned(a)) {
                    let id = a.id;
                    body = body.child(div().flex().gap(u(8.)).child(ui::popout_button(
                        "btw-pin",
                        "Pin to View",
                        true,
                        handler(this.clone(), move |t, w, cx| t.pin_btw(id, w, cx)),
                    )));
                }
            }
        }
        body.into_any_element()
    }
}

fn history_el(
    rows: &[HistoryRow],
    open: Option<AsideId>,
    figures: Option<DrawFigure>,
    empty: &'static str,
    agent: AgentLook,
    on: ui::BtwHandler,
) -> AnyElement {
    let rows = rows
        .iter()
        .map(|r| history_row(r, open == Some(r.id), figures.clone()));
    ui::btw_history_list(rows.collect(), empty, agent, on).into_any_element()
}

fn history_row(r: &HistoryRow, is_open: bool, figures: Option<DrawFigure>) -> ui::BtwRow {
    ui::BtwRow {
        id: r.id,
        question: as_typed(&r.question).into_owned().into(),
        answer: answer_line(r).into(),
        full: if is_open {
            answer_blocks(&r.answer, r.failed, !r.done)
        } else {
            vec![]
        },
        figures,
        age: r.age.clone().into(),
        open: is_open,
        has_branch: r.has_branch,
        done: r.done,
    }
}

fn place(
    win: WinId,
    r: Rect,
    look: LeftPopupLook,
    inside: bool,
    parts: impl IntoIterator<Item = AnyElement>,
) -> (AnyElement, Option<Beside>) {
    let chat = gpui::Bounds::new(gpui::point(r.x, r.y), gpui::size(r.w, r.h));
    let (top, bottom, max_h) = ui::left_popup_bottom_place(chat, BTW_LIFT);
    let x = ui::left_popup_origin(ui::left_popup_rect(chat, top, 0.)).x;
    let (room_t, room_b) = (ui::LEFT_POPUP_ROOM.1, ui::LEFT_POPUP_ROOM.2);
    let body = div()
        .flex()
        .flex_col()
        .min_h_0()
        .w_full()
        .gap(u(10.))
        .py(u(16.))
        .pl(u(18.))
        .pr(u(16.))
        .children(parts);
    let reach = ui::Reached::default();
    let closing = look.closing;
    let shell = div()
        .debug_selector(|| "btw-panel".into())
        .child(if inside {
            ui::left_popup_inside(look, max_h, body)
        } else {
            ui::left_popup(look, max_h, ui::left_popup_edge(chat, top), &reach, body)
        });
    if inside {
        let panel = at(r.x + ui::LEFT_POPUP_INSIDE_INSET, top)
            .flex()
            .flex_col()
            .justify_end()
            .min_h(u(bottom - top))
            .child(shell);
        return (panel.into_any_element(), None);
    }
    let panel = at(x, top - room_t)
        .flex()
        .flex_col()
        .justify_end()
        .min_h(u(bottom - top + room_t + room_b))
        .child(shell);
    let beside = popup_beside(win, r, ui::Hang::Up { top, bottom }, &reach, closing);
    (panel.into_any_element(), Some(beside))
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
            view_id: None,
        }
    }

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
        let asides = [aside(5, 2), aside(6, 31), aside(7, 4), aside(8, 11)];
        assert_eq!(ids(&asides, 1), [7, 5], "not the branch's, not chat 30's");
        assert_eq!(ids(&asides, 30), [6]);
    }

    #[test]
    fn a_branch_lists_its_parents_btws_up_to_the_fork_then_its_own() {
        let asides = [aside(5, 2), aside(6, 4), aside(7, 11), aside(8, 21)];
        assert_eq!(
            ids(&asides, 10),
            [7, 5],
            "the parent's 6 came after the fork"
        );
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
        assert_eq!(pick_node(&nodes, &win, Some(99), 1), Some(4));
        assert_eq!(pick_node(&nodes, &win, None, 7), None);
    }

    #[test]
    fn a_question_with_a_formula_is_named_and_listed_as_it_was_typed() {
        let mut a = aside(5, 2);
        a.question = "is \\(\\frac{1}{2} > x\\)?".into();
        assert_eq!(pin_item(&a).title, "is 1/2 > x?");
        let row = history_row(&history_rows(&[&a], 0)[0], false, None);
        assert_eq!(row.question, "is 1/2 > x?");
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
