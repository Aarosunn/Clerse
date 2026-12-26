use gpui::{
    AnyElement, App, ElementId, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, Window, canvas, div, px,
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

#[derive(IntoElement)]
pub struct SectionFrame {
    shows: Shows,
    id: Option<ElementId>,
    field: Option<(NameField, f32)>,
}

#[derive(PartialEq)]
struct Shows {
    title: SharedString,
    folder: Option<SharedString>,
    state: SectionState,
    size: (f32, f32),
    dim: bool,
    plain: bool,
}

pub fn section_frame(
    title: impl Into<SharedString>,
    state: SectionState,
    size: (f32, f32),
) -> SectionFrame {
    SectionFrame {
        shows: Shows {
            title: title.into(),
            folder: None,
            state,
            size,
            dim: false,
            plain: false,
        },
        id: None,
        field: None,
    }
}

impl SectionFrame {
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn folder(mut self, name: Option<SharedString>) -> Self {
        self.shows.folder = name;
        self
    }

    pub fn dim(mut self, on: bool) -> Self {
        self.shows.dim = on;
        self
    }

    pub fn plain(mut self, on: bool) -> Self {
        self.shows.plain = on;
        self
    }

    pub fn title_field(mut self, field: NameField, room: f32) -> Self {
        self.field = Some((field, room));
        self
    }
}

pub(super) const TITLE_X: f32 = 20.;
pub(super) const DOT: f32 = 8.;
pub(super) const DOT_GAP: f32 = 7.;
const TAIL: f32 = 56.;
pub const SECTION_NAME_KEEP: f32 = 160.;

const FOLDER_NAME_MAX: f32 = 140.;

pub(super) fn folder_name(name: &SharedString, ink: u32) -> gpui::Div {
    text_w(TYPE_META, ink, gpui::FontWeight::NORMAL)
        .debug_selector(|| "chats-folder".into())
        .flex_none()
        .max_w(u(FOLDER_NAME_MAX))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(name.clone())
}

pub(super) fn fit_title(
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
        let folder_w = self.folder.as_ref().map_or(0., |name| {
            let full = text_width(name, TYPE_META, gpui::FontWeight::NORMAL, window);
            full.min(FOLDER_NAME_MAX) + DOT_GAP
        });
        let (title, title_w) = fit_title(&self.title, w - folder_w, self.dim, window, cx);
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
        let tab_w = TITLE_X + DOT + DOT_GAP + title_w + folder_w + TAIL;
        let line = if self.state == SectionState::Waiting {
            SECTION_LINE_WAITING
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
        let head = if self.dim {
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
        .child(title)
        .children(
            (self.folder.as_ref())
                .map(|name| folder_name(name, if self.dim { CLAY_INK } else { TEXT_HINT })),
        );
        (div().relative().w(u(w)).h(u(h)))
            .child(shape)
            .child(head)
            .into_any_element()
    }
}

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
