//! The reply composer: full (selected window) and compact (every other window).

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

/// The status line's text: what happened, after a red "error" when it is one.
pub fn status_words(status: &str, error: bool) -> StyledText {
    let lead = if error { "error  " } else { "" };
    StyledText::new(format!("{lead}{status}")).with_highlights([(
        0..lead.len(),
        HighlightStyle {
            color: Some(color(DANGER)),
            ..Default::default()
        },
    )])
}

/// The room right of the branch tab with `words` at its right edge, on one line that ends in "…"
/// when it does not fit (UX page `#demo-status`).
///
/// The text is out of flow, so it is first measured at the room's final width: gpui keeps the
/// first measurement of a nowrap text, and in flow that one comes before the row is shared out
/// (no limit, or the whole row), which clips the text instead of ending it in "…".
pub fn composer_status(words: StyledText) -> Div {
    div()
        .debug_selector(|| "composer-status".into())
        .relative()
        .flex_1()
        .min_w_0()
        .h(u(TYPE_META * STATUS_LINE))
        .child(
            text(TYPE_META, TEXT_HINT)
                .absolute()
                .top_0()
                .left(u(12.))
                .right(u(4.))
                .line_height(gpui::relative(STATUS_LINE))
                .truncate()
                .text_right()
                .child(words),
        )
}

/// Line height of the status line, in text sizes.
const STATUS_LINE: f32 = 1.25;

/// A model and its effort of so many letters fit in the narrowest chat.
const ROOMY_NAME: usize = 12;

/// Words with more letters may be cut in a narrow chat: the pointer on them shows them whole.
const LONG_STATUS: usize = 30;

/// What a click on the full composer asks for. Only drawn controls report; the caller decides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerHit {
    Send,
    /// The stop square that replaces send while a turn runs.
    Stop,
    /// "edit" on the queue tray: take the held text back into the box.
    QueueEdit,
    /// The tray's x: drop the held text.
    QueueClear,
    /// The x on attachment chip `i`: remove it.
    Chip(usize),
    /// The `+` (attach menu).
    Attach,
    /// The model label (model picker).
    Model,
    /// The context meter (context breakdown panel).
    Context,
    /// A row of the open popover.
    Pick(usize),
    /// A row of the open model picker.
    Picker(PickAt),
    /// The pointer came onto a row of the open model picker.
    PickerHover(PickAt),
    /// A click outside the open popover or picker.
    Dismiss,
    /// Row `i` of the suggestion list (the `/` menu).
    Suggest(usize),
    /// A press on a control of the box, before its click: nothing else may take the press.
    Press,
    /// A press on the box where it has no control: the text is typed there.
    Type,
}

/// Which control the open popover hangs from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerMenu {
    Attach,
    Context,
}

/// What an attachment chip shows before its name.
#[derive(Clone, Debug, PartialEq)]
pub enum ChipMark {
    /// The file icon.
    File,
    /// The picture's thumbnail (square); the image icon while it is not there (still being made,
    /// or a picture that cannot be drawn).
    Picture(Option<Arc<RenderImage>>),
}

/// One attachment chip.
#[derive(Clone, Debug, PartialEq)]
pub struct FileChip {
    pub name: SharedString,
    pub mark: ChipMark,
}

pub type HitHandler = Rc<dyn Fn(ComposerHit, &mut Window, &mut App)>;

/// Everything the full composer shows besides its text area. All fields are required: no sample
/// data lives in the component.
pub struct FullComposer {
    /// The window's fill, behind the status words: the messages scroll under them.
    pub fill: u32,
    /// Branch named on the tab.
    pub branch: SharedString,
    /// Input mode ("normal", "insert", "request", "add-project"): drawn as one letter, see
    /// [`mode_tag`].
    pub mode: SharedString,
    pub context: ContextMeter,
    /// Model picker label.
    pub model: SharedString,
    /// The effort level shown dim beside the model name ("High", UX `.ceff`); empty: none.
    pub effort: SharedString,
    /// There is something to stop: the send button is a stop square.
    pub busy: bool,
    /// A turn of this chat is running.
    pub turn: bool,
    /// How many agents of this chat work: a Stop ends them too, and the stop square says so.
    pub agents: usize,
    /// The colour is at a Views window: the send button is grey (UX `data-sel="view"`).
    pub quiet: bool,
    /// Status line on the mode-tag row (live data: "streaming…", errors). `true` = error.
    pub status: Option<(SharedString, bool)>,
}

/// Composer. `text_area` is a slot: pass the placeholder text in the gallery, a live text input
/// later. Build with [`Composer::full`] or [`Composer::compact`].
#[derive(IntoElement)]
pub struct Composer {
    text_area: AnyElement,
    full: Option<FullComposer>,
    large: bool,
    on_hit: Option<HitHandler>,
    menu: Option<(ComposerMenu, Vec<PopoverRow>, Option<usize>)>,
    picker: Option<PickerView>,
    context: Option<ContextData>,
    queue: Vec<SharedString>,
    chips: Vec<FileChip>,
    cue: Option<SharedString>,
    suggest: Option<(AnyElement, Point<f32>)>,
    empty: Option<f32>,
    off: bool,
}

/// What the box says about the next message, above its text (page `.ccue`: 12 px, 1.4, wraps).
pub fn composer_cue(words: impl Into<SharedString>) -> Div {
    text(TYPE_META, TEXT_SECONDARY)
        .line_height(gpui::relative(1.4))
        .whitespace_normal()
        .debug_selector(|| "composer-cache-cue".into())
        .child(words.into())
}

impl Composer {
    /// Branch tab, text area, then mode tag, `+`, context meter, model picker, send.
    pub fn full(text_area: impl IntoElement, state: FullComposer) -> Self {
        Composer {
            text_area: text_area.into_any_element(),
            full: Some(state),
            large: false,
            on_hit: None,
            menu: None,
            picker: None,
            context: None,
            queue: vec![],
            chips: vec![],
            cue: None,
            suggest: None,
            empty: None,
            off: false,
        }
    }
    /// The box of a chat with nothing in it yet (UX page `.cwin.empty .ccomposer`): a card with
    /// all four corners round, more padding and a shadow, and no branch tab (full only). `grown`:
    /// how far its corners and padding are on their way from a thread's box, 0..1 (1: at rest).
    pub fn empty(mut self, grown: f32) -> Self {
        self.empty = Some(grown);
        self
    }
    /// The box of a window nobody types in (UX page `.ccomposer.off`): words and controls at half
    /// strength, a "no" pointer, and no clicks (full only).
    pub fn off(mut self) -> Self {
        self.off = true;
        self
    }
    /// One reply box with a send button.
    pub fn compact(text_area: impl IntoElement) -> Self {
        Composer {
            text_area: text_area.into_any_element(),
            full: None,
            large: false,
            on_hit: None,
            menu: None,
            picker: None,
            context: None,
            queue: vec![],
            chips: vec![],
            cue: None,
            suggest: None,
            empty: None,
            off: false,
        }
    }
    /// Compact reply box at main-thread size: 50 px tall, body type, 32 px send (front window of
    /// a stack, canvas-2).
    pub fn large(mut self) -> Self {
        self.large = true;
        self
    }
    /// Clicks on send, `+`, the model label and the open popover (full only).
    pub fn on_hit(mut self, f: impl Fn(ComposerHit, &mut Window, &mut App) + 'static) -> Self {
        self.on_hit = Some(Rc::new(f));
        self
    }
    /// Messages held while a turn runs: a tray fused to the top of the box (full only), one
    /// line per paragraph, three at most then "+N more".
    pub fn queue(mut self, paragraphs: Vec<SharedString>) -> Self {
        self.queue = paragraphs;
        self
    }
    /// Chips above the text box (full only): what the next message carries, each with an x.
    pub fn chips(mut self, chips: Vec<FileChip>) -> Self {
        self.chips = chips;
        self
    }
    /// An open popover under `at` (full only): its rows and cursor row.
    pub fn menu(mut self, at: ComposerMenu, rows: Vec<PopoverRow>, cursor: Option<usize>) -> Self {
        self.menu = Some((at, rows, cursor));
        self
    }
    /// The open model picker (full only).
    pub fn picker(mut self, view: Option<PickerView>) -> Self {
        self.picker = view;
        self
    }
    /// Proportional segments for the Context popover bar (M61).
    /// The context panel's numbers; it opens when the open menu is [`ComposerMenu::Context`].
    pub fn context(mut self, data: ContextData) -> Self {
        self.context = Some(data);
        self
    }
    /// Cache-reset cue shown above the text area after a model/effort change until next send (M63).
    pub fn cue(mut self, cue: Option<SharedString>) -> Self {
        self.cue = cue;
        self
    }
    /// The suggestion list ([`super::suggest_list`] or [`super::suggest_message`]) bulging out
    /// of the box's top edge (full only): `at` is its origin in design px from the box's top
    /// left, i.e. [`super::SuggestGeom::origin`] of a geometry made for a box at (0, 0).
    pub fn suggest(mut self, list: AnyElement, at: Point<f32>) -> Self {
        self.suggest = Some((list, at));
        self
    }
}

/// A press on `d` is told as `hit`, and to nothing under it.
fn on_press<E: InteractiveElement>(d: E, hit: ComposerHit, on: &HitHandler) -> E {
    let on = on.clone();
    d.on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
        cx.stop_propagation();
        on(hit, w, cx)
    })
}

/// `d` reports `hit` when clicked (pointer cursor too); without a handler it stays a plain div.
fn clickable(
    d: Div,
    id: &'static str,
    hit: ComposerHit,
    on: &Option<HitHandler>,
    hover: impl FnOnce(gpui::StyleRefinement) -> gpui::StyleRefinement,
) -> AnyElement {
    clickable_tip(d, id, hit, on, hover, None)
}

/// [`clickable`] with a hover tooltip (the page's `title`).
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

/// [`clickable`] that shrinks to .9 while the button is held (UX `.csend:active`): the box keeps
/// its 34 px footprint and the face shrinks inside it.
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

/// How far the send button shrinks while pressed.
const SEND_PRESS_SCALE: f32 = 0.9;

/// The full composer's send: brick, with a chunky cream arrow (owner's preview). The compact
/// ones in unselected windows stay grey so only the window you are in has a coloured button.
/// What a Stop ends beside the reply (`turn`), if anything.
fn stop_tip(turn: bool, agents: usize) -> Option<String> {
    let s = if agents == 1 { "" } else { "s" };
    let what = if turn { "Stop, also ends" } else { "Stop" };
    (agents > 0).then(|| format!("{what} {agents} agent{s}"))
}

fn send_button_full(busy: bool, quiet: bool) -> Div {
    let (fill, ink) = if quiet {
        (SEND_QUIET, SEND_QUIET_INK)
    } else {
        (BRICK, CREAM)
    };
    let mark = if busy {
        // The stop square: the same brick button, a filled cream square for the arrow.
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

/// The attachment chips (UX page `.cchip`): a file icon or the picture's thumbnail, the name in
/// mono, an x; wrapping.
fn chip_row(chips: Vec<FileChip>, on: &Option<HitHandler>) -> Div {
    div()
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
                                .hover(|s| s.bg(color(RAISED_BUTTON_FILL)))
                                .on_click(move |_, w, cx| h(ComposerHit::Chip(i), w, cx))
                                .into_any_element()
                        }
                        None => x.into_any_element(),
                    };
                    let glyph = |i| icon(i, u(11.), color(TEXT_PLACEHOLDER));
                    // The picture's square is there from the start: its thumbnail moves nothing.
                    let (pad_left, mark) = match mark {
                        ChipMark::File => (8., glyph(Icon::File).into_any_element()),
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
                        .group(group)
                        .h(u(24.))
                        .flex()
                        .items_center()
                        .gap(u(6.))
                        .pl(u(pad_left))
                        .pr(u(4.))
                        .rounded(u(6.))
                        .bg(color(CONTROL_FILL))
                        .child(mark)
                        .child(
                            mono(TYPE_META, TEXT)
                                .max_w(u(180.))
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(name),
                        )
                        .child(x)
                }),
        )
}

/// The queue tray's buttons' tooltips (UX `.cq-edit`, `.cq-x`).
pub const QUEUE_EDIT_TIP: &str = "Edit (\u{2191} in an empty box)";
pub const QUEUE_REMOVE_TIP: &str = "Remove";

/// The queue tray: "Queue", the held paragraphs (ellipsis, 3 lines then "+N more"), edit, x.
fn queue_tray(lines: Vec<SharedString>, on: &Option<HitHandler>) -> AnyElement {
    let more = lines.len().saturating_sub(QUEUE_LINES);
    let rows = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(u(2.))
        .children(lines.into_iter().take(QUEUE_LINES).map(|l| {
            text(TYPE_BODY, TEXT_PROSE)
                .line_height(gpui::relative(1.45))
                .overflow_hidden()
                .text_ellipsis()
                .child(l)
        }))
        .children((more > 0).then(|| {
            motion::play(
                mono(TYPE_META, TEXT_PLACEHOLDER)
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
        |s| s.bg(color(RAISED_BUTTON_FILL)).text_color(color(TEXT)),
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
        |s| s.bg(color(RAISED_BUTTON_FILL)),
        Some(QUEUE_REMOVE_TIP.into()),
    );
    // Cancels the box's padding: the tray spans the top edge, a hairline under it
    // (`.cqueued { margin: -17px -18px -3px }`).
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
        .border_color(color(WINDOW_HAIRLINE))
        .rounded_tr(u(14.))
        .child(
            mono(TYPE_SMALL_WINDOW, TEXT_PLACEHOLDER)
                .font_weight(WEIGHT_MEDIUM)
                .flex_none()
                .child("Queue"),
        )
        .child(rows)
        .child(edit)
        .child(clear);
    motion::play(
        tray.relative(),
        "queue-tray-in",
        motion::QUEUE_IN,
        |d, t| d.top(u(motion::QUEUE_IN_RISE * (1. - t))).opacity(t),
    )
}

/// The full box's padding (UX page `.play .ccomposer { padding: 17px 18px 14px }`) and the gap
/// between its rows.
const COMPOSER_PAD_X: f32 = 18.;
const COMPOSER_PAD_TOP: f32 = 17.;
const COMPOSER_PAD_BOTTOM: f32 = 14.;
const COMPOSER_GAP: f32 = 15.;
const COMPOSER_RADIUS: f32 = 14.;
/// The same of the box of a chat with nothing in it (`.cwin.empty .ccomposer`).
const EMPTY_PAD_X: f32 = 20.;
const EMPTY_PAD_TOP: f32 = 18.;
const EMPTY_PAD_BOTTOM: f32 = 15.;
const EMPTY_RADIUS: f32 = 18.;
/// From that box down to what went wrong.
const EMPTY_STATUS_GAP: f32 = 12.;
/// How much its padding adds to the box's height ([`Composer::empty`]).
pub const EMPTY_COMPOSER_GROWTH: f32 =
    EMPTY_PAD_TOP + EMPTY_PAD_BOTTOM - COMPOSER_PAD_TOP - COMPOSER_PAD_BOTTOM;

/// Tray lines shown before "+N more".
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

/// The mode as one letter in a fixed square (owner's preview): N quiet grey, I (typing: insert,
/// and the add-workspace sheet) on the tab's brick, R (a request waits for an answer) orange.
/// The full words are on the `?` sheet. Unknown modes read as N.
fn mode_tag(mode: &str) -> Div {
    let (letter, fill, fg) = match mode {
        "insert" | "add-project" => ("I", ACCENT, MODE_INSERT_TEXT),
        "request" => ("R", MODE_REQUEST, MODE_REQUEST_TEXT),
        _ => ("N", CONTROL_FILL, TEXT_SECONDARY),
    };
    // Geist Mono is bundled up to Medium: semibold resolves to the nearest face.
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

/// How far past the meter's right edge the context panel reaches, and how far above the box it
/// stands (design px; page `ctxPlace`: `right = meter - 40`, `bottom: 100% + 10px`).
const CTX_FROM_METER: f32 = 40.;
const CTX_ABOVE_BOX: f32 = 10.;
/// The room between the box and the chat's foot, design px.
pub const COMPOSER_BELOW: f32 = 16.;

/// Where the composer's box and its context meter were when the view they are in was last
/// rendered, shared with the probes.
#[derive(Clone, Default)]
struct Geo {
    boxed: Rc<Cell<Bounds<Pixels>>>,
    /// How far the meter's right edge is from that of the row of controls.
    meter: Rc<Cell<Pixels>>,
}

/// Records how far its parent ends before `row` does.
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

/// An invisible element filling its parent that records the parent's bounds into `cell`.
fn probe(cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    gpui::canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

/// All that the row over the box is drawn from: the branch tab and the status words.
#[derive(PartialEq)]
struct Head {
    fill: u32,
    branch: SharedString,
    status: Option<(SharedString, bool)>,
}

fn head(shows: &Head, _: &mut Window, _: &mut App) -> AnyElement {
    let tab = folder_tab(COMPOSER_TAB_H, false)
        .plain()
        .pad_left(10.)
        .pad_right(28.)
        .child(mono(TYPE_META, TEXT).child(shows.branch.clone()));
    let status = shows.status.as_ref();
    div()
        .flex()
        .items_center()
        .when(status.is_some(), |d| d.bg(color(shows.fill)))
        .child(tab)
        // Right of the branch tab: the controls row has no room in a 510 px window.
        .children(status.map(|(s, err)| {
            composer_status(status_words(s, *err))
                .id("composer-status-tip")
                .when(s.chars().count() > LONG_STATUS, |d| {
                    d.tooltip(text_tip(s.clone()))
                })
        }))
        .into_any_element()
}

/// All that the row of controls is drawn from. The handler and the cell are the same ones for as
/// long as the box is there, so they are not compared.
struct Controls {
    mode: SharedString,
    context: ContextMeter,
    model: SharedString,
    effort: SharedString,
    busy: bool,
    turn: bool,
    agents: usize,
    quiet: bool,
    off: bool,
    on: Option<HitHandler>,
    meter: Rc<Cell<Pixels>>,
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
    }
}

/// The mode, `+`, the context meter, the model and send; with the list of `+` (`attach`) or of the
/// models (`picker`) if one is open.
fn controls(
    st: &Controls,
    attach: Option<(Vec<PopoverRow>, Option<usize>)>,
    picker: Option<PickerView>,
) -> Div {
    // One flat row: the gaps are shrinkable spacers, so a narrow window (canvas-3) tightens
    // them instead of pushing the send button out of the composer.
    let gap = |w: f32| div().flex_basis(u(w)).flex_shrink().min_w_0();
    let (off, on) = (st.off, st.on.clone());
    // Hover fills sit in a padding that a negative margin cancels: the row's layout (and the
    // resting pixels) stay as they were.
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
        |s| s.bg(color(hover_fill(PILL))),
    );
    // The name gives way where the row is too short, never the send button after it.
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
    // One that may shrink is laid out once more when its chat is dragged, so only where it matters.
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
        |s| s.bg(color(hover_fill(PILL))),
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
    let send = pressable(
        send_button_full(st.busy, st.quiet),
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
        |s| s.bg(color(if st.quiet { SEND_QUIET } else { SEND_HOVER })),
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
    let model = model_picker(model, picker, on.clone());
    let plus = match attach {
        Some((rows, cursor)) => {
            // The rows carry a hint on the right: a little wider.
            let mut p = popover("composer-attach-menu", plus, rows, cursor)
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
    let mode = st.mode.clone();
    let mode_tip = match mode.as_ref() {
        "insert" | "add-project" => "insert",
        "request" => "request",
        _ => "normal",
    };
    let mode = div()
        .id("composer-mode")
        .tooltip(text_tip(mode_tip))
        .child(mode_tag(&mode));
    // `.play .crow { gap: 12px }`; the model label and the send button sit 4 and 6 px further.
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
        .child(gap(18.))
        .child(send)
}

impl RenderOnce for Composer {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let suggesting = self.suggest.is_some();
        let Some(st) = self.full else {
            let (h, pl, size, send) = if self.large {
                (50., 16., TYPE_BODY, (32., 16., 8.))
            } else {
                (38., 13., TYPE_SMALL_WINDOW, (24., 12., 6.))
            };
            return div()
                .w_full()
                .h(u(h))
                .pl(u(pl))
                .pr(u(9.))
                .flex()
                .items_center()
                .justify_between()
                .rounded(u(10.))
                .bg(color(PILL))
                .text_color(color(TEXT_HINT))
                .font_family(ui_font())
                .text_size(u(size))
                .child(self.text_area)
                .child(send_button(send.0, send.1, send.2))
                .into_any_element();
        };
        let off = self.off;
        let on = self.on_hit.filter(|_| !off);
        let typing = st.mode.as_ref() == "insert";
        let ctx_open = matches!(&self.menu, Some((ComposerMenu::Context, _, _)));
        // Where the box and the meter were last drawn: the context panel stands above the box,
        // 40 px past the meter's right edge (page `ctxPlace`).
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
        // The row of controls ends where the box's padding starts.
        let meter_right =
            box_at.right() - u(pad_x).to_pixels(rem).round() - geo.meter.get() * place.scale;
        let ctx_at = gpui::point(
            meter_right + u(CTX_FROM_METER).to_pixels(rem),
            box_at.top() - u(CTX_ABOVE_BOX).to_pixels(rem),
        );
        // An empty chat's box stands in its middle: the panel may go down to the window's edge.
        let ctx_foot = match self.empty {
            Some(_) => window.viewport_size().height,
            None => box_at.bottom() + u(COMPOSER_BELOW).to_pixels(rem),
        };
        let attach = match self.menu {
            Some((ComposerMenu::Attach, rows, cursor)) => Some((rows, cursor)),
            // The context panel is not a list: it is drawn after the box (below).
            Some((ComposerMenu::Context, ..)) | None => None,
        };
        let shows = Controls {
            mode: st.mode,
            context: ContextMeter {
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
            on: on.clone(),
            meter: geo.meter.clone(),
        };
        // An open list hangs from its button and is drawn with it, from what it shows.
        let opened = (attach.is_some() || self.picker.is_some())
            .then(|| controls(&shows, attach, self.picker).into_any_element());
        let mut controls = gpui::kept("composer-controls", gpui::px(0.), shows, |shows, _, _| {
            controls(shows, None, None).into_any_element()
        });
        if let Some(opened) = opened {
            controls = controls.instead(opened);
        }
        let empty = self.empty.is_some();
        let pad_top = way(COMPOSER_PAD_TOP, EMPTY_PAD_TOP);
        let pad_bottom = way(COMPOSER_PAD_BOTTOM, EMPTY_PAD_BOTTOM);
        // The open suggestion list bulges over this edge: its status would poke out past the
        // bulge's right join, so it hides until the list shuts.
        let head_shows = Head {
            fill: st.fill,
            branch: st.branch,
            status: st.status.filter(|_| !suggesting),
        };
        // An empty chat's box has no row over it. What went wrong stands under it, out of the flow.
        let wrong = (head_shows.status.clone()).filter(|(_, error)| empty && *error);
        let wrong = wrong.map(|(s, _)| {
            let line = div().absolute().top(gpui::relative(1.)).left_0().right_0();
            let line = line.pt(u(EMPTY_STATUS_GAP)).flex();
            line.child(composer_status(status_words(&s, true)))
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
                            // The branch tab stood on the top left corner: it was square.
                            let corners = d.rounded(u(way(COMPOSER_RADIUS, EMPTY_RADIUS)));
                            corners.rounded_tl(u(way(0., EMPTY_RADIUS))).shadow(vec![
                                gpui::BoxShadow {
                                    color: color_a(COMPOSER_EMPTY_SHADOW_A),
                                    offset: gpui::point(gpui::px(0.), gpui::px(8.)),
                                    blur_radius: gpui::px(26.),
                                    spread_radius: gpui::px(0.),
                                },
                            ])
                        } else {
                            d.rounded_tr(u(COMPOSER_RADIUS))
                                .rounded_br(u(COMPOSER_RADIUS))
                                .rounded_bl(u(COMPOSER_RADIUS))
                        }
                    })
                    .bg(color(if typing { PILL_FOCUS } else { PILL }))
                    .when(off, |d| d.cursor(gpui::CursorStyle::OperationNotAllowed))
                    .when_some(on.clone(), |d, on| on_press(d, ComposerHit::Type, &on))
                    .debug_selector(|| "composer-box".into())
                    .relative()
                    .child(probe(geo.boxed.clone()))
                    .children(wrong)
                    .children((!self.queue.is_empty()).then(|| queue_tray(self.queue, &on)))
                    .children((!self.chips.is_empty()).then(|| chip_row(self.chips, &on)))
                    .children(self.cue.map(composer_cue))
                    .child(
                        div()
                            // Not shrinkable: where the layout sums this box from estimates (a
                            // new chat's centred column), a text taller than this least height
                            // made the box 8 px too tall.
                            .flex_none()
                            .min_h(u(21.))
                            .when(off, |d| d.opacity(COMPOSER_OFF_OPACITY))
                            .font_family(ui_font())
                            .text_size(u(TYPE_BODY))
                            .text_color(color(TEXT_HINT))
                            .child(self.text_area),
                    )
                    .child(controls)
                    .children(self.context.filter(|_| ctx_open).map(|data| {
                        let mut popup =
                            context_popup("composer-context-menu", data, ctx_open, ctx_at)
                                .foot(ctx_foot);
                        if let Some(h) = &on {
                            let h = h.clone();
                            popup = popup.on_close(move |w, cx| h(ComposerHit::Dismiss, w, cx));
                        }
                        // Out of the column: as a part of it the panel, which stands elsewhere,
                        // still took a gap, and the box grew by it.
                        div().absolute().child(popup)
                    }))
                    // Last, so it draws over what is under the box's top edge.
                    .children(self.suggest.map(|(list, at)| {
                        // Deferred: the window body clips its content, and the list stands
                        // taller than the empty chat's box leaves room for.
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
    fn stop_names_what_else_it_ends() {
        assert_eq!(stop_tip(true, 0), None);
        assert_eq!(stop_tip(true, 1).unwrap(), "Stop, also ends 1 agent");
        assert_eq!(stop_tip(true, 2).unwrap(), "Stop, also ends 2 agents");
        assert_eq!(stop_tip(false, 2).unwrap(), "Stop 2 agents");
    }
}
