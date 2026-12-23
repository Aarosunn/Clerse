use std::rc::Rc;

use gpui::{
    AnyElement, App, CursorStyle, ElementId, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, RenderOnce, SharedString, Styled, Window, canvas, div, px,
};

use super::name_field::{NAME_FIELD_PAD, text_width};
use super::*;
use crate::motion;
use crate::shapes;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionState {
    Idle,
    Working,
    Waiting,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionHit {
    Title,
    Edge(HitZone),
    /// Gutter `i` of the section's gutters: shares the room between two tiles.
    Gutter(usize),
}

type SectionHandler = Rc<dyn Fn(SectionHit, &MouseDownEvent, &mut Window, &mut App)>;

/// A gutter: design px from the section's corner, and true between two columns.
pub type GutterSpec = ((f32, f32, f32, f32), bool);

/// Fills its parent, which is `w` x `h` design px. The folder tab stands above it.
#[derive(IntoElement)]
pub struct SectionFrame {
    shows: Shows,
    id: Option<ElementId>,
    field: Option<(NameField, f32)>,
}

struct Shows {
    title: SharedString,
    state: SectionState,
    size: (f32, f32),
    gutters: Vec<GutterSpec>,
    dim: bool,
    plain: bool,
    on_down: Option<SectionHandler>,
}

impl PartialEq for Shows {
    fn eq(&self, other: &Self) -> bool {
        let all = |s: &Self| (s.state, s.size, s.dim, s.plain, s.on_down.is_some());
        all(self) == all(other) && self.title == other.title && self.gutters == other.gutters
    }
}

pub fn section_frame(
    title: impl Into<SharedString>,
    state: SectionState,
    size: (f32, f32),
) -> SectionFrame {
    SectionFrame {
        shows: Shows {
            title: title.into(),
            state,
            size,
            gutters: vec![],
            dim: false,
            plain: false,
            on_down: None,
        },
        id: None,
        field: None,
    }
}

impl SectionFrame {
    /// Keeps what is painted for as long as it shows the same. What [`Self::on_down`] does may hang
    /// on nothing but `id`.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn gutters(mut self, g: Vec<GutterSpec>) -> Self {
        self.shows.gutters = g;
        self
    }

    /// Another chat is the selected one.
    pub fn dim(mut self, on: bool) -> Self {
        self.shows.dim = on;
        self
    }

    /// A chat alone in its section: a plain box in fainter colours, the title free above it. It
    /// does not turn brick while something waits.
    pub fn plain(mut self, on: bool) -> Self {
        self.shows.plain = on;
        self
    }

    /// `field` in place of the title; the tab grows with it, up to `room` for the field
    /// ([`SECTION_NAME_KEEP`]).
    pub fn title_field(mut self, field: NameField, room: f32) -> Self {
        self.field = Some((field, room));
        self
    }

    pub fn on_down(
        mut self,
        f: impl Fn(SectionHit, &MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.shows.on_down = Some(Rc::new(f));
        self
    }
}

const TITLE_X: f32 = 20.;
const DOT: f32 = 8.;
const DOT_GAP: f32 = 7.;
const TAIL: f32 = 56.;
pub const SECTION_NAME_KEEP: f32 = 160.;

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
    let measure = |s: &SharedString| text_width(s, TYPE_SECTION, font.weight, window);
    let room = w - SECTION_RADIUS - TITLE_X - DOT - DOT_GAP - TAIL;
    let full = measure(title);
    if full <= room {
        return (title.clone(), full);
    }
    let run = gpui::TextRun {
        len: title.len(),
        font: font.clone(),
        color: color(SECTION_TITLE),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let cut = (cx.text_system())
        .line_wrapper(font.clone(), px(TYPE_SECTION * k))
        .truncate_line(title.clone(), px(room * k), "…", &mut vec![run]);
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
        let (shows, field) = (self.shows, self.field);
        let Some(id) = self.id else {
            return shows.draw(field, window, cx);
        };
        let within = px(shows.size.0);
        let edited = (field.is_some()).then(|| shows.draw(field, window, cx));
        let section = gpui::kept(id, within, shows, |shows, w, cx| shows.draw(None, w, cx));
        match edited {
            Some(edited) => section.instead(edited).into_any_element(),
            None => section.into_any_element(),
        }
    }
}

impl Shows {
    fn draw(
        &self,
        field: Option<(NameField, f32)>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (w, h) = self.size;
        let (title, title_w) = fit_title(&self.title, w, self.dim, window, cx);
        let (title, title_w) = match field {
            Some((field, room)) => {
                let weight = if self.dim {
                    WEIGHT_MEDIUM
                } else {
                    WEIGHT_SEMIBOLD
                };
                let field = (field.font(TYPE_SECTION, weight)).room(room);
                let width = field.width(window);
                let field = div().ml(u(-NAME_FIELD_PAD)).child(field);
                (field.into_any_element(), width)
            }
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
        .size_full()
        .into_any_element();
        let shape = if self.plain {
            let (fill, line) = match self.dim {
                true => (SECTION_ALONE_DIM_A, FRAME),
                false => (SECTION_ALONE_A, SECTION_ALONE_LINE),
            };
            let paint = move |b, (), window: &mut Window, _: &mut App| {
                let k = f32::from(window.rem_size()) / 16.;
                window.paint_quad(gpui::quad(
                    b,
                    px(SECTION_RADIUS * k),
                    color_a(fill),
                    shapes::hairline(px(SECTION_LINE_WIDTH * k)),
                    color(line),
                    Default::default(),
                ));
            };
            canvas(|_, _, _| {}, paint)
                .absolute()
                .size_full()
                .into_any_element()
        } else {
            shape
        };
        let fill = color(self.state.dot());
        let dot = if self.state == SectionState::Working {
            motion::pulse_live(motion::BREATH, move |b, t, window, _| {
                let fill = fill.opacity(1. - 0.65 * motion::breath(t));
                motion::paint_dot(window, b, b.size.width, fill);
            })
            .flex_none()
            .size(u(DOT))
            .into_any_element()
        } else {
            (div().flex_none().size(u(DOT)).rounded_full())
                .bg(fill)
                .into_any_element()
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
        let mut out = div().relative().w(u(w)).h(u(h)).child(shape);
        if let Some(on) = &self.on_down {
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
                .children((self.gutters.iter().enumerate()).map(|(i, g)| gutter(i, *g, on)));
        }
        out.child(head).into_any_element()
    }
}

/// Where a dragged tile or chat would land: fills its parent, which is the exact place and size.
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
