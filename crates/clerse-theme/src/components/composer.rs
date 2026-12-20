//! The reply composer: full (selected window) and compact (every other window).

use super::*;
use crate::icons::{Icon, icon};
use gpui::{
    AnyElement, App, Bounds, Div, HighlightStyle, InteractiveElement, IntoElement, ParentElement,
    Pixels, Point, RenderOnce, SharedString, StatefulInteractiveElement, Styled, StyledText,
    Window, div,
};
use std::{cell::Cell, rc::Rc};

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
    /// A click outside the open popover.
    Dismiss,
    /// Row `i` of the suggestion list (the `/` menu).
    Suggest(usize),
}

/// Which control the open popover hangs from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposerMenu {
    Attach,
    Model,
    Context,
}

pub type HitHandler = Rc<dyn Fn(ComposerHit, &mut Window, &mut App)>;

/// Everything the full composer shows besides its text area. All fields are required: no sample
/// data lives in the component.
pub struct FullComposer {
    /// Branch named on the tab.
    pub branch: SharedString,
    /// Input mode ("normal", "insert", "request", "add-project"): drawn as one letter, see
    /// [`mode_tag`].
    pub mode: SharedString,
    /// Context meter: filled bars (of 10).
    pub context_filled: usize,
    /// Context meter text ("11.8k").
    pub context_label: SharedString,
    /// Model picker label.
    pub model: SharedString,
    /// A turn of this chat is running: the send button is a stop square.
    pub busy: bool,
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
    menu: Option<(ComposerMenu, Vec<PopoverRow>, usize)>,
    context: Option<ContextData>,
    queue: Vec<SharedString>,
    chips: Vec<SharedString>,
    cue: Option<SharedString>,
    suggest: Option<(AnyElement, Point<f32>)>,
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
            context: None,
            queue: vec![],
            chips: vec![],
            cue: None,
            suggest: None,
        }
    }
    /// One reply box with a send button.
    pub fn compact(text_area: impl IntoElement) -> Self {
        Composer {
            text_area: text_area.into_any_element(),
            full: None,
            large: false,
            on_hit: None,
            menu: None,
            context: None,
            queue: vec![],
            chips: vec![],
            cue: None,
            suggest: None,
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
    pub fn chips(mut self, names: Vec<SharedString>) -> Self {
        self.chips = names;
        self
    }
    /// An open popover under `at` (full only): its rows and cursor row.
    pub fn menu(mut self, at: ComposerMenu, rows: Vec<PopoverRow>, cursor: usize) -> Self {
        self.menu = Some((at, rows, cursor));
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

/// `d` reports `hit` when clicked (pointer cursor too); without a handler it stays a plain div.
fn clickable(
    d: Div,
    id: &'static str,
    hit: ComposerHit,
    on: &Option<HitHandler>,
    hover: impl FnOnce(gpui::StyleRefinement) -> gpui::StyleRefinement,
) -> AnyElement {
    match on {
        Some(h) => {
            let h = h.clone();
            d.id(id)
                .debug_selector(move || id.to_string())
                .cursor_pointer()
                .hover(hover)
                .on_click(move |_, w, cx| h(hit, w, cx))
                .into_any_element()
        }
        None => d.into_any_element(),
    }
}

/// The full composer's send: brick, with a chunky cream arrow (owner's preview). The compact
/// ones in unselected windows stay grey so only the window you are in has a coloured button.
fn send_button_full(busy: bool) -> Div {
    let mark = if busy {
        // The stop square: the same brick button, a filled cream square for the arrow.
        div()
            .size(u(12.))
            .rounded(u(2.5))
            .bg(color(CREAM))
            .into_any_element()
    } else {
        icon(Icon::ArrowUpBold, u(17.), color(CREAM)).into_any_element()
    };
    div()
        .size(u(34.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(11.))
        .bg(color(BRICK))
        .child(mark)
}

/// The attachment chips: a name and an x each, wrapping.
fn chip_row(names: Vec<SharedString>, on: &Option<HitHandler>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(u(6.))
        .children(names.into_iter().enumerate().map(|(i, name)| {
            let x = div()
                .flex_none()
                .size(u(16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(u(5.))
                .child(icon(Icon::X, u(11.), color(TEXT_PLACEHOLDER)));
            let x = match on {
                Some(h) => {
                    let h = h.clone();
                    x.id(("composer-chip-x", i))
                        .debug_selector(move || format!("composer-chip-x-{i}"))
                        .cursor_pointer()
                        .hover(|s| s.bg(color(RAISED_BUTTON_FILL)))
                        .on_click(move |_, w, cx| h(ComposerHit::Chip(i), w, cx))
                        .into_any_element()
                }
                None => x.into_any_element(),
            };
            div()
                .flex()
                .items_center()
                .gap(u(4.))
                .pl(u(8.))
                .pr(u(3.))
                .py(u(2.))
                .rounded(u(8.))
                .bg(color(RAISED_BUTTON_FILL))
                .child(
                    text(TYPE_META, TEXT_SECONDARY)
                        .max_w(u(220.))
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(name),
                )
                .child(x)
        }))
}

/// The queue tray: "Queue", the held paragraphs (ellipsis, 3 lines then "+N more"), edit, x.
fn queue_tray(lines: Vec<SharedString>, on: &Option<HitHandler>) -> Div {
    let more = lines.len().saturating_sub(QUEUE_LINES);
    let rows = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(u(2.))
        .children(lines.into_iter().take(QUEUE_LINES).map(|l| {
            text(TYPE_BODY, TEXT_PROSE)
                .overflow_hidden()
                .text_ellipsis()
                .child(l)
        }))
        .children(
            (more > 0).then(|| mono(TYPE_META, TEXT_PLACEHOLDER).child(format!("+{more} more"))),
        );
    let edit = clickable(
        text(TYPE_META, TEXT_SECONDARY)
            .flex_none()
            .px(u(7.))
            .py(u(1.))
            .rounded(u(6.))
            .child("edit"),
        "queue-edit",
        ComposerHit::QueueEdit,
        on,
        |s| s.bg(color(RAISED_BUTTON_FILL)),
    );
    let clear = clickable(
        div()
            .flex_none()
            .size(u(20.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(6.))
            .child(icon(Icon::X, u(13.), color(TEXT_PLACEHOLDER))),
        "queue-clear",
        ComposerHit::QueueClear,
        on,
        |s| s.bg(color(RAISED_BUTTON_FILL)),
    );
    // Cancels the pill's padding: the tray spans the top edge, a hairline under it.
    div()
        .flex()
        .items_start()
        .gap(u(10.))
        .mx(u(-16.))
        .mt(u(-16.))
        .pl(u(18.))
        .pr(u(12.))
        .py(u(11.))
        .border_b_1()
        .border_color(color(WINDOW_HAIRLINE))
        .rounded_tr(u(14.))
        .child(
            mono(TYPE_SMALL_WINDOW, TEXT_PLACEHOLDER)
                .flex_none()
                .child("Queue"),
        )
        .child(rows)
        .child(edit)
        .child(clear)
}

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
        _ => ("N", TAG_FILL, TEXT_SECONDARY),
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

/// Where the composer's box and its context meter were last drawn, shared with the probes.
#[derive(Clone, Default)]
struct Geo {
    boxed: Rc<Cell<Bounds<Pixels>>>,
    meter: Rc<Cell<Bounds<Pixels>>>,
}

/// An invisible element filling its parent that records the parent's bounds into `cell`.
fn probe(cell: Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement {
    gpui::canvas(move |b, _, _| cell.set(b), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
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
        let tab = folder_tab(26., false)
            .plain()
            .pad_left(14.)
            .pad_right(22.)
            .child(mono(TYPE_KEYCAP, TEXT).child(st.branch));
        // One flat row: the gaps are shrinkable spacers, so a narrow window (canvas-3) tightens
        // them instead of pushing the send button out of the composer.
        let gap = |w: f32| div().flex_basis(u(w)).flex_shrink().min_w_0();
        let on = self.on_hit;
        // Hover fills sit in a padding that a negative margin cancels: the row's layout (and the
        // resting pixels) stay as they were.
        let plus = clickable(
            div()
                .flex_none()
                .p(u(3.))
                .m(u(-3.))
                .rounded(u(5.))
                .child(icon(Icon::Plus, u(16.), color(TEXT_SECONDARY))),
            "composer-attach",
            ComposerHit::Attach,
            &on,
            |s| s.bg(color(hover_fill(PILL))),
        );
        let model = clickable(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(u(6.))
                .px(u(6.))
                .mx(u(-6.))
                .py(u(3.))
                .my(u(-3.))
                .rounded(u(6.))
                .child(text(TYPE_LABEL, TEXT).child(st.model))
                .child(icon(Icon::ChevronDown, u(12.), color(TEXT))),
            "composer-model",
            ComposerHit::Model,
            &on,
            |s| s.bg(color(hover_fill(PILL))),
        );
        let ctx_tip = if st.context_label.is_empty() {
            "Context: how much of the model's window this chat has used".to_string()
        } else {
            format!(
                "Context: how much of the model's window this chat has used ({})",
                st.context_label
            )
        };
        let meter = clickable(
            div()
                .flex_none()
                .p(u(3.))
                .m(u(-3.))
                .rounded(u(5.))
                .child(context_meter(st.context_filled, &st.context_label)),
            "composer-context",
            ComposerHit::Context,
            &on,
            |s| s.bg(color(hover_fill(PILL))),
        );
        let meter = div()
            .id("composer-context-tip")
            .tooltip(text_tip(ctx_tip))
            .child(meter)
            .into_any_element();
        let send = clickable(
            send_button_full(st.busy),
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
            |s| s.bg(color(SEND_HOVER)),
        );
        let typing = st.mode.as_ref() == "insert";
        let ctx_open = matches!(&self.menu, Some((ComposerMenu::Context, _, _)));
        // Where the box and the meter were last drawn: the context panel stands above the box,
        // 40 px past the meter's right edge (page `ctxPlace`).
        let geo = window
            .use_keyed_state("composer-geo", cx, |_, _| Geo::default())
            .read(cx)
            .clone();
        let (box_at, meter_at) = (geo.boxed.get(), geo.meter.get());
        let rem = window.rem_size();
        let ctx_at = gpui::point(
            meter_at.right() + u(CTX_FROM_METER).to_pixels(rem),
            box_at.top() - u(CTX_ABOVE_BOX).to_pixels(rem),
        );
        let (plus, meter, model) = match self.menu {
            Some((at, rows, cursor)) => {
                let pop = |anchor: AnyElement, id: &'static str| {
                    // The attach rows carry a "not available yet" hint: wider.
                    let w = match at {
                        ComposerMenu::Attach => 290.,
                        ComposerMenu::Context | ComposerMenu::Model => 200.,
                    };
                    let mut p = popover(id, anchor, rows.clone(), cursor).width(w);
                    if at == ComposerMenu::Model {
                        // Models and Effort, then the levels beside them.
                        p = p.columns(rows.len() - 5).width(186.);
                    }
                    if let Some(h) = &on {
                        let (a, b) = (h.clone(), h.clone());
                        p = p
                            .on_pick(move |i, w, cx| a(ComposerHit::Pick(i), w, cx))
                            .on_dismiss(move |w, cx| b(ComposerHit::Dismiss, w, cx));
                    }
                    p.into_any_element()
                };
                match at {
                    ComposerMenu::Attach => (pop(plus, "composer-attach-menu"), meter, model),
                    ComposerMenu::Model => (plus, meter, pop(model, "composer-model-menu")),
                    // The context panel is not a list: it is drawn after the box (below).
                    ComposerMenu::Context => (plus, meter, model),
                }
            }
            None => (plus, meter, model),
        };
        let controls = div()
            .flex()
            .items_center()
            .mr(u(-4.5))
            .min_w_0()
            .child(mode_tag(&st.mode))
            .child(gap(10.))
            .child(plus)
            .child(div().flex_1().min_w_0())
            .child(
                div()
                    .flex_none()
                    .relative()
                    .child(meter)
                    .child(probe(geo.meter.clone())),
            )
            .child(gap(12.))
            .child(model)
            .child(gap(12.))
            .child(send);
        div()
            .w_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(tab)
                    // The open suggestion list bulges over this edge: its status would poke out
                    // past the bulge's right join, so it hides until the list shuts.
                    .children(st.status.filter(|_| !suggesting).map(|(s, err)| {
                        // Right of the branch tab: the controls row has no room in a 510 px window.
                        composer_status(status_words(&s, err))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(12.))
                    .px(u(16.))
                    .pt(u(16.))
                    .pb(u(12.))
                    .rounded_tr(u(14.))
                    .rounded_br(u(14.))
                    .rounded_bl(u(14.))
                    .bg(color(if typing { PILL_FOCUS } else { PILL }))
                    .relative()
                    .child(probe(geo.boxed.clone()))
                    .children((!self.queue.is_empty()).then(|| queue_tray(self.queue, &on)))
                    .children((!self.chips.is_empty()).then(|| chip_row(self.chips, &on)))
                    .children(self.cue.map(|cue| {
                        text(TYPE_META, ACCENT_TEXT)
                            .debug_selector(|| "composer-cache-cue".into())
                            .child(cue)
                    }))
                    .child(
                        div()
                            .min_h(u(21.))
                            .font_family(ui_font())
                            .text_size(u(TYPE_BODY))
                            .text_color(color(TEXT_HINT))
                            .child(self.text_area),
                    )
                    .child(controls)
                    .children(self.context.filter(|_| ctx_open).map(|data| {
                        let mut popup =
                            context_popup("composer-context-menu", data, ctx_open, ctx_at);
                        if let Some(h) = &on {
                            let h = h.clone();
                            popup = popup.on_close(move |w, cx| h(ComposerHit::Dismiss, w, cx));
                        }
                        popup
                    }))
                    // Last, so it draws over what is under the box's top edge.
                    .children(
                        self.suggest.map(|(list, at)| {
                            div().absolute().left(u(at.x)).top(u(at.y)).child(list)
                        }),
                    ),
            )
            .into_any_element()
    }
}
