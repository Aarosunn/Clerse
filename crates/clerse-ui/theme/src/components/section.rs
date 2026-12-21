//! A chat's section on the canvas (UX page `.psection`): its outline with the folder tab, the
//! title and state dot in it, the edges that resize it and the gutters between its tiles. The
//! tiles themselves are windows drawn over it.

use std::rc::Rc;

use gpui::{
    App, CursorStyle, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, px,
};

use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use crate::shapes;

/// What a section's chat is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionState {
    /// Nothing sent yet.
    Idle,
    /// A turn runs in the chat or one of its branches.
    Working,
    /// Something in it waits for the user: the outline turns brick.
    Waiting,
    /// It has content and nothing runs.
    Done,
}

impl SectionState {
    pub(super) fn dot(self) -> u32 {
        match self {
            SectionState::Idle => SECTION_DOT_IDLE,
            SectionState::Working => AGENT_DOT_LIVE,
            SectionState::Waiting => SECTION_DOT_WAITING,
            SectionState::Done => HISTORY_TAG,
        }
    }
}

/// The part of a section a press landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionHit {
    /// The title in the folder tab: moves the section.
    Title,
    /// The right or bottom edge or their corner: resizes it.
    Edge(HitZone),
    /// Gutter `i` of [`SectionFrame::gutters`]: shares the room between two tiles.
    Gutter(usize),
    /// The dash at the right of the tab row: folds the section to its tab, or unfolds it.
    Fold,
}

type SectionHandler = Rc<dyn Fn(SectionHit, &MouseDownEvent, &mut Window, &mut App)>;

/// A gutter: design px from the section's corner, and true between two columns.
pub type GutterSpec = ((f32, f32, f32, f32), bool);

/// A section filling its parent, which is `w` x `h` design px. The folder tab stands above it.
#[derive(IntoElement)]
pub struct SectionFrame {
    title: SharedString,
    state: SectionState,
    size: (f32, f32),
    gutters: Vec<GutterSpec>,
    folded: bool,
    dim: bool,
    on_down: Option<SectionHandler>,
    field: Option<(gpui::AnyElement, f32)>,
}

pub fn section_frame(
    title: impl Into<SharedString>,
    state: SectionState,
    size: (f32, f32),
) -> SectionFrame {
    SectionFrame {
        title: title.into(),
        state,
        size,
        gutters: vec![],
        folded: false,
        dim: false,
        on_down: None,
        field: None,
    }
}

impl SectionFrame {
    pub fn gutters(mut self, g: Vec<GutterSpec>) -> Self {
        self.gutters = g;
        self
    }

    /// Folded to its tab (UX page `.psection.sfolded`): no edges or gutters, and its fold button
    /// says it unfolds.
    pub fn folded(mut self, on: bool) -> Self {
        self.folded = on;
        self
    }

    /// Another chat is the selected one (UX page `.psection.dim`): the title recedes to the
    /// clay's ink at medium weight and the box takes a little more fill.
    pub fn dim(mut self, on: bool) -> Self {
        self.dim = on;
        self
    }

    /// Draw `field` (an inline text field) in place of the title, `width` design px wide. A press
    /// in it stops there, so it never moves the section.
    pub fn title_field(mut self, field: impl IntoElement, width: f32) -> Self {
        self.field = Some((field.into_any_element(), width));
        self
    }

    /// A left press on the title, an edge or a gutter (a second click of a double click too:
    /// `click_count`). The press stops there.
    pub fn on_down(
        mut self,
        f: impl Fn(SectionHit, &MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_down = Some(Rc::new(f));
        self
    }
}

/// From the section's left edge to its title's dot.
const TITLE_X: f32 = 20.;
const DOT: f32 = 8.;
const DOT_GAP: f32 = 7.;
/// The folder tab's tail, after the title.
const TAIL: f32 = 56.;

/// `title` as it fits a section `w` wide, and its width (design px).
fn fit_title(
    title: &SharedString,
    w: f32,
    dim: bool,
    window: &Window,
    cx: &App,
) -> (SharedString, f32) {
    let k = f32::from(window.rem_size()) / 16.;
    let font = gpui::Font {
        weight: if dim { WEIGHT_MEDIUM } else { WEIGHT_SEMIBOLD },
        ..gpui::font(ui_font())
    };
    let run = |s: &SharedString| gpui::TextRun {
        len: s.len(),
        font: font.clone(),
        color: color(SECTION_TITLE),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let measure = |s: &SharedString| {
        let line =
            (window.text_system()).shape_line(s.clone(), px(TYPE_SECTION * k), &[run(s)], None);
        f32::from(line.width) / k
    };
    let room = w - SECTION_RADIUS - TITLE_X - DOT - DOT_GAP - TAIL;
    let full = measure(title);
    if full <= room {
        return (title.clone(), full);
    }
    let cut = (cx.text_system())
        .line_wrapper(font.clone(), px(TYPE_SECTION * k))
        .truncate_line(title.clone(), px(room * k), "…", &mut vec![run(title)]);
    let w = measure(&cut);
    (cut, w)
}

/// The fold button (UX page `.smin`): a dash, 16 px in from the right edge in the tab row.
fn fold_button(folded: bool, on: &SectionHandler) -> impl IntoElement {
    const GROUP: &str = "clerse-section-fold";
    let on = on.clone();
    let label = if folded {
        "Unfold the section"
    } else {
        "Fold the section to its tab"
    };
    div()
        .id("section-fold")
        .debug_selector(|| "section-fold".into())
        .absolute()
        .right(u(SECTION_FOLD_RIGHT))
        .top(u(-SECTION_FOLD_TOP))
        .size(u(SECTION_FOLD_SIZE))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(SECTION_FOLD_RADIUS))
        .group(GROUP)
        .cursor_pointer()
        .hover(|s| s.bg(color(SECTION_FOLD_HOVER_BG)))
        .tooltip(text_tip(label))
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            on(SectionHit::Fold, e, w, cx)
        })
        .child(
            icon(Icon::Minus, u(SECTION_FOLD_ICON), color(SECTION_FOLD))
                .group_hover(GROUP, |s| s.text_color(color(SECTION_FOLD_HOVER))),
        )
}

fn gutter(i: usize, (r, beside): GutterSpec, on: &SectionHandler) -> impl IntoElement {
    const GROUP: &str = "clerse-gutter";
    let on = on.clone();
    let bar = div()
        .rounded(u(3.))
        .group_hover(GROUP, |s| s.bg(color(GUTTER_BAR)));
    div()
        .absolute()
        .left(u(r.0))
        .top(u(r.1))
        .w(u(r.2))
        .h(u(r.3))
        .flex()
        .items_center()
        .justify_center()
        .group(GROUP)
        .debug_selector(move || format!("gutter-{i}"))
        .cursor(if beside {
            CursorStyle::ResizeColumn
        } else {
            CursorStyle::ResizeRow
        })
        .on_mouse_down(MouseButton::Left, move |e, w, cx| {
            cx.stop_propagation();
            on(SectionHit::Gutter(i), e, w, cx)
        })
        .child(if beside {
            bar.w(u(3.)).h(u(44.))
        } else {
            bar.w(u(44.)).h(u(3.))
        })
}

impl RenderOnce for SectionFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (w, h) = self.size;
        let (title, title_w) = fit_title(&self.title, w, self.dim, window, cx);
        let (title, title_w) = match self.field {
            Some((field, width)) => (
                div()
                    .id("section-title-field")
                    .w(u(width))
                    .flex_none()
                    .px(u(6.))
                    .mx(u(-6.))
                    .rounded(u(6.))
                    .bg(color_a(TITLE_FIELD_FILL_A))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(field)
                    .into_any_element(),
                width,
            ),
            None => (title.into_any_element(), title_w),
        };
        let tab_w = TITLE_X + DOT + DOT_GAP + title_w + TAIL;
        let line = if self.state == SectionState::Waiting {
            BRICK
        } else {
            SECTION_LINE
        };
        let fill = if self.dim {
            SECTION_BOX_DIM_A
        } else {
            SECTION_BOX_A
        };
        let shape = canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let k = f32::from(window.rem_size()) / 16.;
                let o = shapes::section_outline(w, h, tab_w.round());
                let line = (SECTION_LINE_WIDTH, color(line));
                shapes::paint_curves(window, b, &o, k, color_a(fill), Some(line));
            },
        )
        .absolute()
        .size_full();
        let dot = div()
            .flex_none()
            .size(u(DOT))
            .rounded_full()
            .bg(color(self.state.dot()));
        let dot = if self.state == SectionState::Working {
            motion::pulse(dot, "section-live", motion::BREATH_MS, |d, t| {
                d.opacity(1. - 0.65 * motion::breath(t))
            })
        } else {
            dot.into_any_element()
        };
        let mut head = if self.dim {
            text_w(TYPE_SECTION, CLAY_INK, WEIGHT_MEDIUM)
        } else {
            text_w(TYPE_SECTION, SECTION_TITLE, WEIGHT_SEMIBOLD)
        }
        .absolute()
        .left(u(TITLE_X))
        .top(u(-SECTION_TAB))
        .h(u(SECTION_TAB))
        .flex()
        .items_center()
        .gap(u(DOT_GAP))
        .debug_selector(|| "section-title".into())
        .child(dot)
        .child(title);
        let mut out = div().relative().size_full().child(shape);
        if let Some(on) = self.on_down {
            let press = on.clone();
            head = head.cursor(HitZone::Head.cursor()).on_mouse_down(
                MouseButton::Left,
                move |e, w, cx| {
                    cx.stop_propagation();
                    press(SectionHit::Title, e, w, cx)
                },
            );
            out = out.child(fold_button(self.folded, &on));
            if !self.folded {
                let edge = on.clone();
                let edges = resize_handles(&HandleSpec::SECTION, w, h, move |z, e, w, cx| {
                    edge(SectionHit::Edge(z), e, w, cx)
                });
                out = out
                    .children(
                        (edges.into_iter())
                            .map(|(z, e)| e.debug_selector(move || format!("section-{z:?}"))),
                    )
                    .children(
                        (self.gutters.into_iter().enumerate()).map(|(i, g)| gutter(i, g, &on)),
                    );
            }
        }
        out.child(head)
    }
}

/// Where a dragged tile or chat would land (UX page `.bmark`): a see-through brick box filling
/// its parent, which is the exact place and size it would take.
pub fn landing_box() -> gpui::Div {
    div()
        .absolute()
        .size_full()
        .debug_selector(|| "landing-box".into())
        .rounded(u(LANDING_RADIUS))
        .bg(color_a(LANDING_FILL_A))
        .border(u(LANDING_LINE_W))
        .border_color(color_a(LANDING_LINE_A))
}
