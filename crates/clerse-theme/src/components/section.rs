//! A chat's section on the canvas (UX page `.psection`): its outline with the folder tab, the
//! title and state dot in it, the edges that resize it and the gutters between its tiles. The
//! tiles themselves are windows drawn over it.

use std::rc::Rc;

use gpui::{
    App, CursorStyle, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    RenderOnce, SharedString, Styled, Window, canvas, div, px,
};

use super::*;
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
    fn dot(self) -> u32 {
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
    on_down: Option<SectionHandler>,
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
        on_down: None,
    }
}

impl SectionFrame {
    pub fn gutters(mut self, g: Vec<GutterSpec>) -> Self {
        self.gutters = g;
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
fn fit_title(title: &SharedString, w: f32, window: &Window, cx: &App) -> (SharedString, f32) {
    let k = f32::from(window.rem_size()) / 16.;
    let font = gpui::Font {
        weight: WEIGHT_SEMIBOLD,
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
        let (title, title_w) = fit_title(&self.title, w, window, cx);
        let tab_w = TITLE_X + DOT + DOT_GAP + title_w + TAIL;
        let line = if self.state == SectionState::Waiting {
            BRICK
        } else {
            SECTION_LINE
        };
        let shape = canvas(
            |_, _, _| {},
            move |b, _, window, _| {
                let k = f32::from(window.rem_size()) / 16.;
                let o = shapes::section_outline(w, h, tab_w.round());
                let line = (SECTION_LINE_WIDTH, color(line));
                shapes::paint_curves(window, b, &o, k, color_a(SECTION_BOX_A), Some(line));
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
        let mut head = text_w(TYPE_SECTION, SECTION_TITLE, WEIGHT_SEMIBOLD)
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
            let edge = on.clone();
            let edges = resize_handles(&HandleSpec::SECTION, w, h, move |z, e, w, cx| {
                edge(SectionHit::Edge(z), e, w, cx)
            });
            out = out
                .children(
                    (edges.into_iter())
                        .map(|(z, e)| e.debug_selector(move || format!("section-{z:?}"))),
                )
                .children((self.gutters.into_iter().enumerate()).map(|(i, g)| gutter(i, g, &on)));
        }
        out.child(head)
    }
}
