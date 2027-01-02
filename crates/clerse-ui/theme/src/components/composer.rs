use super::content::{sent_name, text_glyph, text_name};
use super::copies::{AFTER_FOLDERS, CopiesHandler, copy_pill};
use super::error_words::ErrorWords;
use super::folders::{FolderHandler, ICON_ONLY_W};
use super::later::{LaterMenu, later_clock, missed};
use super::model_picker::LONG_NAME;
use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use gpui::{
    AnyElement, App, Bounds, Div, HighlightStyle, InteractiveElement, IntoElement, ParentElement,
    Pixels, Point, RenderImage, RenderOnce, SharedString, StatefulInteractiveElement, Styled,
    StyledText, Window, anchored, deferred, div, prelude::FluentBuilder,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

fn refused_words(words: &str, key: Option<&str>) -> StyledText {
    let lighter = HighlightStyle {
        color: Some(color(TEXT)),
        ..Default::default()
    };
    let key = key.and_then(|key| words.match_indices(key).next());
    let lit = key.map(|(at, key)| (at..at + key.len(), lighter));
    StyledText::new(words.to_string()).with_highlights(lit)
}

fn status_line(said: &ComposerStatus) -> impl IntoElement + use<> {
    let status = match &said.tone {
        Tone::Said | Tone::Answer => composer_status(StyledText::new(said.words.clone())),
        Tone::News => news_status(&said.words),
        Tone::AlsoOpen => {
            let words = div().whitespace_normal().child(said.words.clone());
            whole_status(words).text_right()
        }
        Tone::Blocked => whole_status(StyledText::new(said.words.clone())).text_right(),
        Tone::Failed { folder } => whole_status(ErrorWords::new(&said.words, folder.as_deref())),
        Tone::Refused { key } => composer_status(refused_words(&said.words, *key)),
    };
    status
        .id("composer-status-tip")
        .when(said.words.chars().count() > LONG_STATUS, |d| {
            d.tooltip(text_tip(said.words.clone()))
        })
}

fn status_row(said: &ComposerStatus, agent: AgentLook, on: &Option<HitHandler>) -> Div {
    let row = div().flex().child(status_line(said));
    match said.tone {
        Tone::AlsoOpen => row.child(also_open_buttons(agent, on)),
        _ => row,
    }
}

fn also_open_buttons(agent: AgentLook, on: &Option<HitHandler>) -> Div {
    let button = |id, label: &'static str, ink, hit| {
        let button = quiet_button(id, label, ink, agent).h(u(ALSO_OPEN_BUTTON_H));
        let on = on.clone();
        button.when_some(on, |d, on| d.on_click(move |_, w, cx| on(hit, w, cx)))
    };
    let branch = button(
        "also-open-branch",
        "Branch here",
        TEXT,
        ComposerHit::BranchHere,
    );
    let send = button(
        "also-open-send",
        "Send anyway",
        TEXT_SECONDARY,
        ComposerHit::SendAnyway,
    );
    div()
        .flex_none()
        .self_center()
        .my(u((TYPE_LABEL * STATUS_LINE - ALSO_OPEN_BUTTON_H) / 2.))
        .pr(u(STATUS_PAD_RIGHT))
        .flex()
        .gap(u(2.))
        .child(branch.bg(color(agent.grey(CHAT_CONTROL))))
        .child(send)
}

pub fn composer_status(words: StyledText) -> Div {
    div()
        .debug_selector(|| "composer-status".into())
        .relative()
        .flex_1()
        .min_w_0()
        .h(u(TYPE_LABEL * STATUS_LINE))
        .child(
            status_text(words)
                .absolute()
                .top_0()
                .left(u(STATUS_PAD_LEFT))
                .right(u(STATUS_PAD_RIGHT))
                .truncate()
                .text_right(),
        )
}

fn news_status(words: &str) -> Div {
    let line = |line: &str| composer_status(StyledText::new(line.to_owned())).flex_none();
    let lines = div().flex_1().min_w_0().flex().flex_col();
    lines.children(words.lines().map(line))
}

fn whole_status(words: impl IntoElement) -> Div {
    div()
        .debug_selector(|| "composer-status".into())
        .flex_1()
        .min_w_0()
        .pl(u(STATUS_PAD_LEFT))
        .pr(u(STATUS_PAD_RIGHT))
        .child(status_text(words))
}

fn status_text(words: impl IntoElement) -> Div {
    text(TYPE_LABEL, TEXT_SECONDARY)
        .line_height(gpui::relative(STATUS_LINE))
        .child(words)
}

const STATUS_LINE: f32 = 1.25;

const ALSO_OPEN_BUTTON_H: f32 = 20.;

const ALSO_OPEN_MIN_W: f32 = 282.;

const STATUS_PAD_LEFT: f32 = 12.;

const STATUS_PAD_RIGHT: f32 = 4.;

const PILL_GIVES_WAY: f32 = 1000.;

const ROOMY_NAME: usize = 12;

const LONG_STATUS: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerHit {
    Send,
    Stop,
    QueueEdit,
    QueueClear,
    Chip(usize),
    OpenChip(usize),
    PressChips,
    Attach,
    Model,
    Context,
    Pick(usize),
    Picker(PickAt),
    PickerHover(PickAt),
    Dismiss,
    Suggest(SuggestHit),
    BranchHere,
    SendAnyway,
    Press,
    Type,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerMenu {
    Attach,
    Context,
    Folders,
    Copies,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChipMark {
    File { open: Option<TextPanel> },
    Picture(Option<Arc<RenderImage>>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct FileChip {
    pub name: SharedString,
    pub mark: ChipMark,
}

pub type HitHandler = Rc<dyn Fn(ComposerHit, &mut Window, &mut App)>;

pub struct FullComposer {
    pub fill: u32,
    pub agent: AgentLook,
    pub branch: SharedString,
    pub mode: SharedString,
    pub context: ContextMeter,
    pub model: SharedString,
    pub effort: SharedString,
    pub busy: bool,
    pub turn: bool,
    pub agents: Ends,
    pub quiet: bool,
    pub status: Option<ComposerStatus>,
}

#[derive(Clone, PartialEq)]
pub struct ComposerStatus {
    pub words: SharedString,
    pub tone: Tone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tone {
    Said,
    Answer,
    News,
    Blocked,
    Failed { folder: Option<String> },
    Refused { key: Option<&'static str> },
    AlsoOpen,
}

#[derive(IntoElement)]
pub struct CompactComposer {
    text_area: AnyElement,
    agent: AgentLook,
    large: bool,
}

pub fn compact_composer(text_area: impl IntoElement, agent: AgentLook) -> CompactComposer {
    CompactComposer {
        text_area: text_area.into_any_element(),
        agent,
        large: false,
    }
}

impl CompactComposer {
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }
}

impl RenderOnce for CompactComposer {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (h, pl, size, send) = if self.large {
            (50., 16., TYPE_BODY, (32., 16., 8.))
        } else {
            (38., 13., TYPE_SMALL_WINDOW, (24., 12., 6.))
        };
        div()
            .w_full()
            .h(u(h))
            .pl(u(pl))
            .pr(u(9.))
            .flex()
            .items_center()
            .justify_between()
            .rounded(u(10.))
            .bg(color(self.agent.grey(CHAT_BOX)))
            .text_color(color(TEXT_HINT))
            .font_family(ui_font())
            .text_size(u(size))
            .child(self.text_area)
            .child(send_button(send.0, send.1, send.2))
    }
}

#[derive(IntoElement)]
pub struct Composer {
    text_area: AnyElement,
    full: FullComposer,
    on_hit: Option<HitHandler>,
    menu: Option<(ComposerMenu, Vec<PopoverRow>, Option<usize>)>,
    picker: Option<PickerView>,
    context: Option<ContextData>,
    queue: Vec<SharedString>,
    queue_stays: bool,
    chips: Vec<FileChip>,
    cue: Option<SharedString>,
    suggest: Option<(AnyElement, Point<f32>)>,
    empty: Option<f32>,
    off: bool,
    folders: Option<(Rc<[Folder]>, FolderHandler)>,
    later: Option<(LaterMark, Option<LaterView>, OnLater)>,
    missed: Option<Div>,
    copies: Option<(Rc<Copies>, CopiesHandler)>,
}

pub fn composer_cue(words: impl Into<SharedString>) -> Div {
    text(TYPE_META, TEXT_SECONDARY)
        .line_height(gpui::relative(1.4))
        .whitespace_normal()
        .debug_selector(|| "composer-cache-cue".into())
        .child(words.into())
}

impl Composer {
    pub fn full(text_area: impl IntoElement, state: FullComposer) -> Self {
        Composer {
            text_area: text_area.into_any_element(),
            full: state,
            on_hit: None,
            menu: None,
            picker: None,
            context: None,
            queue: vec![],
            queue_stays: false,
            chips: vec![],
            cue: None,
            suggest: None,
            empty: None,
            off: false,
            folders: None,
            later: None,
            missed: None,
            copies: None,
        }
    }
    pub fn folders(
        mut self,
        folders: Rc<[Folder]>,
        on: impl Fn(FolderHit, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.folders = Some((folders, Rc::new(on)));
        self
    }
    pub fn later(mut self, mark: LaterMark, menu: Option<LaterView>, on: OnLater) -> Self {
        self.later = Some((mark, menu, on));
        self
    }
    pub fn missed(mut self, rows: Missed, on: &OnLater) -> Self {
        let pads = (COMPOSER_PAD_X, COMPOSER_PAD_TOP, COMPOSER_GAP);
        self.missed = Some(missed(rows, pads, on));
        self
    }
    pub fn copies(
        mut self,
        copies: Rc<Copies>,
        on: impl Fn(CopiesHit, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.copies = Some((copies, Rc::new(on)));
        self
    }
    pub fn empty(mut self, grown: f32) -> Self {
        self.empty = Some(grown);
        self
    }
    pub fn off(mut self) -> Self {
        self.off = true;
        self
    }
    pub fn on_hit(mut self, f: impl Fn(ComposerHit, &mut Window, &mut App) + 'static) -> Self {
        self.on_hit = Some(Rc::new(f));
        self
    }
    pub fn queue<'a>(mut self, texts: impl IntoIterator<Item = &'a str>, stays: bool) -> Self {
        self.queue = texts.into_iter().flat_map(paragraphs).collect();
        self.queue_stays = stays;
        self
    }
    pub fn chips(mut self, chips: Vec<FileChip>) -> Self {
        self.chips = chips;
        self
    }
    pub fn menu(mut self, at: ComposerMenu, rows: Vec<PopoverRow>, cursor: Option<usize>) -> Self {
        self.menu = Some((at, rows, cursor));
        self
    }
    pub fn picker(mut self, view: Option<PickerView>) -> Self {
        self.picker = view;
        self
    }
    pub fn context(mut self, data: ContextData) -> Self {
        self.context = Some(data);
        self
    }
    pub fn cue(mut self, cue: Option<SharedString>) -> Self {
        self.cue = cue;
        self
    }
    pub fn suggest(mut self, list: AnyElement, at: Point<f32>) -> Self {
        self.suggest = Some((list, at));
        self
    }
}

fn on_press<E: InteractiveElement>(d: E, hit: ComposerHit, on: &HitHandler) -> E {
    let on = on.clone();
    d.on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
        cx.stop_propagation();
        on(hit, w, cx);
    })
}

fn clickable(
    d: Div,
    id: &'static str,
    hit: ComposerHit,
    on: &Option<HitHandler>,
    hover: impl FnOnce(gpui::StyleRefinement) -> gpui::StyleRefinement,
) -> AnyElement {
    clickable_tip(d, id, hit, on, hover, None)
}

fn clickable_tip(
    d: Div,
    id: &'static str,
    hit: ComposerHit,
    on: &Option<HitHandler>,
    hover: impl FnOnce(gpui::StyleRefinement) -> gpui::StyleRefinement,
    tip: Option<SharedString>,
) -> AnyElement {
    match on {
        Some(h) => {
            let h = h.clone();
            on_press(d.id(id), ComposerHit::Press, &h)
                .debug_selector(move || id.to_string())
                .cursor_pointer()
                .hover(hover)
                .when_some(tip, |d, t| d.tooltip(text_tip(t)))
                .on_click(move |_, w, cx| h(hit, w, cx))
                .into_any_element()
        }
        None => d.into_any_element(),
    }
}

fn pressable(
    d: Div,
    id: &'static str,
    hit: ComposerHit,
    on: &Option<HitHandler>,
    hover: impl FnOnce(gpui::StyleRefinement) -> gpui::StyleRefinement,
) -> AnyElement {
    match on {
        Some(h) => {
            let h = h.clone();
            div()
                .flex_none()
                .size(u(34.))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    on_press(d.id(id), ComposerHit::Press, &h)
                        .debug_selector(move || id.to_string())
                        .cursor_pointer()
                        .hover(hover)
                        .active(|s| s.size(u(34. * SEND_PRESS_SCALE)))
                        .on_click(move |_, w, cx| h(hit, w, cx)),
                )
                .into_any_element()
        }
        None => d.into_any_element(),
    }
}

const SEND_PRESS_SCALE: f32 = 0.9;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ends {
    pub helpers: usize,
    pub agents: usize,
}

impl Ends {
    pub fn all(self) -> usize {
        self.helpers + self.agents
    }
}

fn stop_tip(turn: bool, ends: Ends) -> Option<String> {
    let some = |n: usize, one: &str| {
        let s = if n == 1 { "" } else { "s" };
        (n > 0).then(|| format!("{n} {one}{s}"))
    };
    let what = if turn { "Stop, also ends" } else { "Stop" };
    let of = [some(ends.helpers, "helper"), some(ends.agents, "agent")];
    let of: Vec<_> = of.into_iter().flatten().collect();
    (!of.is_empty()).then(|| format!("{what} {}", of.join(" and ")))
}

fn send_button_full(busy: bool, fill: u32, ink: u32) -> Div {
    let mark = if busy {
        div()
            .size(u(11.))
            .rounded(u(2.5))
            .bg(color(ink))
            .into_any_element()
    } else {
        icon(Icon::ArrowUpBold, u(17.), color(ink)).into_any_element()
    };
    div()
        .size(u(34.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(11.))
        .bg(color(fill))
        .child(mark)
}

fn chip_row(mut chips: Vec<FileChip>, agent: AgentLook, on: &Option<HitHandler>) -> Div {
    let open = chips.iter_mut().find_map(|chip| match &mut chip.mark {
        ChipMark::File { open } => open.take(),
        ChipMark::Picture(_) => None,
    });
    let presses = on.clone().filter(|_| open.is_some());
    div()
        .when_some(presses, |d, on| {
            d.capture_any_mouse_down(move |e, w, cx| {
                if e.button == gpui::MouseButton::Left {
                    on(ComposerHit::PressChips, w, cx);
                }
            })
        })
        .flex()
        .flex_wrap()
        .gap(u(6.))
        .children(
            chips
                .into_iter()
                .enumerate()
                .map(|(i, FileChip { name, mark })| {
                    let group = SharedString::from(format!("composer-chip-{i}"));
                    let x = div()
                        .flex_none()
                        .size(u(18.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(u(4.))
                        .child(
                            icon(Icon::X, u(11.), color(TEXT_PLACEHOLDER))
                                .group_hover(group.clone(), |s| s.text_color(color(TEXT))),
                        );
                    let x = match on {
                        Some(h) => {
                            let h = h.clone();
                            on_press(x.id(("composer-chip-x", i)), ComposerHit::Press, &h)
                                .debug_selector(move || format!("composer-chip-x-{i}"))
                                .cursor_pointer()
                                .hover(move |s| s.bg(color(agent.grey(RAISED_BUTTON_FILL))))
                                .on_click(move |_, w, cx| h(ComposerHit::Chip(i), w, cx))
                                .into_any_element()
                        }
                        None => x.into_any_element(),
                    };
                    let glyph = |i| icon(i, u(11.), color(TEXT_PLACEHOLDER));
                    let opens = on
                        .as_ref()
                        .filter(|_| matches!(mark, ChipMark::File { .. }));
                    let file_glyph = text_glyph(&name);
                    let name = match &mark {
                        ChipMark::File { .. } => text_name(&name),
                        ChipMark::Picture(_) => sent_name(TYPE_META, TEXT, name),
                    };
                    let (pad_left, mark) = match mark {
                        ChipMark::File { .. } => (8., glyph(file_glyph).into_any_element()),
                        ChipMark::Picture(thumb) => {
                            let square = div()
                                .debug_selector(move || format!("composer-chip-thumb-{i}"))
                                .flex_none()
                                .size(u(CHIP_THUMB))
                                .flex()
                                .items_center()
                                .justify_center();
                            let square = match thumb {
                                Some(p) => square.child(
                                    gpui::img(p)
                                        .size(u(CHIP_THUMB))
                                        .rounded(u(CHIP_THUMB_RADIUS)),
                                ),
                                None => square.child(glyph(Icon::Image)),
                            };
                            (3., square.into_any_element())
                        }
                    };
                    div()
                        .id(("composer-chip", i))
                        .debug_selector(move || format!("composer-chip-{i}"))
                        .when_some(opens.cloned(), |d, h| {
                            on_press(d, ComposerHit::Press, &h)
                                .cursor_pointer()
                                .on_click(move |_, w, cx| h(ComposerHit::OpenChip(i), w, cx))
                        })
                        .group(group)
                        .h(u(24.))
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .pl(u(pad_left))
                        .pr(u(4.))
                        .rounded(u(6.))
                        .bg(color(agent.grey(CHAT_CONTROL)))
                        .child(mark)
                        .child(name)
                        .child(x)
                }),
        )
        .children(open.map(|panel| panel.agent(agent)))
}

pub const QUEUE_EDIT_TIP: &str = "Edit (\u{2191} in an empty box)";
pub const QUEUE_REMOVE_TIP: &str = "Remove";

fn paragraphs(text: &str) -> Vec<SharedString> {
    let text = clerse_math::doc::as_typed(text);
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let paragraphs = lines.split(|l| l.is_empty()).filter(|p| !p.is_empty());
    paragraphs.map(|p| p.join(" ").into()).collect()
}

fn queue_tray(
    lines: Vec<SharedString>,
    stays: bool,
    agent: AgentLook,
    on: &Option<HitHandler>,
) -> AnyElement {
    let hover = color(agent.grey(RAISED_BUTTON_FILL));
    let more = lines.len().saturating_sub(QUEUE_LINES);
    let rows = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(u(2.))
        .children(
            lines
                .into_iter()
                .take(QUEUE_LINES)
                .enumerate()
                .map(|(i, l)| {
                    text(TYPE_BODY, TEXT_PROSE)
                        .debug_selector(move || format!("queue-row-{i}"))
                        .line_height(gpui::relative(1.45))
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(l)
                }),
        )
        .children((more > 0).then(|| {
            motion::play(
                mono(TYPE_META, TEXT_PLACEHOLDER)
                    .debug_selector(|| "queue-more".into())
                    .relative()
                    .child(format!("+{more} more")),
                ("queue-more", more),
                motion::QUEUE_MORE,
                |d, t| d.top(u(motion::QUEUE_MORE_RISE * (1. - t))).opacity(t),
            )
        }));
    let edit = clickable_tip(
        text(TYPE_META, TEXT_SECONDARY)
            .flex_none()
            .px(u(7.))
            .py(u(1.))
            .rounded(u(6.))
            .child("edit"),
        "queue-edit",
        ComposerHit::QueueEdit,
        on,
        move |s| s.bg(hover).text_color(color(TEXT)),
        Some(QUEUE_EDIT_TIP.into()),
    );
    let clear = clickable_tip(
        div()
            .group("queue-clear")
            .flex_none()
            .size(u(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(6.))
            .child(
                icon(Icon::X, u(13.), color(TEXT_PLACEHOLDER))
                    .group_hover("queue-clear", |s| s.text_color(color(TEXT))),
            ),
        "queue-clear",
        ComposerHit::QueueClear,
        on,
        move |s| s.bg(hover),
        Some(QUEUE_REMOVE_TIP.into()),
    );
    let tray = div()
        .flex()
        .items_baseline()
        .gap(u(10.))
        .mx(u(-COMPOSER_PAD_X))
        .mt(u(-COMPOSER_PAD_TOP))
        .mb(u(-3.))
        .pl(u(18.))
        .pr(u(12.))
        .py(u(11.))
        .border_b_1()
        .border_color(color(agent.grey(CHAT_LINE)))
        .rounded_tr(u(14.))
        .child(
            mono(TYPE_SMALL_WINDOW, TEXT_PLACEHOLDER)
                .font_weight(WEIGHT_MEDIUM)
                .flex_none()
                .child("Queue"),
        )
        .child(rows)
        .child(edit)
        .children((!stays).then_some(clear));
    motion::play(
        tray.relative(),
        "queue-tray-in",
        motion::QUEUE_IN,
        |d, t| d.top(u(motion::QUEUE_IN_RISE * (1. - t))).opacity(t),
    )
}

const LATER_GAP: f32 = 11.;

fn box_fill(mode: &str) -> Grey {
    match mode {
        "insert" => PILL_FOCUS,
        _ => CHAT_BOX,
    }
}

const COMPOSER_PAD_X: f32 = 18.;
const COMPOSER_PAD_TOP: f32 = 17.;
const COMPOSER_PAD_BOTTOM: f32 = 14.;
const COMPOSER_GAP: f32 = 15.;
const COMPOSER_RADIUS: f32 = 14.;
const EMPTY_PAD_X: f32 = 20.;
const EMPTY_PAD_TOP: f32 = 18.;
const EMPTY_PAD_BOTTOM: f32 = 15.;
const EMPTY_RADIUS: f32 = 18.;
const EMPTY_STATUS_GAP: f32 = 12.;
pub const EMPTY_COMPOSER_GROWTH: f32 =
    EMPTY_PAD_TOP + EMPTY_PAD_BOTTOM - COMPOSER_PAD_TOP - COMPOSER_PAD_BOTTOM;

const QUEUE_LINES: usize = 3;

fn send_button(size: f32, icon_size: f32, radius: f32) -> Div {
    div()
        .size(u(size))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(radius))
        .bg(color(SEGMENT_SELECTED))
        .child(icon(Icon::ArrowUp, u(icon_size), color(TEXT_HINT)))
}

fn mode_tag(mode: &str, agent: AgentLook) -> Div {
    let (letter, fill, fg) = match mode {
        "insert" | "add-project" => ("I", agent.colours().key, agent.colours().key_ink),
        "request" => ("R", MODE_REQUEST, MODE_REQUEST_TEXT),
        _ => ("N", agent.grey(CHAT_CONTROL), TEXT_SECONDARY),
    };
    mono(TYPE_MODE_TAG, fg)
        .font_weight(WEIGHT_SEMIBOLD)
        .flex_none()
        .size(u(MODE_TAG))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(5.))
        .bg(color(fill))
        .child(letter)
}

const CTX_FROM_METER: f32 = 40.;
const CTX_ABOVE_BOX: f32 = 10.;
pub const COMPOSER_BELOW: f32 = 16.;

#[derive(Clone, Default)]
struct Geo {
    boxed: Rc<Cell<Bounds<Pixels>>>,
    meter: Rc<Cell<Pixels>>,
}

fn meter_probe(row: Rc<Cell<Bounds<Pixels>>>, cell: Rc<Cell<Pixels>>) -> impl IntoElement {
    let at = move |b: Bounds<Pixels>, _: &mut Window, _: &mut App| {
        cell.set(row.get().right() - b.right());
    };
    (gpui::canvas(at, |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0())
    .size_full()
}

fn probe(cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    gpui::canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

struct Head {
    fill: u32,
    agent: AgentLook,
    branch: SharedString,
    status: Option<ComposerStatus>,
    on: Option<HitHandler>,
}

impl PartialEq for Head {
    fn eq(&self, other: &Self) -> bool {
        (self.fill, self.agent, self.on.is_some()) == (other.fill, other.agent, other.on.is_some())
            && self.branch == other.branch
            && self.status == other.status
    }
}

fn head(shows: &Head, _: &mut Window, _: &mut App) -> AnyElement {
    let tab = folder_tab(COMPOSER_TAB_H, false)
        .agent(shows.agent)
        .plain()
        .pad_left(10.)
        .pad_right(28.)
        .child(
            mono(TYPE_META, TEXT)
                .debug_selector(|| "composer-branch".into())
                .max_w(u(CRUMB_BRANCH_MAX_W))
                .truncate()
                .child(shows.branch.clone()),
        );
    let beside_tab = (COMPOSER_TAB_H - TYPE_LABEL * STATUS_LINE) / 2.;
    let status = |said: &ComposerStatus| {
        let min_w = match said.tone {
            Tone::AlsoOpen => ALSO_OPEN_MIN_W,
            _ => 0.,
        };
        let row = status_row(said, shows.agent, &shows.on);
        row.flex_1().min_w(u(min_w)).py(u(beside_tab))
    };
    div()
        .flex()
        .items_end()
        .when(shows.status.is_some(), |d| d.bg(color(shows.fill)))
        .child(div().flex_shrink_1().min_w_0().child(tab))
        .children(shows.status.as_ref().map(status))
        .into_any_element()
}

struct Controls {
    mode: SharedString,
    context: ContextMeter,
    model: SharedString,
    effort: SharedString,
    busy: bool,
    turn: bool,
    agents: Ends,
    quiet: bool,
    off: bool,
    on: Option<HitHandler>,
    folders: Option<Rc<[Folder]>>,
    on_folder: Option<FolderHandler>,
    later: Option<(LaterMark, OnLater)>,
    copies: Option<Rc<Copies>>,
    on_copy: Option<CopiesHandler>,
    meter: Rc<Cell<Pixels>>,
    boxed: Rc<Cell<Bounds<Pixels>>>,
}

impl PartialEq for Controls {
    fn eq(&self, other: &Self) -> bool {
        let all = |c: &Self| {
            let (busy, quiet, off) = ((c.busy, c.turn), c.quiet, c.off);
            (c.agents, busy, quiet, off, c.on.is_some())
        };
        all(self) == all(other)
            && self.mode == other.mode
            && self.context == other.context
            && self.model == other.model
            && self.effort == other.effort
            && self.folders == other.folders
            && self.later.as_ref().map(|l| l.0) == other.later.as_ref().map(|l| l.0)
            && self.copies == other.copies
    }
}

fn controls(
    st: &Controls,
    attach: Option<(Vec<PopoverRow>, Option<usize>)>,
    picker: Option<PickerView>,
    open: Option<ComposerMenu>,
) -> Div {
    let gap = |w: f32| div().flex_basis(u(w)).flex_shrink_1().min_w_0();
    let (off, on) = (st.off, st.on.clone());
    let agent = st.context.agent;
    let hover = color(agent.grey(CHAT_CONTROL));
    let plus = clickable(
        div()
            .group("composer-attach")
            .flex_none()
            .size(u(24.))
            .m(u(-3.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(5.))
            .child(
                icon(Icon::Plus, u(14.), color(TEXT_SECONDARY))
                    .group_hover("composer-attach", |s| s.text_color(color(TEXT))),
            ),
        "composer-attach",
        ComposerHit::Attach,
        &on,
        move |s| s.bg(hover),
    );
    let name = text(TYPE_LABEL, TEXT)
        .min_w_0()
        .debug_selector(|| "composer-model-name".into());
    let name = match st.effort.is_empty() {
        true => name.truncate().child(st.model.clone()),
        false => name
            .flex()
            .child(div().min_w_0().truncate().child(st.model.clone()))
            .child(
                div()
                    .debug_selector(|| "composer-effort".to_string())
                    .flex_none()
                    .ml(u(3.))
                    .text_color(color(TEXT_PLACEHOLDER))
                    .child(st.effort.clone()),
            ),
    };
    let whole = (st.model.chars().count() > LONG_NAME).then(|| st.model.clone());
    let gives_way = st.model.chars().count() + st.effort.chars().count() > ROOMY_NAME;
    let model = clickable_tip(
        div()
            .map(|d| match gives_way {
                true => d.min_w_0(),
                false => d.flex_none(),
            })
            .flex()
            .items_center()
            .gap(u(6.))
            .px(u(6.))
            .mx(u(-6.))
            .py(u(3.))
            .my(u(-3.))
            .rounded(u(6.))
            .child(name)
            .child(icon(Icon::ChevronDown, u(12.), color(TEXT)).flex_none()),
        "composer-model",
        ComposerHit::Model,
        &on,
        move |s| s.bg(hover),
        whole,
    );
    let ctx_tip = if st.context.label.is_empty() {
        "Context: how much of the model's window this chat has used".to_string()
    } else {
        format!(
            "Context: how much of the model's window this chat has used ({} tokens)",
            st.context.label
        )
    };
    let meter = clickable(
        div()
            .flex_none()
            .p(u(3.))
            .m(u(-3.))
            .group(METER_GROUP)
            .child(st.context.clone()),
        "composer-context",
        ComposerHit::Context,
        &on,
        |s| s,
    );
    let meter = div()
        .id("composer-context-tip")
        .tooltip(text_tip(ctx_tip))
        .child(meter)
        .into_any_element();
    let own = agent.colours();
    let (fill, ink, hover) = match st.quiet {
        true => (SEND_QUIET, SEND_QUIET_INK, SEND_QUIET),
        false => (own.send, own.send_ink, own.send_hover),
    };
    let send = pressable(
        send_button_full(st.busy, fill, ink),
        if st.busy {
            "composer-stop"
        } else {
            "composer-send"
        },
        if st.busy {
            ComposerHit::Stop
        } else {
            ComposerHit::Send
        },
        &on,
        move |s| s.bg(color(hover)),
    );
    let send = match stop_tip(st.turn, st.agents).filter(|_| st.busy) {
        Some(tip) => div()
            .id("composer-stop-tip")
            .flex_none()
            .tooltip(text_tip(tip))
            .child(send)
            .into_any_element(),
        None => send,
    };
    let model = model_picker(model, picker, agent, on.clone());
    let plus = match attach {
        Some((rows, cursor)) => {
            let mut p = popover("composer-attach-menu", plus, rows, cursor)
                .agent(agent)
                .width(ATTACH_MENU_W)
                .nudge(ATTACH_MENU_NUDGE.0, ATTACH_MENU_NUDGE.1);
            if let Some(h) = &on {
                let (a, b) = (h.clone(), h.clone());
                p = p
                    .on_pick(move |i, w, cx| a(ComposerHit::Pick(i), w, cx))
                    .on_dismiss(move |w, cx| b(ComposerHit::Dismiss, w, cx));
            }
            p.into_any_element()
        }
        None => plus,
    };
    let folders = st.folders.clone().map(|folders| {
        let pill = folder_pill(
            "composer-folders",
            folders,
            open == Some(ComposerMenu::Folders),
            agent,
        );
        let pill = match st.on_folder.clone() {
            Some(f) => pill.on_hit(move |hit, w, cx| f(hit, w, cx)),
            None => pill,
        };
        let mut gives_way = div().flex().min_w(u(ICON_ONLY_W)).child(pill);
        gives_way.style().flex_shrink = Some(PILL_GIVES_WAY);
        match &on {
            Some(on) => on_press(gives_way, ComposerHit::Press, on),
            None => gives_way,
        }
    });
    let later = st.later.as_ref().map(|(mark, on_later)| {
        let ring = agent.grey(box_fill(&st.mode));
        let clock = div().child(later_clock(*mark, ring, agent, on_later));
        match &on {
            Some(on) => on_press(clock, ComposerHit::Press, on),
            None => clock,
        }
    });
    let to_send = match later {
        Some(clock) => [
            Some(gap(LATER_GAP)),
            Some(div().flex_none().child(clock)),
            Some(gap(LATER_GAP)),
        ],
        None => [Some(gap(18.)), None, None],
    };
    let copies = st.copies.clone().map(|copies| {
        let open = open == Some(ComposerMenu::Copies);
        let (boxed, on_copy) = (st.boxed.clone(), st.on_copy.clone());
        let pill = copy_pill("composer-copies", copies, open, agent, boxed, on_copy);
        let pill = div().flex_none().child(pill);
        match &on {
            Some(on) => on_press(pill, ComposerHit::Press, on),
            None => pill,
        }
    });
    let after = |w: f32| div().flex_none().w(u(w));
    let beside = after(if folders.is_some() {
        AFTER_FOLDERS
    } else {
        12.
    });
    let mode = st.mode.clone();
    let mode_tip = match mode.as_ref() {
        "insert" | "add-project" => "insert",
        "request" => "request",
        _ => "normal",
    };
    let mode = div()
        .id("composer-mode")
        .tooltip(text_tip(mode_tip))
        .child(mode_tag(&mode, agent));
    let row = Rc::new(Cell::new(Bounds::default()));
    div()
        .relative()
        .child(probe(row.clone()))
        .flex()
        .items_center()
        .min_w_0()
        .when(off, |d| d.opacity(COMPOSER_OFF_OPACITY))
        .child(mode)
        .child(gap(12.))
        .child(plus)
        .children(folders.map(|pill| [gap(12.), pill]).into_iter().flatten())
        .children(copies.map(|pill| [beside, pill]).into_iter().flatten())
        .child(div().flex_1().min_w(u(8.)))
        .child(
            div()
                .flex_none()
                .relative()
                .child(meter)
                .child(meter_probe(row, st.meter.clone())),
        )
        .child(gap(16.))
        .child(model)
        .children(to_send.into_iter().flatten())
        .child(send)
}

impl RenderOnce for Composer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let suggesting = self.suggest.is_some();
        let st = self.full;
        let off = self.off;
        let on = self.on_hit.filter(|_| !off);
        let fill = box_fill(&st.mode);
        let ctx_open = matches!(&self.menu, Some((ComposerMenu::Context, _, _)));
        let listed = (self.menu.as_ref().map(|(menu, ..)| *menu))
            .filter(|menu| matches!(menu, ComposerMenu::Folders | ComposerMenu::Copies));
        let geo = window
            .use_keyed_state("composer-geo", cx, |_, _| Geo::default())
            .read(cx)
            .clone();
        let place = window.cached_view_place(window.current_view());
        let box_at = place.bounds(geo.boxed.get());
        let rem = window.rem_size();
        let grown = self.empty.unwrap_or(0.);
        let way = |from: f32, to: f32| from + (to - from) * grown;
        let pad_x = way(COMPOSER_PAD_X, EMPTY_PAD_X);
        let meter_right =
            box_at.right() - u(pad_x).to_pixels(rem).round() - geo.meter.get() * place.scale;
        let ctx_at = gpui::point(
            meter_right + u(CTX_FROM_METER).to_pixels(rem),
            box_at.top() - u(CTX_ABOVE_BOX).to_pixels(rem),
        );
        let ctx_foot = match self.empty {
            Some(_) => window.viewport_size().height,
            None => box_at.bottom() + u(COMPOSER_BELOW).to_pixels(rem),
        };
        let attach = match self.menu {
            Some((ComposerMenu::Attach, rows, cursor)) => Some((rows, cursor)),
            Some((ComposerMenu::Context | ComposerMenu::Folders | ComposerMenu::Copies, ..))
            | None => None,
        };
        let kept_on = on.clone().map(|on| {
            let through = |cell: Rc<std::cell::RefCell<HitHandler>>| -> HitHandler {
                Rc::new(move |hit, w, cx| {
                    let on = cell.borrow().clone();
                    on(hit, w, cx);
                })
            };
            newest_handler("composer-on".into(), on, through, window)
        });
        let later_on = self.later.filter(|_| !off).map(|(mark, menu, on)| {
            let through = |cell: Rc<std::cell::RefCell<OnLater>>| -> OnLater {
                Rc::new(move |hit, w, cx| {
                    let on = cell.borrow().clone();
                    on(hit, w, cx);
                })
            };
            let on = newest_handler("composer-later-on".into(), on, through, window);
            (mark, menu, on)
        });
        let shows = Controls {
            mode: st.mode,
            context: ContextMeter {
                agent: st.agent,
                open: ctx_open,
                ..st.context
            },
            model: st.model,
            effort: st.effort,
            busy: st.busy,
            turn: st.turn,
            agents: st.agents,
            quiet: st.quiet,
            off,
            on: kept_on.clone(),
            folders: self.folders.as_ref().map(|(folders, _)| folders.clone()),
            on_folder: self.folders.filter(|_| !off).map(|(_, on)| {
                let through = |cell: Rc<std::cell::RefCell<FolderHandler>>| -> FolderHandler {
                    Rc::new(move |hit, w, cx| {
                        let on = cell.borrow().clone();
                        on(hit, w, cx);
                    })
                };
                newest_handler("composer-folders-on".into(), on, through, window)
            }),
            later: later_on.as_ref().map(|(mark, _, on)| (*mark, on.clone())),
            copies: self.copies.as_ref().map(|(copies, _)| copies.clone()),
            on_copy: self.copies.filter(|_| !off).map(|(_, on)| {
                let through = |cell: Rc<std::cell::RefCell<CopiesHandler>>| -> CopiesHandler {
                    Rc::new(move |hit, w, cx| {
                        let on = cell.borrow().clone();
                        on(hit, w, cx);
                    })
                };
                newest_handler("composer-copies-on".into(), on, through, window)
            }),
            meter: geo.meter.clone(),
            boxed: geo.boxed.clone(),
        };
        let opened = (attach.is_some() || self.picker.is_some() || listed.is_some())
            .then(|| controls(&shows, attach, self.picker, listed).into_any_element());
        let mut controls = gpui::kept("composer-controls", gpui::px(0.), shows, |shows, _, _| {
            controls(shows, None, None, None).into_any_element()
        });
        if let Some(opened) = opened {
            controls = controls.instead(opened);
        }
        let empty = self.empty.is_some();
        let pad_top = way(COMPOSER_PAD_TOP, EMPTY_PAD_TOP);
        let pad_bottom = way(COMPOSER_PAD_BOTTOM, EMPTY_PAD_BOTTOM);
        let head_shows = Head {
            fill: st.fill,
            agent: st.agent,
            branch: st.branch,
            status: st.status.filter(|_| !suggesting),
            on: kept_on,
        };
        let below = (head_shows.status.as_ref()).filter(|s| empty && s.tone != Tone::Said);
        let below = below.map(|s| {
            let line = div().absolute().top(gpui::relative(1.)).left_0().right_0();
            let line = line.pt(u(EMPTY_STATUS_GAP));
            line.child(status_row(s, st.agent, &on))
        });
        div()
            .w_full()
            .flex()
            .flex_col()
            .when(!empty, |d| {
                d.child(gpui::kept("composer-head", gpui::px(0.), head_shows, head))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(COMPOSER_GAP))
                    .px(u(pad_x))
                    .pt(u(pad_top))
                    .pb(u(pad_bottom))
                    .map(|d| {
                        if empty {
                            let corners = d.rounded(u(way(COMPOSER_RADIUS, EMPTY_RADIUS)));
                            corners.rounded_tl(u(way(0., EMPTY_RADIUS))).shadow(vec![
                                gpui::BoxShadow {
                                    color: color_a(COMPOSER_EMPTY_SHADOW_A),
                                    offset: gpui::point(gpui::px(0.), gpui::px(8.)),
                                    blur_radius: gpui::px(26.),
                                    spread_radius: gpui::px(0.),
                                    inset: false,
                                },
                            ])
                        } else {
                            d.rounded_tr(u(COMPOSER_RADIUS))
                                .rounded_br(u(COMPOSER_RADIUS))
                                .rounded_bl(u(COMPOSER_RADIUS))
                        }
                    })
                    .bg(color(st.agent.grey(fill)))
                    .when(off, |d| d.cursor(gpui::CursorStyle::OperationNotAllowed))
                    .when_some(on.clone(), |d, on| on_press(d, ComposerHit::Type, &on))
                    .debug_selector(|| "composer-box".into())
                    .relative()
                    .child(probe(geo.boxed))
                    .children(below)
                    .children(self.missed)
                    .children(
                        (!self.queue.is_empty())
                            .then(|| queue_tray(self.queue, self.queue_stays, st.agent, &on)),
                    )
                    .children((!self.chips.is_empty()).then(|| chip_row(self.chips, st.agent, &on)))
                    .children(self.cue.map(composer_cue))
                    .child(
                        div()
                            .flex_none()
                            .min_h(u(21.))
                            .when(off, |d| d.opacity(COMPOSER_OFF_OPACITY))
                            .font_family(ui_font())
                            .text_size(u(TYPE_BODY))
                            .text_color(color(TEXT_HINT))
                            .child(self.text_area),
                    )
                    .child(controls)
                    .children(later_on.map(|(_, view, on)| LaterMenu {
                        view,
                        agent: st.agent,
                        on: Some(on),
                    }))
                    .children(self.context.filter(|_| ctx_open).map(|data| {
                        let mut popup =
                            context_popup("composer-context-menu", data, ctx_open, ctx_at)
                                .agent(st.agent)
                                .foot(ctx_foot);
                        if let Some(h) = &on {
                            let h = h.clone();
                            popup = popup.on_close(move |w, cx| h(ComposerHit::Dismiss, w, cx));
                        }
                        div().absolute().child(popup)
                    }))
                    .children(self.suggest.map(|(list, at)| {
                        div()
                            .absolute()
                            .left(u(at.x))
                            .top(u(at.y))
                            .child(deferred(anchored().snap_to_window().child(list)))
                    })),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_queued_formula_shows_as_it_was_typed() {
        let rows = paragraphs("so \\(x^2\\)\nis\n\nnext $5");
        assert_eq!(rows, ["so x^2 is", "next $5"]);
    }

    #[test]
    fn a_queued_piece_of_a_sprig_shows_as_plain_words() {
        crate::sprig::start(&[crate::sprig::tiny::TINY], &[]);
        assert_eq!(paragraphs("so {{a}}\nis\n\n{{b}}"), ["so a! is", "b!"]);
    }

    #[test]
    fn stop_names_what_else_it_ends() {
        let tip = |turn, helpers, agents| stop_tip(turn, Ends { helpers, agents });
        assert_eq!(tip(true, 0, 0), None);
        assert_eq!(tip(true, 0, 1).unwrap(), "Stop, also ends 1 agent");
        assert_eq!(tip(true, 0, 2).unwrap(), "Stop, also ends 2 agents");
        assert_eq!(tip(false, 0, 2).unwrap(), "Stop 2 agents");
        assert_eq!(tip(true, 2, 0).unwrap(), "Stop, also ends 2 helpers");
        assert_eq!(tip(false, 1, 0).unwrap(), "Stop 1 helper");
        assert_eq!(tip(false, 2, 1).unwrap(), "Stop 2 helpers and 1 agent");
    }
}
