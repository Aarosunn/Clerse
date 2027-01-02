use super::side_mark::turning_square;
use super::tab_row::row_label;
use super::window::{HeadLook, ctl_box, window_body};
use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, MouseButton, ParentElement,
    Pixels, Point, RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, div,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TerminalCardHit {
    Hold(Point<Pixels>),
    Rename,
    Close,
    ToEnd,
    Send,
    CloseAnyway,
    Keep,
}

type Handler = Rc<dyn Fn(TerminalCardHit, &mut Window, &mut App)>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalText {
    pub name: SharedString,
    pub lines: u64,
}

impl TerminalText {
    fn words(&self) -> String {
        let s = if self.lines == 1 { "" } else { "s" };
        format!("{} \u{b7} {} line{s}", self.name, self.lines)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StillRunning {
    pub command: SharedString,
    pub others: usize,
}

impl StillRunning {
    fn words(&self) -> String {
        let command = &self.command;
        match self.others {
            0 => format!("{command} is still running"),
            n => format!("{command} and {n} more are still running"),
        }
    }
}

#[derive(IntoElement)]
pub struct TerminalCard {
    id: u64,
    name: SharedString,
    size: (f32, f32),
    screen: AnyElement,
    agent: AgentLook,
    fills: bool,
    running: bool,
    keys: bool,
    text: Option<TerminalText>,
    branch: Option<SharedString>,
    new_lines: Option<u64>,
    asks: Option<StillRunning>,
    on: Handler,
}

pub fn terminal_card(
    id: u64,
    name: impl Into<SharedString>,
    size: (f32, f32),
    screen: impl IntoElement,
    on: impl Fn(TerminalCardHit, &mut Window, &mut App) + 'static,
) -> TerminalCard {
    TerminalCard {
        id,
        name: name.into(),
        size,
        screen: screen.into_any_element(),
        agent: AgentLook::Claude,
        fills: false,
        running: false,
        keys: false,
        text: None,
        branch: None,
        new_lines: None,
        asks: None,
        on: Rc::new(on),
    }
}

impl TerminalCard {
    pub fn agent(mut self, agent: AgentLook) -> Self {
        self.agent = agent;
        self
    }
    pub fn fills(mut self, its_place: bool) -> Self {
        self.fills = its_place;
        self
    }
    pub fn running(mut self, on: bool) -> Self {
        self.running = on;
        self
    }
    pub fn keys(mut self, on: bool) -> Self {
        self.keys = on;
        self
    }
    pub fn text_to_send(mut self, text: Option<TerminalText>) -> Self {
        self.text = text;
        self
    }
    pub fn to_branch(mut self, name: Option<SharedString>) -> Self {
        self.branch = name;
        self
    }
    pub fn scrolled_up(mut self, new_lines: Option<u64>) -> Self {
        self.new_lines = new_lines;
        self
    }
    pub fn asks(mut self, running: Option<StillRunning>) -> Self {
        self.asks = running;
        self
    }

    fn part(&self, name: &str) -> SharedString {
        format!("terminal-{name}-{}", self.id).into()
    }

    fn head(&self) -> impl IntoElement + use<> {
        let look = HeadLook::card();
        let (hold, close) = (self.on.clone(), self.on.clone());
        let (head, title, x) = (self.part("head"), self.part("name"), self.part("close"));
        let name = row_label(
            TYPE_MONO_SMALL,
            color(VIEW_CARD_TAB_TEXT),
            self.name.clone(),
        )
        .font_family(mono_font())
        .font_weight(WEIGHT_MEDIUM)
        .debug_selector(move || title.to_string());
        let tab = folder_tab(VIEW_CARD_TAB_H, false)
            .card(true)
            .pad_left(look.pad_left)
            .pad_right(TERMINAL_TAB_PAD_R)
            .gap(6.)
            .children(self.running.then(run_square))
            .child(name);
        let button = ctl_box(look, self.agent)
            .id("terminal-close")
            .debug_selector(move || x.to_string())
            .group("terminal-close")
            .absolute()
            .top(u(1.))
            .right(u(8.))
            .cursor_pointer()
            .tooltip(text_tip("Close this terminal (u undoes)"))
            .keeps_press()
            .on_click(move |_, w, cx| close(TerminalCardHit::Close, w, cx))
            .child(
                icon(Icon::X, u(12.), color(look.ink))
                    .group_hover("terminal-close", |s| s.text_color(color(TEXT))),
            );
        div()
            .debug_selector(move || head.to_string())
            .relative()
            .flex_none()
            .w_full()
            .h(u(VIEW_CARD_TAB_H))
            .cursor(gpui::CursorStyle::OpenHand)
            .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                cx.stop_propagation();
                let hit = match e.click_count {
                    2 => TerminalCardHit::Rename,
                    _ => TerminalCardHit::Hold(e.position),
                };
                hold(hit, w, cx);
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right(u(TERMINAL_TAB_KEEP))
                    .child(tab),
            )
            .child(button)
    }

    fn foot(&self) -> Div {
        let (foot, what) = (self.part("foot"), self.part("what"));
        let words = self.text.as_ref().map(|text| {
            let words = SharedString::from(text.words());
            mono(TYPE_MONO_SMALL, TERMINAL_DIM)
                .id("terminal-what")
                .debug_selector(move || what.to_string())
                .overflow_hidden()
                .text_ellipsis()
                .tooltip(text_tip(words.clone()))
                .child(words)
        });
        div()
            .debug_selector(move || foot.to_string())
            .relative()
            .flex_none()
            .h(u(TERMINAL_FOOT_H))
            .pl(u(TERMINAL_PAD_X))
            .pr(u(8.))
            .flex()
            .items_center()
            .gap(u(8.))
            .border_t_1()
            .border_color(color(TERMINAL_FOOT_LINE))
            .child(div().flex_1().min_w_0().children(words))
            .child(self.send_button())
    }

    fn send_button(&self) -> AnyElement {
        let id = self.part("send");
        let label = send_label(self.branch.as_ref());
        if self.text.is_none() {
            return cut_to_fit(quiet_face(label, SIDE_NOTE))
                .debug_selector(move || id.to_string())
                .opacity(TERMINAL_SEND_PALE)
                .into_any_element();
        }
        let on = self.on.clone();
        cut_to_fit(quiet_button(id, label.clone(), SIDE_NOTE, self.agent))
            .tooltip(text_tip(label))
            .on_click(move |_, w, cx| on(TerminalCardHit::Send, w, cx))
            .into_any_element()
    }

    fn to_end(&self) -> Option<impl IntoElement + use<>> {
        let new_lines = self.new_lines?;
        let on = self.on.clone();
        let button = to_end_button(to_end_label(new_lines), self.agent)
            .bottom(gpui::relative(1.))
            .mb(u(TERMINAL_TO_END_ROOM - SHELL_ROW_H + 1.))
            .on_click(move |_, w, cx| on(TerminalCardHit::ToEnd, w, cx));
        Some(button)
    }

    fn question(&self, asked: &StillRunning) -> impl IntoElement + use<> {
        let (question, asks) = (self.part("question"), self.part("asked"));
        let words = self.part("words");
        let (w, h) = self.size;
        let answers_below = w < TERMINAL_ASK_BESIDE_W;
        let least = match answers_below {
            true => TERMINAL_ASK_BELOW_H,
            false => TERMINAL_FOOT_H,
        };
        let body = h - VIEW_CARD_TAB_H - 2. * WINDOW_BORDER;
        let below_button = body - TERMINAL_TO_END_ROOM;
        let to_end = self.to_end().filter(|_| below_button >= least);
        let room = if to_end.is_some() { below_button } else { body };
        div()
            .debug_selector(move || question.to_string())
            .occlude()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .min_h(u(TERMINAL_FOOT_H))
            .max_h(u(room))
            .pl(u(TERMINAL_PAD_X))
            .pr(u(8.))
            .py(u(5.))
            .flex()
            .when(answers_below, gpui::Styled::flex_col)
            .gap(u(8.))
            .border_t_1()
            .border_color(color(TERMINAL_FOOT_LINE))
            .rounded_b(u(WINDOW_RADIUS - WINDOW_BORDER))
            .bg(color(TERMINAL_ASK_BG))
            .child(
                div()
                    .id("terminal-asked")
                    .debug_selector(move || asks.to_string())
                    .when(!answers_below, gpui::Styled::flex_1)
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .child(
                        text(TYPE_SIDE_FACTS, TEXT)
                            .debug_selector(move || words.to_string())
                            .flex_none()
                            .my_auto()
                            .line_height(u(TERMINAL_ROW_H))
                            .whitespace_normal()
                            .child(asked.words()),
                    ),
            )
            .child(self.answers())
            .children(to_end)
    }

    fn answers(&self) -> Div {
        div()
            .flex_none()
            .flex()
            .items_center()
            .justify_end()
            .gap(u(8.))
            .child(
                self.answer(
                    "yes",
                    "Close",
                    TERMINAL_CLOSE_INK,
                    TerminalCardHit::CloseAnyway,
                )
                .bg(color(TERMINAL_CLOSE_BG)),
            )
            .child(
                self.answer("no", "Keep", TERMINAL_KEEP_INK, TerminalCardHit::Keep)
                    .hover(|s| s.bg(color(VIEWS_WIN_BTN_HOVER_BG)).text_color(color(CREAM))),
            )
    }

    fn answer(
        &self,
        name: &'static str,
        label: &'static str,
        ink: u32,
        hit: TerminalCardHit,
    ) -> gpui::Stateful<Div> {
        let (id, on) = (self.part(name), self.on.clone());
        quiet_face(label, ink)
            .px(u(11.))
            .id(name)
            .debug_selector(move || id.to_string())
            .cursor_pointer()
            .keeps_press()
            .on_click(move |_, w, cx| on(hit, w, cx))
    }
}

impl RenderOnce for TerminalCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = ElementId::from(("terminal-card", self.id));
        let line = match self.keys {
            true => TERMINAL_KEYS_LINE,
            false => self.agent.grey(CHAT_LINE),
        };
        let key = (id.clone(), "line");
        let line = motion::glide(key, color(line), motion::TERMINAL_KEYS, window, cx);
        let zoom = f32::from(window.rem_size()) / 16.;
        let (card, screen) = (self.part("card"), self.part("screen"));
        let (head, foot) = (self.head(), self.foot());
        let (foot, question) = match &self.asks {
            Some(asked) => (foot, Some(self.question(asked))),
            None => (foot.children(self.to_end()), None),
        };
        let (w, h) = self.size;
        let body = window_body(TERMINAL_BG, zoom)
            .shadow(vec![])
            .border_color(line)
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .debug_selector(move || screen.to_string())
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.screen),
            )
            .child(foot)
            .children(question);
        div()
            .id(id)
            .debug_selector(move || card.to_string())
            .map(|d| match self.fills {
                true => d.size_full(),
                false => d.w(u(w)).h(u(h)),
            })
            .flex()
            .flex_col()
            .child(head)
            .child(body)
    }
}

fn send_label(branch: Option<&SharedString>) -> SharedString {
    match branch {
        Some(name) => format!("Send to \u{201c}{name}\u{201d}").into(),
        None => "Send to chat".into(),
    }
}

fn cut_to_fit<E: Styled>(button: E) -> E {
    button
        .block()
        .flex_initial()
        .min_w_0()
        .max_w(gpui::relative(TERMINAL_SEND_MAX))
        .line_height(u(SHELL_ROW_H))
        .overflow_hidden()
        .text_ellipsis()
}

fn run_square() -> AnyElement {
    div()
        .flex_none()
        .mt(u(1.))
        .mx(u(1.))
        .child(turning_square(RUN_SQUARE, RUN_SQUARE_RADIUS, CREAM))
        .into_any_element()
}

pub(super) fn terminal_mark(mark: SideMark, lit: bool) -> AnyElement {
    match mark {
        SideMark::Running => run_square(),
        other => side_mark(other, lit),
    }
}

pub(super) fn run_badge() -> Div {
    div()
        .debug_selector(|| "symbol-runs".to_string())
        .absolute()
        .top(u(-1. - SYMBOL_RING_IN))
        .right(u(-1. - SYMBOL_RING_IN))
        .p(u(SYMBOL_RING_IN))
        .rounded(u(RUN_SQUARE_RADIUS + SYMBOL_RING_IN))
        .bg(color(SYMBOL_RING_BG))
        .child(
            div()
                .size(u(RUN_SQUARE))
                .rounded(u(RUN_SQUARE_RADIUS))
                .bg(color(CREAM)),
        )
}

#[cfg(test)]
mod tests;
