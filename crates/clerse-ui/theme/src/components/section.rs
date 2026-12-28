use gpui::{
    AnyElement, App, Bounds, ElementId, InteractiveElement, IntoElement, ParentElement, Pixels,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, canvas, div, px,
};

use super::name_field::{NAME_FIELD_PAD, text_width, typed_width};
use super::*;
use crate::icons::{Icon, icon};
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
    outside: Vec<Outside>,
}

#[derive(PartialEq)]
struct Shows {
    title: SharedString,
    state: SectionState,
    size: (f32, f32),
    agent: AgentLook,
    dim: bool,
    plain: bool,
    pinned: Option<bool>,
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
            agent: AgentLook::Claude,
            dim: false,
            plain: false,
            pinned: None,
        },
        id: None,
        field: None,
        outside: vec![],
    }
}

impl SectionFrame {
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub fn agent(mut self, agent: AgentLook) -> Self {
        self.shows.agent = agent;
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

    pub fn pinned(mut self, pinned: Option<bool>) -> Self {
        self.shows.pinned = pinned;
        self
    }

    pub fn title_field(mut self, field: NameField, room: f32) -> Self {
        self.field = Some((field, room));
        self
    }

    pub fn outside(mut self, outside: Vec<Outside>) -> Self {
        self.outside = outside;
        self
    }
}

pub(super) const TITLE_X: f32 = 20.;
const DOT: f32 = 8.;
const HEAD_GAP: f32 = 7.;
const NAME_X: f32 = TITLE_X + DOT + HEAD_GAP;
const PIN: f32 = 12.;
pub(super) const PIN_BOX: f32 = HEAD_GAP + PIN + HEAD_GAP;
const TAIL: f32 = 56.;
pub const SECTION_NAME_KEEP: f32 = 160.;

pub struct SectionHead {
    pub name: SectionName,
    pub dim: bool,
    pub has_pin: bool,
}

pub enum SectionName {
    Title(SharedString),
    Typed { text: SharedString, room: f32 },
}

impl SectionHead {
    pub(super) fn name_end(&self, section_w: f32, window: &Window, cx: &App) -> f32 {
        let name_w = match &self.name {
            SectionName::Title(title) => {
                fit_title(title, section_w, self.dim, self.has_pin, window, cx).1
            }
            SectionName::Typed { text, room } => {
                typed_width(text, TYPE_SECTION, title_weight(self.dim), *room, window)
            }
        };
        NAME_X + name_w
    }
}

fn title_weight(dim: bool) -> gpui::FontWeight {
    if dim { WEIGHT_MEDIUM } else { WEIGHT_SEMIBOLD }
}

fn title_ink(dim: bool) -> u32 {
    if dim { CLAY_INK } else { SECTION_TITLE }
}

#[derive(Debug, PartialEq)]
struct PinLook {
    glyph: Icon,
    ink: u32,
    lit: u32,
    tip: &'static str,
}

fn pin_look(pinned: bool, dim: bool) -> PinLook {
    match pinned {
        true => PinLook {
            glyph: Icon::PinFilled,
            ink: title_ink(dim),
            lit: title_ink(dim),
            tip: "Unpin",
        },
        false => PinLook {
            glyph: Icon::Pin,
            ink: TEXT_HINT,
            lit: TEXT_SECONDARY,
            tip: "Keep on the canvas",
        },
    }
}

fn pin(pinned: bool, name_end: f32, dim: bool) -> impl IntoElement {
    const NAME: &str = "section-pin";
    let look = pin_look(pinned, dim);
    let glyph = icon(look.glyph, u(PIN), color(look.ink))
        .group_hover(NAME, move |s| s.text_color(color(look.lit)))
        .debug_selector(move || format!("{NAME}-{}", if pinned { "on" } else { "off" }));
    div()
        .id(NAME)
        .group(NAME)
        .absolute()
        .left(u(name_end))
        .top(u(-SECTION_TAB))
        .w(u(PIN_BOX))
        .h(u(SECTION_TAB))
        .flex()
        .items_center()
        .justify_center()
        .tooltip(text_tip(look.tip))
        .child(glyph)
}

fn pin_room(has_pin: bool) -> f32 {
    if has_pin { HEAD_GAP + PIN } else { 0. }
}

fn tab_width(name_end: f32, has_pin: bool) -> f32 {
    name_end + pin_room(has_pin) + TAIL
}

fn fit_title(
    title: &SharedString,
    w: f32,
    dim: bool,
    has_pin: bool,
    window: &Window,
    cx: &App,
) -> (SharedString, f32) {
    let k = f32::from(window.rem_size()) / 16.;
    let font = gpui::Font {
        weight: title_weight(dim),
        ..gpui::font(ui_font())
    };
    let measure = |s: &SharedString| text_width(s, TYPE_SECTION, font.weight, window);
    let room = w - SECTION_RADIUS - tab_width(NAME_X, has_pin);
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
    let (cut, _) = (cx.text_system())
        .line_wrapper(font.clone(), px(TYPE_SECTION * k))
        .truncate_line(
            title.clone(),
            px(room * k),
            "…",
            &[run],
            gpui::TruncateFrom::End,
        );
    let w = measure(&cut);
    (cut, w)
}

fn bulges(outside: &[Outside]) -> Vec<shapes::Bulge> {
    outside.iter().map(Outside::bulge).collect()
}

impl RenderOnce for SectionFrame {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (shows, field, outside) = (self.shows, self.field, self.outside);
        let Some(id) = self.id else {
            return shows.draw(field, outside, window, cx);
        };
        let within = px(shows.size.0);
        let changing = field.is_some() || !outside.is_empty();
        let changing = changing.then(|| shows.draw(field, outside, window, cx));
        let section = gpui::kept(id, within, shows, |shows, w, cx| {
            shows.draw(None, vec![], w, cx)
        });
        match changing {
            Some(now) => section.instead(now).into_any_element(),
            None => section.into_any_element(),
        }
    }
}

impl Shows {
    fn draw(
        &self,
        field: Option<(NameField, f32)>,
        outside: Vec<Outside>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (w, h) = self.size;
        let has_pin = self.pinned.is_some();
        let (title, title_w) = match field {
            Some((field, room)) => {
                let field = (field.font(TYPE_SECTION, title_weight(self.dim))).room(room);
                let width = field.width(window);
                let field = div().ml(u(-NAME_FIELD_PAD)).child(field);
                (field.into_any_element(), width)
            }
            None => {
                let (title, width) = fit_title(&self.title, w, self.dim, has_pin, window, cx);
                (title.into_any_element(), width)
            }
        };
        let name_end = NAME_X + title_w;
        let tab_w = tab_width(name_end, has_pin);
        let own = self.agent.colours();
        let line = match (self.state, self.plain, self.dim) {
            (SectionState::Waiting, ..) => SECTION_LINE_WAITING,
            (_, false, false) => own.section_line,
            (_, false, true) => SECTION_LINE,
            (_, true, false) => own.alone_line,
            (_, true, true) => FRAME,
        };
        let fill = match (self.plain, self.dim) {
            (false, false) => own.section_a,
            (false, true) => SECTION_BOX_DIM_A,
            (true, false) => own.alone_a,
            (true, true) => SECTION_ALONE_DIM_A,
        };
        let shape = if self.plain {
            let paint = move |b: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
                let k = f32::from(window.rem_size()) / 16.;
                let (fill, line) = (color_a(fill), color(line));
                let width = shapes::hairline(px(SECTION_LINE_WIDTH * k));
                if outside.is_empty() {
                    let (b, none) = (b.dilate(width / 2.), Default::default());
                    let r = px(SECTION_RADIUS * k) + width / 2.;
                    window.paint_quad(gpui::quad(b, r, fill, width, line, none));
                    return;
                }
                let o = shapes::plain_outline(w, h).left_side_round(&bulges(&outside));
                shapes::paint_curves(window, b, &o, k, fill, Some((SECTION_LINE_WIDTH, line)));
            };
            canvas(|_, _, _| {}, paint)
                .absolute()
                .size_full()
                .into_any_element()
        } else {
            canvas(
                |_, _, _| {},
                move |b, _, window, _| {
                    let k = f32::from(window.rem_size()) / 16.;
                    let o = shapes::section_outline(w, h, tab_w.round())
                        .left_side_round(&bulges(&outside));
                    let line = (SECTION_LINE_WIDTH, color(line));
                    shapes::paint_curves(window, b, &o, k, color_a(fill), Some(line));
                },
            )
            .absolute()
            .size_full()
            .into_any_element()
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
        let head = text_w(TYPE_SECTION, title_ink(self.dim), title_weight(self.dim))
            .absolute()
            .left(u(TITLE_X))
            .top(u(-SECTION_TAB))
            .h(u(SECTION_TAB))
            .flex()
            .items_center()
            .gap(u(HEAD_GAP))
            .debug_selector(|| "section-title".into())
            .child(dot)
            .child(title);
        (div().relative().w(u(w)).h(u(h)))
            .child(shape)
            .child(head)
            .children(self.pinned.map(|on| pin(on, name_end, self.dim)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_is_quiet_and_lighter_under_the_pointer_and_full_in_the_titles_colour_when_pinned() {
        let look = |pinned, dim| {
            let look = pin_look(pinned, dim);
            (look.glyph, look.ink, look.lit)
        };
        for dim in [false, true] {
            assert_eq!(look(false, dim), (Icon::Pin, TEXT_HINT, TEXT_SECONDARY));
        }
        let full = |ink| (Icon::PinFilled, ink, ink);
        assert_eq!(look(true, false), full(SECTION_TITLE));
        assert_eq!(look(true, true), full(CLAY_INK));
    }

    #[test]
    fn a_tab_grows_by_the_room_its_pin_needs() {
        assert_eq!(tab_width(100., false), 100. + TAIL);
        assert_eq!(tab_width(100., true), 100. + HEAD_GAP + PIN + TAIL);
    }
}
