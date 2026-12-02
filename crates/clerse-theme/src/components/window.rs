//! Folder-tab windows, folded items, tab stacks, sections.

use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use crate::shapes::{self, FadeEdge, TabGeom, TabStyle};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, Window, canvas, div, px,
};
use std::rc::Rc;

/// Design px per px at the current rem size (chrome-drawn shapes work in pixels).
fn k(window: &Window) -> f32 {
    f32::from(window.rem_size()) / 16.
}

fn tab_style(selected: bool, k: f32) -> TabStyle {
    if selected {
        TabStyle::selected(k)
    } else {
        TabStyle::unselected(k)
    }
}

/// A folder tab: a flow-sized box (so the width follows its content) with the tab shape painted
/// behind it. `selected` is the solid accent tab, the only one on screen. `plain` is a tab with
/// no outline in the raised grey (the composer's branch tab).
#[derive(IntoElement)]
pub struct FolderTab {
    height: f32,
    selected: bool,
    plain: bool,
    two_sided: bool,
    reader: bool,
    strong: bool,
    back: bool,
    waiting: bool,
    viewer: bool,
    picked: bool,
    pad_left: f32,
    pad_right: Option<f32>,
    gap: f32,
    children: Vec<AnyElement>,
}

pub fn folder_tab(height: f32, selected: bool) -> FolderTab {
    FolderTab {
        height,
        selected,
        plain: false,
        two_sided: false,
        reader: false,
        strong: false,
        back: false,
        waiting: false,
        viewer: false,
        picked: false,
        pad_left: 12.,
        pad_right: None,
        gap: 7.,
        children: vec![],
    }
}

impl FolderTab {
    pub fn plain(mut self) -> Self {
        self.plain = true;
        self
    }
    /// Slant on both sides (inner tabs of a stack).
    pub fn two_sided(mut self) -> Self {
        self.two_sided = true;
        self
    }
    /// The Reader view's big title tab (`TabGeom::reader`: tighter corner and shoulder).
    pub fn reader(mut self) -> Self {
        self.reader = true;
        self
    }
    /// Grey tab with the strong accent outline (the front tab of a Reader stack).
    pub fn strong(mut self, on: bool) -> Self {
        self.strong = on;
        self
    }
    /// A tab behind the front one in a Reader stack: a fainter outline.
    pub fn back(mut self, on: bool) -> Self {
        self.back = on;
        self
    }
    /// The tab of a window that waits for the user: outlined in the waiting orange.
    pub fn waiting(mut self, on: bool) -> Self {
        self.waiting = on;
        self
    }
    /// A viewer's tab: solid muted orange, no outline.
    pub fn viewer(mut self, on: bool) -> Self {
        self.viewer = on;
        self
    }
    /// The selected View's tab: a step lighter.
    pub fn picked(mut self, on: bool) -> Self {
        self.picked = on;
        self
    }
    pub fn pad_left(mut self, p: f32) -> Self {
        self.pad_left = p;
        self
    }
    /// Right padding, including the slant. Default fits a window tab.
    pub fn pad_right(mut self, p: f32) -> Self {
        self.pad_right = Some(p);
        self
    }
    pub fn gap(mut self, g: f32) -> Self {
        self.gap = g;
        self
    }
}

impl ParentElement for FolderTab {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for FolderTab {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let picked = self.picked;
        let (selected, plain, two_sided, reader, strong, back, waiting, viewer, h) = (
            self.selected,
            self.plain,
            self.two_sided,
            self.reader,
            self.strong,
            self.back,
            self.waiting,
            self.viewer,
            self.height,
        );
        let slant = TabGeom::for_height(px(h)).slant_width(px(h));
        let tab_shape = move |wait: gpui::Hsla| {
            canvas(
                |_, _, _| {},
                move |bounds: Bounds<Pixels>, _, window, _| {
                    let k = k(window);
                    let mut style = tab_style(selected, k);
                    if strong {
                        style.outline = Some(color(ACCENT_OUTLINE));
                        style.fill = color(TAB_FRONT);
                    }
                    if back {
                        style.outline = Some(color_a(ACCENT_OUTLINE_BACK_A));
                    }
                    if plain {
                        style = TabStyle {
                            fill: color(PILL),
                            outline: None,
                            outline_width: px(1.),
                        };
                    }
                    let mut g = if reader {
                        TabGeom::reader(bounds.size.height)
                    } else {
                        TabGeom::for_height(bounds.size.height)
                    };
                    g.two_sided = two_sided;
                    if viewer {
                        style.fill = color(if picked { VIEW_TAB_PICKED } else { VIEW_TAB });
                        style.outline = None;
                    }
                    if waiting {
                        style.outline = Some(wait);
                    }
                    shapes::paint_tab(window, bounds, &g, &style);
                },
            )
        };
        let shape = if waiting {
            motion::pulse(div(), "wait-tab", WAIT_PULSE_MS, move |_, t| {
                div()
                    .absolute()
                    .size_full()
                    .child(tab_shape(wait_border(t)).size_full())
            })
        } else {
            tab_shape(color(WAITING))
                .absolute()
                .size_full()
                .into_any_element()
        };
        // The shape covers the whole box; padding lives on an inner box so it never shifts the shape.
        div()
            .relative()
            .h(u(h))
            .flex_none()
            // Never wider than a parent with a set width (`tab_slot`); the label shrinks inside.
            .max_w_full()
            .child(shape)
            .child(
                div()
                    .h_full()
                    .min_w_0()
                    .pl(u(self.pad_left))
                    .pr(u(self.pad_right.unwrap_or(f32::from(slant) + 0.62 * h)))
                    .flex()
                    .items_center()
                    .gap(u(self.gap))
                    .children(self.children),
            )
    }
}

/// The border colour of a waiting window at pulse phase `t`: `WAIT_PULSE_HI` to `WAIT_PULSE_LO`
/// and back. With motion off it is the solid `WAITING`.
fn wait_border(t: f32) -> gpui::Hsla {
    if motion::disabled() {
        return color(WAITING);
    }
    let (hi, lo, l) = (WAIT_PULSE_HI, WAIT_PULSE_LO, motion::breath(t));
    let ch = |sh: u32| {
        let (a, b) = (((hi >> sh) & 0xFF) as f32, ((lo >> sh) & 0xFF) as f32);
        ((a + (b - a) * l).round() as u32) << sh
    };
    color(ch(16) | ch(8) | ch(0))
}

/// A waiting window's frame: its border pulses (see [`wait_border`]).
fn waiting_frame(frame: Div, id: &'static str) -> AnyElement {
    motion::pulse(frame, id, WAIT_PULSE_MS, |f, t| {
        f.border_color(wait_border(t))
    })
}

/// What sits before a tab title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabLead {
    /// A status dot (nothing for `DotState::None`).
    Dot(DotState),
    /// A kind icon: diff, terminal output, PDF.
    Icon(Icon),
}

/// A chat's state on its tab, as a pill after the title in place of the plain meta word
/// (owner's preview). A chat with nothing going on has no pill: its age is the meta word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pill {
    /// A turn is running: a dot that breathes.
    Live,
    /// A request waits for the user: orange, with a ring pinging from the dot.
    Waiting,
    /// The last turn failed.
    Failed,
    /// The last turn was stopped by the user: a square, not a dot.
    Stopped,
}

/// Where a pill sits, which sets its size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PillSize {
    /// The selected tab.
    Tab,
    TabSmall,
    /// A menu table row: 20 px, radius 5, 11.5 px mono.
    Row,
    /// Row on the cursor row's accent fill.
    RowCursor,
}

/// The pill itself: a mark, then `word` in mono.
pub(super) fn status_pill(pill: Pill, word: &str, size: PillSize) -> Div {
    let big = size == PillSize::Tab;
    let row = matches!(size, PillSize::Row | PillSize::RowCursor);
    let (fill, fg, mark) = match pill {
        Pill::Live => (color_a(PILL_DARK_A), PILL_LIVE_TEXT, PILL_LIVE_TEXT),
        // Menu rows: brick, and a lighter brick on the cursor row (the preview's old colouring).
        Pill::Waiting if size == PillSize::RowCursor => {
            (color(PILL_ROW_WAITING_CURSOR), CREAM, CREAM)
        }
        Pill::Waiting if size == PillSize::Row => (color(BRICK), CREAM, CREAM),
        Pill::Waiting => (color(WAITING), PILL_WAITING_TEXT, PILL_WAITING_TEXT),
        Pill::Failed => (color_a(PILL_FAILED_A), PILL_FAILED_TEXT, PILL_FAILED_DOT),
        Pill::Stopped => (color_a(PILL_DARK_A), PILL_STOPPED_TEXT, PILL_STOPPED_TEXT),
    };
    let (h, size, d) = if row {
        (ROW_PILL, TYPE_ROW_PILL, TAB_PILL_DOT)
    } else if big {
        (TAB_PILL, TYPE_TAB_PILL, TAB_PILL_DOT)
    } else {
        (TAB_PILL_SMALL, TYPE_TAB_PILL_SMALL, TAB_PILL_DOT_SMALL)
    };
    // The mark's box keeps its size while the dot inside it breathes or pings.
    let slot = div()
        .relative()
        .flex_none()
        .size(u(d))
        .flex()
        .items_center()
        .justify_center();
    let dot = move |scale: f32| div().flex_none().size(u(d * scale)).bg(color(mark));
    let mark: AnyElement = match pill {
        // Halfway through a breath the dot is at 35% opacity and 70% size.
        Pill::Live => motion::pulse(slot, "pill-breath", motion::BREATH_MS, move |slot, t| {
            let b = motion::breath(t);
            slot.child(dot(1. - 0.3 * b).rounded_full().opacity(1. - 0.65 * b))
        }),
        // A ring grows 5 px out of the dot and fades, done by 70% of the period.
        Pill::Waiting => motion::pulse(slot, "pill-ping", motion::PING_MS, move |slot, t| {
            let p = (t / 0.7).min(1.);
            slot.child(
                div()
                    .absolute()
                    .top(u(-5. * p))
                    .left(u(-5. * p))
                    .size(u(d + 10. * p))
                    .rounded_full()
                    .bg(color_a(PILL_WAITING_RING_A))
                    .opacity(1. - p),
            )
            .child(dot(1.).rounded_full())
        }),
        Pill::Failed => slot.child(dot(1.).rounded_full()).into_any_element(),
        Pill::Stopped => slot.child(dot(1.).rounded(u(1.5))).into_any_element(),
    };
    div()
        .flex_none()
        .h(u(h))
        .pl(u(if big { 9. } else { 7. }))
        .pr(u(if big { 10. } else { 8. }))
        .rounded(u(if row {
            ROW_PILL_RADIUS
        } else {
            TAB_PILL_RADIUS
        }))
        .bg(fill)
        .flex()
        .items_center()
        .gap(u(if big { 7. } else { 6. }))
        .child(mark)
        .child(
            mono(size, fg)
                .font_weight(WEIGHT_MEDIUM)
                .child(SharedString::from(word.to_string())),
        )
}

/// Tab label parts: lead, title, meta, in the sizes of the selected (main) or other windows.
/// With `pill` the meta word is drawn as that status pill.
fn tab_label(
    selected: bool,
    lead: TabLead,
    title: &str,
    meta: Option<&str>,
    pill: Option<Pill>,
) -> Vec<AnyElement> {
    let tsize = if selected {
        TYPE_WINDOW_TITLE
    } else {
        TYPE_LABEL
    };
    tab_label_at(selected, tsize, lead, title, meta, pill)
}

/// A running turn's time so far, after the status on a tab: quiet mono, no pill.
fn tab_time(selected: bool, time: &str) -> Div {
    let (size, c) = if selected {
        (TYPE_TAB_PILL, TAB_META_ON_ACCENT)
    } else {
        (TYPE_TAB_PILL_SMALL, TEXT_HINT)
    };
    mono(size, c)
        .flex_none()
        .child(SharedString::from(time.to_string()))
}

fn tab_label_at(
    selected: bool,
    tsize: f32,
    lead: TabLead,
    title: &str,
    meta: Option<&str>,
    pill: Option<Pill>,
) -> Vec<AnyElement> {
    let t = title_text(tsize, title).into_any_element();
    tab_label_with(selected, lead, t, meta, pill)
}

/// The tab's title text; it gives way when the tab runs out of room (see `tab_slot`).
fn title_text(tsize: f32, title: &str) -> Div {
    text_w(tsize, TEXT, WEIGHT_SEMIBOLD)
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .child(SharedString::from(title.to_string()))
}

/// [`tab_label_at`] with the title element given (an inline rename field replaces the text).
fn tab_label_with(
    selected: bool,
    lead: TabLead,
    title: AnyElement,
    meta: Option<&str>,
    pill: Option<Pill>,
) -> Vec<AnyElement> {
    let mut v: Vec<AnyElement> = vec![];
    let hover = if selected { TEXT } else { TEXT_SECONDARY };
    match lead {
        TabLead::Dot(d) => {
            let d = if selected && d != DotState::None {
                DotState::OnAccent
            } else {
                d
            };
            if d != DotState::None {
                v.push(dot(d).into_any_element());
            }
        }
        TabLead::Icon(i) => v.push(
            icon(
                i,
                u(15.),
                color(if selected {
                    TAB_META_ON_ACCENT
                } else {
                    TEXT_HINT
                }),
            )
            .group_hover(TAB_GROUP, move |s| s.text_color(color(hover)))
            .into_any_element(),
        ),
    }
    v.push(title);
    if let (Some(p), Some(m)) = (pill, meta) {
        v.push(
            status_pill(
                p,
                m,
                if selected {
                    PillSize::Tab
                } else {
                    PillSize::TabSmall
                },
            )
            .into_any_element(),
        );
    } else if let Some(m) = meta {
        v.push(
            text(
                if selected { TYPE_META } else { TYPE_TAB_META },
                if selected {
                    TAB_META_ON_ACCENT
                } else {
                    TEXT_HINT
                },
            )
            // Plain meta gives way before the title: a short title ("btw") stays whole while
            // "not in context · branch" is clipped (Verify B r2). The weight makes it shrink
            // first; once it is gone the title shrinks too.
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .map(|mut d| {
                d.style().flex_shrink = Some(META_SHRINK);
                d
            })
            .group_hover(TAB_GROUP, move |s| s.text_color(color(hover)))
            .child(SharedString::from(m.to_string()))
            .into_any_element(),
        );
    }
    v
}

/// How much faster a tab's plain meta shrinks than its title (flex-shrink weight).
const META_SHRINK: f32 = 1000.;

/// Where a tab sits on a window's top edge: from the left, hugging its label, but never
/// reaching into the last `keep` px (the window controls). `tab` is the tab's own box (it may
/// carry the click handler); when the label is too long a plain meta text is cut first, then
/// the title, so the status pill and the controls always show.
/// ponytail: the cut is a hard clip. gpui 0.2.2 only draws the ellipsis for text it shaped at
/// the narrow width, and a flex-shrunk title was shaped at its natural one; measuring the
/// title (as `Crumb` does) would give a real ellipsis.
fn tab_slot(tab: AnyElement, keep: f32) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right(u(keep))
        .flex()
        .child(div().min_w_0().child(tab))
}

pub type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type DownHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
type HoverHandler = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Group name of a clickable tab: its meta text and kind icon brighten on hover.
pub const TAB_GROUP: &str = "clerse-tab";

/// `tab` with a click handler (pointer cursor, hover group), when it has one and an id scope.
fn clickable_tab(
    tab: Div,
    id: &Option<ElementId>,
    on: &Option<ClickHandler>,
    down: &Option<DownHandler>,
) -> AnyElement {
    match (id, on) {
        (Some(_), Some(h)) => {
            let h = h.clone();
            let tab = tab
                .id("win-tab")
                .group(TAB_GROUP)
                .cursor_pointer()
                .on_click(move |e, w, cx| h(e, w, cx));
            match down {
                Some(d) => {
                    let d = d.clone();
                    tab.on_mouse_down(MouseButton::Left, move |e, w, cx| d(e, w, cx))
                }
                None => tab,
            }
            .into_any_element()
        }
        _ => tab.into_any_element(),
    }
}

/// Window controls (`-` and the maximise glyph) on the right of the tab row.
fn controls(
    height: f32,
    selected: bool,
    id: &Option<ElementId>,
    min: &Option<ClickHandler>,
    max: &Option<ClickHandler>,
) -> Div {
    // Selected window: 14 px glyphs, centres 28 apart; other windows 11 px, 21 apart (canvas-1).
    let (isz, gap) = if selected { (14., 14.) } else { (11., 10.) };
    controls_sized(height, isz, gap, 2., id, min, max)
}

/// Window controls with `isz` px glyphs, `gap` apart, `right` px in from the right edge.
fn controls_sized(
    height: f32,
    isz: f32,
    gap: f32,
    right: f32,
    id: &Option<ElementId>,
    min: &Option<ClickHandler>,
    max: &Option<ClickHandler>,
) -> Div {
    let btn = |i: Icon, name: &'static str, h: &Option<ClickHandler>| -> AnyElement {
        let b = div().child(
            icon(i, u(isz), color(TEXT_HINT)).group_hover(name, |s| s.text_color(color(TEXT))),
        );
        match (id, h) {
            (Some(_), Some(h)) => {
                let h = h.clone();
                b.id(name)
                    .group(name)
                    .cursor_pointer()
                    .on_mouse_down(gpui::MouseButton::Left, keep_press)
                    .on_click(move |e, w, cx| h(e, w, cx))
                    .into_any_element()
            }
            _ => b.into_any_element(),
        }
    };
    div()
        .absolute()
        .top_0()
        .right(u(right))
        .h(u(height))
        .flex()
        .items_center()
        .gap(u(gap))
        .child(btn(Icon::Minus, "win-min", min))
        .child(btn(Icon::Maximize2, "win-max", max))
}

/// A tab control keeps its press: the window under it would select on it, and a selected tab
/// draws its controls bigger and elsewhere, so the release would miss and the first click do
/// nothing (Verify A, B). The control acts on its click without selecting the window.
fn keep_press(_: &gpui::MouseDownEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// Thin scrollbar thumb for a scrolled body: `top` and `height` are fractions of the body.
/// On the left (owner's preview), in the 2..6 px lane before the message cursor marker.
fn scrollbar(top: f32, height: f32) -> Div {
    div()
        .absolute()
        .left(u(2.))
        .top(gpui::relative(top))
        .h(gpui::relative(height))
        .w(u(4.))
        .rounded_full()
        .bg(color(CHECKBOX_BORDER))
}

/// Window: tab on the top-left, body below with radius 0 / 14 / 14 / 14, a 2 px border and a
/// 14 px scroll fade at both ends (messages fade out under the top one). Fill the parent; children are the body content.
#[derive(IntoElement)]
pub struct WindowFrame {
    id: Option<ElementId>,
    selected: bool,
    lead: TabLead,
    title: SharedString,
    meta: Option<SharedString>,
    pill: Option<Pill>,
    time: Option<SharedString>,
    show_controls: bool,
    on_min: Option<ClickHandler>,
    on_max: Option<ClickHandler>,
    /// A third control after maximise: close a chat (x) or delete a branch (bin).
    on_close: Option<(Icon, ClickHandler)>,
    /// A View's chain (V010 §4): lit when linked; click toggles, hover previews.
    on_link: Option<(bool, ClickHandler, HoverHandler)>,
    on_tab: Option<ClickHandler>,
    on_tab_down: Option<DownHandler>,
    on_title_dbl: Option<ClickHandler>,
    title_field: Option<AnyElement>,
    scroll: Option<(f32, f32)>,
    tab_pads: Option<(f32, f32, f32)>,
    big_controls: bool,
    viewer: bool,
    picked: bool,
    children: Vec<AnyElement>,
}

pub fn window_frame(selected: bool, title: impl Into<SharedString>) -> WindowFrame {
    WindowFrame {
        id: None,
        selected,
        lead: TabLead::Dot(DotState::None),
        title: title.into(),
        meta: None,
        pill: None,
        time: None,
        show_controls: true,
        on_min: None,
        on_max: None,
        on_close: None,
        on_link: None,
        on_tab: None,
        on_tab_down: None,
        on_title_dbl: None,
        title_field: None,
        scroll: None,
        tab_pads: None,
        big_controls: false,
        viewer: false,
        picked: false,
        children: vec![],
    }
}

impl WindowFrame {
    /// The View look (V010 §4): grey header tab, strip-grey frame fill, code-dark content.
    pub fn viewer(mut self) -> Self {
        self.viewer = true;
        self
    }
    /// The selected View (the one clicked last): its tab a step lighter.
    pub fn picked(mut self, on: bool) -> Self {
        self.picked = on;
        self
    }
    /// A View's chain control before the close x: lit while `linked`. `hover` gets true on
    /// enter and false on leave.
    pub fn on_link(
        mut self,
        linked: bool,
        click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        hover: impl Fn(bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_link = Some((linked, Rc::new(click), Rc::new(hover)));
        self
    }
    /// Scope for the control handlers; required for `on_minimize` / `on_maximize` to be attached.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
    /// Kind icon before the title (diff, terminal, PDF); chats have none.
    pub fn icon(mut self, i: Icon) -> Self {
        self.lead = TabLead::Icon(i);
        self
    }
    pub fn meta(mut self, m: impl Into<SharedString>) -> Self {
        self.meta = Some(m.into());
        self
    }
    /// Draw the meta word as a status pill (a chat that is live, waiting, failed or stopped).
    pub fn pill(mut self, p: Pill) -> Self {
        self.pill = Some(p);
        self
    }
    /// A running turn's time so far ("12s"), drawn after the status.
    pub fn time(mut self, t: impl Into<SharedString>) -> Self {
        self.time = Some(t.into());
        self
    }
    pub fn controls(mut self, c: bool) -> Self {
        self.show_controls = c;
        self
    }
    pub fn on_minimize(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_min = Some(Rc::new(f));
        self
    }
    pub fn on_maximize(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_max = Some(Rc::new(f));
        self
    }
    /// A third control, `i` (x = close a chat, bin = delete a branch). Needs `id`.
    pub fn on_close(
        mut self,
        i: Icon,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Some((i, Rc::new(f)));
        self
    }
    /// A click on the tab (double clicks too: see `ClickEvent::click_count`). Needs `id`.
    pub fn on_tab_click(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab = Some(Rc::new(f));
        self
    }
    /// A double click on the title text (not the rest of the tab; it is not passed on to
    /// `on_tab_click`). Needs `id`.
    pub fn on_title_double_click(
        mut self,
        f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_title_dbl = Some(Rc::new(f));
        self
    }
    /// Draw `field` (an inline text field) in place of the title text, `width` design px wide.
    /// Pointer presses in it stop here, so they never start a window drag.
    pub fn title_field(mut self, field: impl IntoElement, width: f32) -> Self {
        let tsize = if self.selected {
            TYPE_WINDOW_TITLE
        } else {
            TYPE_LABEL
        };
        self.title_field = Some(
            text_w(tsize, TEXT, WEIGHT_SEMIBOLD)
                .w(u(width))
                .flex_none()
                .h(u(if self.selected { 28. } else { 22. }))
                .px(u(6.))
                .mx(u(-6.))
                .flex()
                .items_center()
                .rounded(u(6.))
                .bg(color_a(TITLE_FIELD_FILL_A))
                .id("win-title-field")
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(field)
                .into_any_element(),
        );
        self
    }
    /// Mouse down on the tab (a window drag starts here). Needs `id`.
    pub fn on_tab_down(
        mut self,
        f: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab_down = Some(Rc::new(f));
        self
    }
    /// Tab label padding: `left`, icon-to-title `gap`, and `extra` px added to the right side
    /// (the Reader's side windows line up with its folded items).
    pub fn tab_pads(mut self, left: f32, gap: f32, extra: f32) -> Self {
        self.tab_pads = Some((left, gap, extra));
        self
    }
    /// Larger, wider-spaced `-` / maximise glyphs (Reader side windows: 15 px, centres 27 apart).
    pub fn big_controls(mut self) -> Self {
        self.big_controls = true;
        self
    }
    /// Show a scrollbar thumb: `top` and `height` as fractions (0..1) of the body.
    pub fn scrolled(mut self, top: f32, height: f32) -> Self {
        self.scroll = Some((top, height));
        self
    }
}

impl ParentElement for WindowFrame {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// Soft dark drop shadow under an open window (not a glow): darkens the canvas just below it.
pub fn window_shadow() -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: color_a(WINDOW_SHADOW_A),
        offset: gpui::point(px(0.), px(8.)),
        blur_radius: px(20.),
        spread_radius: px(-2.),
    }]
}

/// What the body's scroll fades blend into: a Viewer's content sits on `VIEWER_SURFACE`
/// (the window's own fill, `VIEWER_BODY`, is only the margin around it).
fn scroll_fade_base(viewer: bool) -> u32 {
    if viewer { VIEWER_SURFACE } else { WINDOW }
}

fn window_body(selected: bool, viewer: bool) -> Div {
    div()
        .relative()
        .shadow(window_shadow())
        .flex_1()
        .bg(color(if viewer { VIEWER_BODY } else { WINDOW }))
        .border_2()
        .border_color(color(if selected {
            SELECTED_BODY_BORDER
        } else {
            WINDOW_HAIRLINE
        }))
        .rounded_tr(u(WINDOW_RADIUS))
        .rounded_br(u(WINDOW_RADIUS))
        .rounded_bl(u(WINDOW_RADIUS))
        .overflow_hidden()
}

impl RenderOnce for WindowFrame {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (th, pad) = if self.selected {
            (TAB_SELECTED, 15.)
        } else {
            (TAB_WINDOW, 12.)
        };
        // A chat that waits for the user lights its whole frame, not just the pill.
        let waiting = self.pill == Some(Pill::Waiting);
        let mut tab = folder_tab(th, self.selected)
            .waiting(waiting)
            .viewer(self.viewer)
            .picked(self.picked)
            .pad_left(pad)
            .gap(if self.selected { 9. } else { 7. });
        if let Some((l, g, extra)) = self.tab_pads {
            let slant = f32::from(TabGeom::for_height(px(th)).slant_width(px(th)));
            tab = tab.pad_left(l).gap(g).pad_right(slant + 0.62 * th + extra);
        }
        let tsize = if self.selected {
            TYPE_WINDOW_TITLE
        } else {
            TYPE_LABEL
        };
        let title = match (self.title_field, self.id.is_some(), &self.on_title_dbl) {
            (Some(f), _, _) => f,
            (None, true, Some(h)) => {
                let h = h.clone();
                title_text(tsize, &self.title)
                    .id("win-title")
                    .debug_selector(|| "win-title".to_string())
                    .on_click(move |e, w, cx| {
                        if e.click_count() == 2 {
                            cx.stop_propagation();
                            h(e, w, cx);
                        }
                    })
                    .into_any_element()
            }
            _ => {
                let sel = format!("tab-title-{}", self.title);
                title_text(tsize, &self.title)
                    .debug_selector(move || sel.clone())
                    .into_any_element()
            }
        };
        let tab = tab
            .children(tab_label_with(
                self.selected,
                self.lead,
                title,
                self.meta.as_ref().map(|m| m.as_ref()),
                self.pill,
            ))
            .children(self.time.as_ref().map(|t| tab_time(self.selected, t)));
        let fade = color(scroll_fade_base(self.viewer));
        let body = window_body(self.selected, self.viewer)
            .mt(u(th))
            .child(div().size_full().children(self.children))
            .child(shapes::scroll_fade(FadeEdge::Top, u(14.), fade).rounded_tr(u(WINDOW_RADIUS)))
            .child(
                shapes::scroll_fade(FadeEdge::Bottom, u(14.), fade)
                    .rounded_bl(u(WINDOW_RADIUS))
                    .rounded_br(u(WINDOW_RADIUS)),
            )
            .children(self.scroll.map(|(t, h)| scrollbar(t, h)));
        let body = if waiting {
            waiting_frame(body, "wait-body")
        } else {
            body.into_any_element()
        };
        let big = self.big_controls;
        let ctl = self.show_controls.then(|| {
            if big {
                controls_sized(th, 15., 12., 3.5, &self.id, &self.on_min, &self.on_max)
            } else {
                controls(th, self.selected, &self.id, &self.on_min, &self.on_max)
            }
        });
        let close = self.on_close.clone().filter(|_| self.id.is_some());
        let isz = if self.selected || big { 14. } else { 11. };
        let link = self.on_link.clone().filter(|_| self.id.is_some());
        let ctl = match (ctl, &link) {
            (Some(c), Some((on, click, hover))) => {
                let (click, hover) = (click.clone(), hover.clone());
                Some(
                    c.child(
                        div()
                            .id("win-link")
                            .debug_selector(|| "win-link".to_string())
                            .group("win-link")
                            .cursor_pointer()
                            .on_mouse_down(gpui::MouseButton::Left, keep_press)
                            .on_click(move |e, w, cx| click(e, w, cx))
                            .on_hover(move |h, w, cx| hover(*h, w, cx))
                            .child(
                                icon(
                                    Icon::Link,
                                    u(isz),
                                    color(if *on { TEXT } else { TEXT_HINT }),
                                )
                                .group_hover("win-link", |s| s.text_color(color(TEXT))),
                            ),
                    ),
                )
            }
            (c, _) => c,
        };
        let ctl = match (ctl, &close) {
            (Some(c), Some((i, h))) => {
                let h = h.clone();
                let sel = format!("win-close-{}", self.id.clone().unwrap_or("frame".into()));
                Some(
                    c.child(
                        div()
                            .id("win-close")
                            .debug_selector(move || sel.clone())
                            .group("win-close")
                            .cursor_pointer()
                            .on_mouse_down(gpui::MouseButton::Left, keep_press)
                            .on_click(move |e, w, cx| h(e, w, cx))
                            .child(
                                icon(*i, u(isz), color(TEXT_HINT))
                                    .group_hover("win-close", |s| s.text_color(color(TEXT))),
                            ),
                    ),
                )
            }
            (c, _) => c,
        };
        let content = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(body)
            // Tab last: its fill covers the body's top border under it.
            .child(tab_slot(
                clickable_tab(div().child(tab), &self.id, &self.on_tab, &self.on_tab_down),
                // The two control glyphs and their gap, plus a little air.
                if !self.show_controls {
                    0.
                } else if self.selected || big {
                    58.
                } else {
                    44.
                } + if close.is_some() && self.show_controls {
                    WIN_CLOSE_SLOT
                } else {
                    0.
                } + if link.is_some() && self.show_controls {
                    WIN_CLOSE_SLOT
                } else {
                    0.
                },
            ))
            .children(ctl);
        match self.id {
            Some(id) => div().id(id).size_full().child(content).into_any_element(),
            None => content.into_any_element(),
        }
    }
}

/// One row of the Views panel: name, state word, and whether it is open (lit dot).
pub struct ViewsRow {
    pub name: SharedString,
    pub state: &'static str,
    pub open: bool,
}

type RowHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type PanelHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The Views panel (V010 §4 collection): a "Views" head with Tile and a close x, then one row per
/// View of the chat (dot, name, state); a click on a row opens that View.
pub fn views_panel(
    rows: Vec<ViewsRow>,
    on_row: RowHandler,
    on_tile: PanelHandler,
    on_close: PanelHandler,
) -> gpui::Stateful<Div> {
    let head = div()
        .flex()
        .items_center()
        .gap(u(10.))
        .child(
            div()
                .flex_1()
                .child(text_w(15., TEXT, WEIGHT_MEDIUM).child("Views")),
        )
        .child(
            div()
                .id("views-tile")
                .debug_selector(|| "views-tile".to_string())
                .px(u(10.))
                .py(u(3.))
                .rounded(u(7.))
                .bg(color(WINDOW_RAISED))
                .hover(|s| s.bg(color(hover_fill(WINDOW_RAISED))))
                .cursor_pointer()
                .child(text(TYPE_LABEL, TEXT).child("Tile"))
                .tooltip(text_tip_below("Tile the open Views beside the chat (g)"))
                .on_click(move |_, w, cx| on_tile(w, cx)),
        )
        .child(
            div()
                .id("views-close")
                .debug_selector(|| "views-close".to_string())
                .cursor_pointer()
                .group("views-close")
                .child(
                    icon(Icon::X, u(14.), color(TEXT_HINT))
                        .group_hover("views-close", |s| s.text_color(color(TEXT))),
                )
                .on_click(move |_, w, cx| on_close(w, cx)),
        );
    let empty = rows.is_empty();
    let list = rows.into_iter().enumerate().map(|(i, r)| {
        let on = on_row.clone();
        div()
            .id(("views-row", i))
            .debug_selector(move || format!("views-row-{i}"))
            .flex()
            .items_center()
            .gap(u(9.))
            .px(u(8.))
            .py(u(7.))
            .rounded(u(8.))
            .cursor_pointer()
            .hover(|s| s.bg(color(WINDOW_RAISED)))
            .child(
                div()
                    .flex_none()
                    .size(u(8.))
                    .rounded_full()
                    .bg(color(if r.open {
                        VIEWS_DOT_OPEN
                    } else {
                        VIEWS_DOT_IDLE
                    })),
            )
            .child(
                text_w(
                    TYPE_BODY,
                    if r.state == "closed" { TEXT_HINT } else { TEXT },
                    WEIGHT_MEDIUM,
                )
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(r.name),
            )
            .child(text(TYPE_LABEL, TEXT_HINT).flex_none().child(r.state))
            .on_click(move |_, w, cx| on(i, w, cx))
    });
    div()
        .id("views-panel")
        .debug_selector(|| "views-panel".to_string())
        .w(u(VIEWS_PANEL_W))
        .flex()
        .flex_col()
        .gap(u(10.))
        .px(u(16.))
        .py(u(14.))
        .bg(color(WINDOW))
        .border_2()
        .border_color(color(WINDOW_HAIRLINE))
        .rounded(u(18.))
        .shadow(window_shadow())
        // A click inside never reaches the canvas behind it.
        .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(head)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(u(2.))
                .children(list)
                .when(empty, |d| {
                    d.child(
                        text(TYPE_LABEL, TEXT_HINT)
                            .child("No Views yet: click a file in a tool line"),
                    )
                }),
        )
}

/// A hover tooltip that shows `text` in full (a View tab's title cut by its ellipsis).
pub fn text_tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    tip(text.into(), 0.)
}

/// [`text_tip`] dropped below the pointer's row (gpui opens tips at the pointer), so it does not
/// cover the controls beside a button on that row (the Views panel's x, Verify B v4).
fn text_tip_below(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    tip(text.into(), 24.)
}

fn tip(text: SharedString, drop: f32) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    move |_, cx| {
        let t = text.clone();
        gpui::AppContext::new(cx, |_| TextTip(t, drop)).into()
    }
}

/// Text, and how far below the pointer it starts (design px).
struct TextTip(SharedString, f32);

impl gpui::Render for TextTip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div().pt(u(self.1)).child(
            div()
                .debug_selector(|| "text-tip".to_string())
                .px(u(8.))
                .py(u(4.))
                .rounded(u(6.))
                .bg(color(WINDOW_RAISED))
                .border_1()
                .border_color(color(WINDOW_HAIRLINE))
                .child(text(TYPE_LABEL, TEXT).child(self.0.clone())),
        )
    }
}

/// Folded tabs hug their text 7 px tighter than window tabs (canvas-2 Ideas grid).
fn folded_pad_right(h: f32) -> f32 {
    f32::from(TabGeom::for_height(px(h)).slant_width(px(h))) + 0.62 * h - 7.
}

/// A folded item (parked or context): a tab that hugs its title and meta, over a thin body
/// sliver, chevron at the right. `lead` is the dot or icon before the title.
pub fn folded(lead: TabLead, title: &str, meta: &str) -> Div {
    folded_tab(lead, title, meta, None, 0., false)
}

/// [`folded`] whose tab reaches `extra` px further right (Reader side columns).
pub fn folded_pad(lead: TabLead, title: &str, meta: &str, extra: f32) -> Div {
    folded_tab(lead, title, meta, None, extra, false)
}

/// A folded chat that is live, waiting, failed or stopped: `word` in a status pill.
pub fn folded_pill(title: &str, word: &str, pill: Pill) -> Div {
    folded_tab(
        TabLead::Dot(DotState::None),
        title,
        word,
        Some(pill),
        0.,
        false,
    )
}

fn folded_tab(
    lead: TabLead,
    title: &str,
    meta: &str,
    pill: Option<Pill>,
    extra: f32,
    viewer: bool,
) -> Div {
    let tab_h = FOLD_TAB;
    let waiting = pill == Some(Pill::Waiting);
    // Body sliver, rounded 0 / 6 / 6 / 6; the tab's fill covers its top border.
    let sliver = div()
        .absolute()
        .top(u(tab_h))
        .left_0()
        .right_0()
        .bottom_0()
        .bg(color(if viewer { VIEWER_BODY } else { WINDOW }))
        .border_1()
        .border_color(color(WINDOW_HAIRLINE))
        .rounded_tr(u(6.))
        .rounded_br(u(6.))
        .rounded_bl(u(6.));
    div()
        .relative()
        .w_full()
        // The base is whatever the rect leaves under the tab (FOLD_BASE in a live layout); never
        // thinner than the old 14 px sliver, for a parent without a height.
        .h_full()
        .min_h(u(tab_h + 14.))
        .child(if waiting {
            waiting_frame(sliver, "wait-sliver")
        } else {
            sliver.into_any_element()
        })
        .child(tab_slot(
            folder_tab(tab_h, false)
                .waiting(waiting)
                .viewer(viewer)
                .pad_right(folded_pad_right(tab_h) + extra)
                .pad_left(if matches!(lead, TabLead::Icon(_)) {
                    19.
                } else {
                    17.
                })
                .gap(if matches!(lead, TabLead::Icon(_)) {
                    7.
                } else {
                    9.
                })
                .children(tab_label(false, lead, title, Some(meta), pill))
                .into_any_element(),
            // As wide as the item at most; a long tab may still run under the plus, as before.
            0.,
        ))
        .child(
            div()
                .absolute()
                .top_0()
                .right(u(3.))
                .h(u(tab_h))
                .flex()
                .items_center()
                // A folded window opens again: a plus (owner's preview), not a chevron.
                .child(icon(Icon::Plus, u(14.), color(TEXT_HINT))),
        )
}

/// A minimised View: only its tab (the View's orange tab), with restore (+) and, when given,
/// close (x) beside it; no body. The caller sizes the rect to `MIN_VIEW_W` x `FOLD_TAB`.
/// Needs an id scope (the buttons are `min-restore` / `min-close`).
pub fn minimised_view(
    lead: TabLead,
    title: &str,
    meta: &str,
    on_restore: ClickHandler,
    on_close: Option<ClickHandler>,
) -> Div {
    let tab_h = FOLD_TAB;
    let btn = |name: &'static str, i: Icon| {
        div()
            .id(name)
            .debug_selector(move || name.to_string())
            .flex_none()
            .cursor_pointer()
            .p(u(4.))
            .rounded(u(4.))
            .hover(|s| s.bg(color(ATTACH_OPEN)))
            .child(icon(i, u(14.), color(TEXT_HINT)))
    };
    div()
        .h(u(tab_h))
        .w_full()
        .flex()
        .items_center()
        .gap(u(2.))
        .child({
            let f = on_restore.clone();
            div()
                .id("min-tab")
                .group(TAB_GROUP)
                .cursor_pointer()
                .min_w_0()
                .overflow_hidden()
                .on_click(move |e, w, cx| f(e, w, cx))
                .child(
                    folder_tab(tab_h, false)
                        .viewer(true)
                        .pad_right(folded_pad_right(tab_h))
                        .pad_left(if matches!(lead, TabLead::Icon(_)) {
                            19.
                        } else {
                            17.
                        })
                        .gap(if matches!(lead, TabLead::Icon(_)) {
                            7.
                        } else {
                            9.
                        })
                        .children(tab_label(false, lead, title, Some(meta), None)),
                )
        })
        .child(btn("min-restore", Icon::Plus).on_click(move |e, w, cx| on_restore(e, w, cx)))
        .children(on_close.map(|f| btn("min-close", Icon::X).on_click(move |e, w, cx| f(e, w, cx))))
}

/// One tab of a [`TabStack`].
pub struct StackTab {
    pub lead: TabLead,
    pub title: SharedString,
    pub meta: Option<SharedString>,
    /// Draw `meta` as this status pill.
    pub pill: Option<Pill>,
}

/// Stack of same-kind windows: folder tabs offset to the right and one step lower each; the last
/// tab is the front window, whose body (children) and controls show. Offsets come from here.
#[derive(IntoElement)]
pub struct TabStack {
    tabs: Vec<StackTab>,
    row: Option<(Vec<f32>, bool)>,
    on_tab: Option<TabHandler>,
    on_min: Option<ClickHandler>,
    on_max: Option<ClickHandler>,
    children: Vec<AnyElement>,
}

type TabHandler = Rc<dyn Fn(usize, &ClickEvent, &mut Window, &mut App)>;

pub fn tab_stack(tabs: Vec<StackTab>) -> TabStack {
    TabStack {
        tabs,
        row: None,
        on_tab: None,
        on_min: None,
        on_max: None,
        children: vec![],
    }
}

impl TabStack {
    /// A click on tab `i` (back to front, as given). Call inside an id scope.
    pub fn on_tab(
        mut self,
        f: impl Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_tab = Some(Rc::new(f));
        self
    }
    /// The front window's `-` and maximise controls (stepped form only).
    pub fn on_controls(
        mut self,
        min: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        max: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_min = Some(Rc::new(min));
        self.on_max = Some(Rc::new(max));
        self
    }
    /// Reader form (reading-2): every tab on one row, the FIRST tab is the front window and
    /// overlaps the next; `offsets` are each tab's left edge from the stack's left (design px).
    /// No stepped strips and no window controls. `strong`: the front tab gets the strong outline
    /// (the column's current stack; reading-2's diff stack).
    pub fn row(mut self, offsets: Vec<f32>, strong: bool) -> Self {
        self.row = Some((offsets, strong));
        self
    }
}

impl ParentElement for TabStack {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for TabStack {
    fn render(mut self, _: &mut Window, _: &mut App) -> impl IntoElement {
        if let Some((xs, strong)) = self.row.take() {
            return self.render_row(xs, strong).into_any_element();
        }
        let (h, step, x_step, r) = (TAB_STACK, STACK_STEP, 140., 10.);
        let n = self.tabs.len();
        let front = n.saturating_sub(1);
        let mut root = div().relative().size_full();
        for (i, t) in std::mem::take(&mut self.tabs).into_iter().enumerate() {
            let x = x_step * i as f32;
            let top = step * i as f32;
            // Stack tabs are main-size (canvas-2: 14 px titles, 13.5 px dot-to-title).
            let pad_right =
                f32::from(TabGeom::for_height(px(h)).slant_width(px(h))) + 0.62 * h + 8.;
            let mut tab = folder_tab(h, false)
                .pad_left(if i == 0 { 14. } else { 26. })
                .pad_right(pad_right)
                .gap(11.);
            if i > 0 {
                tab = tab.two_sided();
            }
            let tab = tab.children(tab_label_at(
                false,
                TYPE_BODY,
                t.lead,
                &t.title,
                t.meta.as_ref().map(|m| m.as_ref()),
                t.pill,
            ));
            if i < front {
                // Strip down to where the next folder's body starts.
                root = root.child(
                    div()
                        .absolute()
                        .top(u(top + h))
                        .left_0()
                        .right_0()
                        .h(u(step + r))
                        .bg(color(WINDOW))
                        .border_1()
                        .border_color(color(WINDOW_HAIRLINE))
                        .rounded_tr(u(r))
                        .when(i > 0, |d| d.rounded_tl(u(r))),
                );
            } else {
                root = root.child(
                    window_body(false, false)
                        .absolute()
                        .top(u(top + h))
                        .left_0()
                        .right_0()
                        .rounded_tl(u(14.))
                        .child(
                            div()
                                .size_full()
                                .children(std::mem::take(&mut self.children)),
                        ),
                );
            }
            root = root.child(self.tab_at(i, div().absolute().top(u(top)).left(u(x)).child(tab)));
        }
        let id = (self.on_min.is_some() || self.on_max.is_some())
            .then(|| ElementId::from("stack-controls"));
        // The buttons' ids ("win-min", "win-max") live in the caller's id scope.
        root.child(controls(h, false, &id, &self.on_min, &self.on_max).top(u(step * front as f32)))
            .into_any_element()
    }
}

impl TabStack {
    fn render_row(mut self, xs: Vec<f32>, strong: bool) -> Div {
        let h = TAB_STACK;
        let pad_right = f32::from(TabGeom::for_height(px(h)).slant_width(px(h))) + 0.62 * h - 10.;
        let body = window_body(false, false)
            .absolute()
            .top(u(h))
            .left_0()
            .right_0()
            .bottom_0()
            .child(
                div()
                    .size_full()
                    .children(std::mem::take(&mut self.children)),
            );
        let mut root = div().relative().size_full().child(body);
        // Back to front: the rightmost tab first, so each tab's slant lies over its right neighbour.
        for (i, t) in std::mem::take(&mut self.tabs).into_iter().enumerate().rev() {
            let x = xs.get(i).copied().unwrap_or(0.);
            let tab = folder_tab(h, false)
                .strong(strong && i == 0)
                .back(i > 0)
                .pad_left(18.)
                .pad_right(pad_right)
                .gap(10.)
                .children(tab_label_at(
                    false,
                    TYPE_LABEL,
                    t.lead,
                    &t.title,
                    t.meta.as_ref().map(|m| m.as_ref()),
                    t.pill,
                ));
            root = root.child(self.tab_at(i, div().absolute().top_0().left(u(x)).child(tab)));
        }
        root
    }

    /// Tab `i`'s box, clickable when there is a handler.
    fn tab_at(&self, i: usize, tab: Div) -> AnyElement {
        match &self.on_tab {
            Some(h) => {
                let h = h.clone();
                tab.id(("stack-tab", i))
                    .group(TAB_GROUP)
                    .cursor_pointer()
                    .on_click(move |e, w, cx| h(i, e, w, cx))
                    .into_any_element()
            }
            None => tab.into_any_element(),
        }
    }
}

/// Section: label (and count) above a very subtle fill, no border. Fill the parent; its last
/// child should be [`section_fill`].
pub fn section(label: &str, count: Option<u32>) -> Div {
    let mut head = div()
        .flex()
        .items_center()
        .gap(u(8.))
        .h(u(17.))
        .mb(u(9.))
        .px(u(6.))
        .child(text(TYPE_LABEL, TEXT_SECONDARY).child(SharedString::from(label.to_string())));
    if let Some(n) = count {
        head = head.child(mono(TYPE_META, TEXT_FAINT).child(SharedString::from(n.to_string())));
    }
    div().flex().flex_col().child(head)
}

/// The fill box of a section; put it as the last child of [`section`].
pub fn section_fill() -> Div {
    div()
        .flex_1()
        .rounded(u(16.))
        .bg(color_a(SECTION_FILL_A))
        .p(u(14.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_viewers_scroll_fades_blend_into_its_content_surface() {
        assert_eq!(scroll_fade_base(true), VIEWER_SURFACE);
        assert_eq!(scroll_fade_base(false), WINDOW);
    }

    #[test]
    fn the_waiting_border_pulses_between_its_two_colours_or_stands_solid() {
        if motion::disabled() {
            assert_eq!(wait_border(0.5), color(WAITING));
        } else {
            assert_eq!(wait_border(0.), color(WAIT_PULSE_HI));
            assert_eq!(wait_border(0.5), color(WAIT_PULSE_LO));
        }
    }
}
