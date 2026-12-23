use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use crate::shapes::{self, TabGeom, TabStyle};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, ElementId, InteractiveElement, IntoElement,
    MouseDownEvent, ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, Window, canvas, div, px,
};
use std::rc::Rc;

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

/// A folder tab: a box as wide as its content with the tab shape painted behind it. `selected`: the
/// solid accent tab, the only one on screen.
#[derive(IntoElement)]
pub struct FolderTab {
    height: f32,
    selected: bool,
    plain: bool,
    two_sided: bool,
    waiting: bool,
    viewer: bool,
    picked: bool,
    tile: bool,
    window: bool,
    clay: bool,
    card: bool,
    own: bool,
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
        waiting: false,
        viewer: false,
        picked: false,
        tile: false,
        window: false,
        clay: false,
        card: false,
        own: false,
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
    pub fn two_sided(mut self) -> Self {
        self.two_sided = true;
        self
    }
    pub fn waiting(mut self, on: bool) -> Self {
        self.waiting = on;
        self
    }
    /// A viewer's tab.
    pub fn viewer(mut self, on: bool) -> Self {
        self.viewer = on;
        self
    }
    pub fn picked(mut self, on: bool) -> Self {
        self.picked = on;
        self
    }
    /// The tab of a window tiled in a section: as wide as its parent.
    pub fn tile(mut self, on: bool) -> Self {
        self.tile = on;
        self
    }
    /// The high tab of a chat or branch that is no tile.
    pub fn window(mut self, on: bool) -> Self {
        self.window = on;
        self
    }
    /// The tab of a window of a chat that is not the selected one.
    pub fn clay(mut self, on: bool) -> Self {
        self.clay = on;
        self
    }
    pub fn card(mut self, on: bool) -> Self {
        self.card = on;
        self
    }
    /// A card of the selected window.
    pub fn own(mut self, on: bool) -> Self {
        self.own = on;
        self
    }
    pub fn pad_left(mut self, p: f32) -> Self {
        self.pad_left = p;
        self
    }
    /// Includes the slant.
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
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let (picked, clay, card, own) = (self.picked, self.clay, self.card, self.own);
        let tile = self.tile || card;
        let high = self.window;
        let (selected, plain, two_sided, waiting, viewer, h) = (
            self.selected,
            self.plain,
            self.two_sided,
            self.waiting,
            self.viewer,
            self.height,
        );
        let slant = TabGeom::for_height(px(h)).slant_width(px(h));
        let paint = move |bounds: Bounds<Pixels>, wait: gpui::Hsla, window: &mut Window| {
            let k = k(window);
            let mut style = tab_style(selected, k);
            if plain {
                style = TabStyle {
                    fill: color(PILL),
                    shade: None,
                    outline: None,
                    outline_width: px(1.),
                };
            }
            if card {
                let (w, h) = (bounds.size.width / px(k), bounds.size.height / px(k));
                let o = shapes::card_tab_outline(w, h);
                let fill = color(if own {
                    VIEW_CARD_OWN_TAB
                } else {
                    VIEW_CARD_TAB
                });
                shapes::paint_curves(window, bounds, &o, k, fill, None);
                return;
            }
            let mut g = TabGeom::for_height(bounds.size.height);
            g.cover = px((WINDOW_BORDER * k).max(1.));
            g.two_sided = two_sided;
            if viewer {
                style.fill = color(if picked { VIEW_TAB_PICKED } else { VIEW_TAB });
                style.outline = None;
            }
            if clay {
                style.fill = color(FRAME);
                style.outline = None;
            }
            if waiting {
                style.outline = Some(wait);
            }
            if tile {
                let (w, h) = (bounds.size.width / px(k), bounds.size.height / px(k));
                let o = shapes::tile_tab_outline(w, h, WINDOW_BORDER);
                let line = style.outline.map(|c| (1., c));
                shapes::paint_curves(window, bounds, &o, k, style.fill, line);
                return;
            }
            style.shade = (!plain).then_some(k);
            if high {
                let (w, h) = (bounds.size.width / px(k), bounds.size.height / px(k));
                let o = shapes::window_tab_outline(w, h, WINDOW_BORDER);
                let fill = style.background(bounds.size.height, px(WINDOW_BORDER * k));
                let line = style.outline.map(|c| (1., c));
                shapes::paint_curves(window, bounds, &o, k, fill, line);
                return;
            }
            shapes::paint_tab(window, bounds, &g, &style);
        };
        let shape = if waiting {
            let rem = window.rem_size();
            let pulsing = motion::pulse_live(motion::WAIT_PULSE, move |b, t, window, _| {
                window.with_rem_size(Some(rem), |window| paint(b, wait_border(t), window))
            });
            pulsing.absolute().size_full().into_any_element()
        } else {
            let still =
                move |b, (), window: &mut Window, _: &mut App| paint(b, color(WAITING), window);
            let still = canvas(|_, _, _| {}, still);
            still.absolute().size_full().into_any_element()
        };
        div()
            .relative()
            .h(u(h))
            .flex_none()
            .when(tile, |d| d.w_full())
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

/// Only the border is painted for each step of the pulse. Give the frame its border and corners
/// first.
pub(super) fn waiting_frame(mut frame: Div) -> AnyElement {
    let style = frame.style();
    let (widths, radii) = (&style.border_widths, &style.corner_radii);
    let zero = || gpui::AbsoluteLength::Pixels(px(0.));
    let border = WaitingBorder {
        widths: [widths.top, widths.right, widths.bottom, widths.left]
            .map(|w| w.unwrap_or_else(zero)),
        radii: [
            radii.top_left,
            radii.top_right,
            radii.bottom_right,
            radii.bottom_left,
        ]
        .map(|r| r.unwrap_or_else(zero)),
    };
    (frame.border_color(gpui::transparent_black()))
        .child(border)
        .into_any_element()
}

#[derive(IntoElement)]
struct WaitingBorder {
    widths: [gpui::AbsoluteLength; 4],
    radii: [gpui::AbsoluteLength; 4],
}

impl RenderOnce for WaitingBorder {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let rem = window.rem_size();
        let [top, right, bottom, left] = self.widths.map(|w| w.to_pixels(rem));
        let [top_left, top_right, bottom_right, bottom_left] = self.radii.map(|r| r.to_pixels(rem));
        let widths = gpui::Edges {
            top,
            right,
            bottom,
            left,
        };
        let radii = gpui::Corners {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        };
        motion::pulse_live(motion::WAIT_PULSE, move |b, t, window, _| {
            let clear = gpui::transparent_black();
            let line = gpui::quad(b, radii, clear, widths, wait_border(t), Default::default());
            window.paint_quad(line.corner_radii(radii.clamp_radii_for_quad_size(b.size)));
        })
        .absolute()
        .top(-top)
        .right(-right)
        .bottom(-bottom)
        .left(-left)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabLead {
    Dot(DotState),
    Icon(Icon),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pill {
    Live,
    Waiting,
    Failed,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PillSize {
    Tab,
    TabSmall,
    Row,
    RowCursor,
}

pub(super) fn status_pill(pill: Pill, word: &str, size: PillSize) -> Div {
    let big = size == PillSize::Tab;
    let row = matches!(size, PillSize::Row | PillSize::RowCursor);
    let on_cursor = size == PillSize::RowCursor;
    let (fill, fg, mark) = match pill {
        Pill::Live if row => (color_a(PILL_DARK_A), CREAM, CREAM),
        Pill::Live => (color_a(PILL_DARK_A), PILL_LIVE_TEXT, PILL_LIVE_TEXT),
        Pill::Waiting if size == PillSize::RowCursor => {
            (color(PILL_ROW_WAITING_CURSOR), CREAM, CREAM)
        }
        Pill::Waiting if size == PillSize::Row => (color(BRICK), CREAM, CREAM),
        Pill::Waiting => (color(BRICK), CREAM, CREAM),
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
    let slot = div()
        .relative()
        .flex_none()
        .size(u(d))
        .flex()
        .items_center()
        .justify_center();
    let dot = div().flex_none().size(u(d)).bg(color(mark));
    let mark: AnyElement = match pill {
        Pill::Live => (slot.child(
            motion::pulse_live(motion::BREATH, move |bounds, t, window, _| {
                let b = motion::breath(t);
                let fill = color(mark).opacity(1. - 0.65 * b);
                motion::paint_dot(window, bounds, bounds.size.width * (1. - 0.3 * b), fill);
            })
            .size_full(),
        ))
        .into_any_element(),
        Pill::Waiting if on_cursor => slot.child(dot.rounded_full()).into_any_element(),
        Pill::Waiting => (slot.child(
            motion::pulse_live(motion::PING, move |bounds, t, window, _| {
                let p = (t / 0.7).min(1.);
                let k = bounds.size.width / (d + 10.);
                let ring = color_a(PILL_WAITING_RING_A);
                let faded = ring.opacity(1. - p);
                motion::paint_dot(window, bounds, k * (d + 10. * p), faded);
                motion::paint_dot(window, bounds, k * d, color(mark));
            })
            .absolute()
            .inset(u(-5.)),
        ))
        .into_any_element(),
        Pill::Failed => slot.child(dot.rounded_full()).into_any_element(),
        Pill::Stopped => slot.child(dot.rounded(u(1.5))).into_any_element(),
    };
    div()
        .flex_none()
        .h(u(h))
        .pl(u(if big { 9. } else { 7. }))
        .pr(u(if big {
            10.
        } else if row {
            7.
        } else {
            8.
        }))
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

pub(super) fn tab_label(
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

pub(super) fn tab_time(selected: bool, time: &str) -> Div {
    let (size, c) = if selected {
        (TYPE_TAB_PILL, TAB_TIME_ON_ACCENT)
    } else {
        (TYPE_TAB_PILL_SMALL, TEXT_HINT)
    };
    mono(size, c)
        .flex_none()
        .when(selected, |d| {
            d.px(u(8.))
                .py(u(3.))
                .rounded(u(6.))
                .bg(color_a(PILL_DARK_A))
        })
        .child(SharedString::from(time.to_string()))
}

pub(super) fn tab_label_at(
    selected: bool,
    tsize: f32,
    lead: TabLead,
    title: &str,
    meta: Option<&str>,
    pill: Option<Pill>,
) -> Vec<AnyElement> {
    let t = title_text(tsize, title).into_any_element();
    tab_label_with(selected, lead, (title, t), meta, pill, false)
}

pub(super) fn title_text(tsize: f32, title: &str) -> Div {
    text_w(tsize, TEXT, WEIGHT_SEMIBOLD)
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .child(SharedString::from(title.to_string()))
}

pub(super) fn tab_label_with(
    selected: bool,
    lead: TabLead,
    (key, title): (&str, AnyElement),
    meta: Option<&str>,
    pill: Option<Pill>,
    clay: bool,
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
    if let Some(m) = meta {
        let word = match pill {
            Some(p) if selected => status_pill(p, m, PillSize::Tab),
            Some(p) => status_pill(p, m, PillSize::TabSmall),
            None => plain_meta(m, selected, clay, hover),
        };
        let key = ElementId::Name(format!("pill-swap-{key}").into());
        v.push(swap(key, swaps_on(pill, m), motion::PILL_SWAP, word).into_any_element());
    }
    v
}

/// What a tab's word plays its swap for: each word of a pill, and a pill that comes or goes. Not
/// the age of a finished answer: each minute would draw every branch again.
fn swaps_on(pill: Option<Pill>, meta: &str) -> String {
    pill.map_or_else(String::new, |p| format!("{p:?} {meta}"))
}

fn plain_meta(meta: &str, selected: bool, clay: bool, hover: u32) -> Div {
    let (size, ink) = match (selected, clay) {
        (true, true) => (TYPE_META, CLAY_INK),
        (false, true) => (TYPE_TAB_META, CLAY_INK),
        (true, false) => (TYPE_META, TAB_META_ON_ACCENT),
        (false, false) => (TYPE_TAB_META, TEXT_HINT),
    };
    let mut d = text(size, ink)
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .group_hover(TAB_GROUP, move |s| s.text_color(color(hover)))
        .child(SharedString::from(meta.to_string()));
    d.style().flex_shrink = Some(META_SHRINK);
    d
}

pub(super) const META_SHRINK: f32 = 1000.;

/// Never reaches into the last `keep` px (the window controls). `fill`: the tab takes the whole
/// room up to them.
pub(super) fn tab_slot(tab: AnyElement, keep: f32, fill: bool) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right(u(keep))
        .flex()
        .child(div().min_w_0().when(fill, |d| d.flex_1()).child(tab))
}

pub type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub(super) type DownHandler = Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

pub const TAB_GROUP: &str = "clerse-tab";

/// `drags`: the head it sits in moves the window, and its grab cursor shows over the tab too.
pub(super) fn clickable_tab(
    tab: Div,
    id: &Option<ElementId>,
    on: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    drags: bool,
) -> AnyElement {
    match (id, on) {
        (Some(_), Some(h)) => tab
            .id("win-tab")
            .group(TAB_GROUP)
            .when(!drags, |t| t.cursor_pointer())
            .on_click(h)
            .into_any_element(),
        _ => tab.into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tabs_word_swaps_when_a_pill_comes_changes_or_goes_and_not_as_an_answer_ages() {
        let live = Some(Pill::Live);
        let words = [
            swaps_on(None, "2m ago"),
            swaps_on(live, "thinking"),
            swaps_on(live, "writing"),
            swaps_on(None, "just now"),
        ];
        assert!(words.windows(2).all(|w| w[0] != w[1]), "{words:?}");
        assert_eq!(words[0], swaps_on(None, "3m ago"));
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
