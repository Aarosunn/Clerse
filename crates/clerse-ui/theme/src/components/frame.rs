use super::*;
use crate::icons::{Icon, icon};
use crate::motion;
use crate::shapes::{self, Corner, Edge, Notch, Outline};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, Stateful, StatefulInteractiveElement, Styled, TextAlign, TruncateFrom, Window,
    canvas, div, point, px, size,
};
use std::rc::Rc;

#[derive(IntoElement)]
pub struct Frame {
    canvas_rect: (f32, f32, f32, f32),
    notches: Vec<FrameNotch>,
    canvas_children: Vec<AnyElement>,
    overlay: Vec<AnyElement>,
    grid: Option<FrameGrid>,
}

#[derive(Clone, Copy)]
struct FrameGrid {
    origin: (f32, f32),
    zoom: f32,
}

pub fn frame(canvas_rect: (f32, f32, f32, f32), notches: Vec<FrameNotch>) -> Frame {
    Frame {
        canvas_rect,
        notches,
        canvas_children: vec![],
        overlay: vec![],
        grid: None,
    }
}

impl Frame {
    pub fn on_canvas(mut self, e: impl IntoElement) -> Self {
        self.canvas_children.push(e.into_any_element());
        self
    }
    pub fn frame_grid(mut self, origin: (f32, f32), zoom: f32) -> Self {
        self.grid = Some(FrameGrid { origin, zoom });
        self
    }
    pub fn overlay(mut self, e: impl IntoElement) -> Self {
        self.overlay.push(e.into_any_element());
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FrameNotch {
    Edge {
        edge: Edge,
        start: f32,
        length: f32,
        depth: f32,
        corner: f32,
        fillet: f32,
    },
    Corner {
        corner: Corner,
        width: f32,
        height: f32,
        radius: f32,
        fillet: f32,
    },
}

fn scaled(n: &FrameNotch, k: f32) -> Notch {
    let s = |v: f32| px(v * k);
    match *n {
        FrameNotch::Edge {
            edge,
            start,
            length,
            depth,
            corner,
            fillet,
        } => Notch::Edge {
            edge,
            start: s(start),
            length: s(length),
            depth: s(depth),
            corner: s(corner),
            fillet: s(fillet),
        },
        FrameNotch::Corner {
            corner,
            width,
            height,
            radius,
            fillet,
        } => Notch::Corner {
            corner,
            width: s(width),
            height: s(height),
            radius: s(radius),
            fillet: s(fillet),
        },
    }
}

impl RenderOnce for Frame {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (x, y, w, h) = self.canvas_rect;
        let notches = self.notches;
        let notches2 = notches;
        let grid = self.grid;
        let surface = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let k = f32::from(window.rem_size()) / 16.;
                window.paint_quad(gpui::fill(bounds, color(CANVAS)));
                let b = Bounds::new(
                    bounds.origin + point(px(x * k), px(y * k)),
                    size(px(w * k), px(h * k)),
                );
                if let Some(FrameGrid {
                    origin: (ox, oy),
                    zoom,
                }) = grid
                {
                    shapes::paint_dot_grid(
                        window,
                        bounds,
                        bounds.origin + point(px(ox), px(oy)),
                        zoom,
                        color(CANVAS_DOT),
                    );
                    return;
                }
                shapes::paint_dot_grid(
                    window,
                    bounds,
                    b.origin + point(px(-0.25 * k), px(-6.25 * k)),
                    k,
                    color(CANVAS_DOT),
                );
            },
        );
        let clay = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let k = f32::from(window.rem_size()) / 16.;
                let rect = Bounds::new(
                    bounds.origin + point(px(x * k), px(y * k)),
                    size(px(w * k), px(h * k)),
                );
                let ns: Vec<Notch> = notches2.iter().map(|n| scaled(n, k)).collect();
                let outline: Option<Outline> =
                    shapes::canvas_outline(rect, px(FRAME_RADIUS * k), &ns);
                if let Some(o) = outline {
                    shapes::paint_frame(window, bounds, &o, color_a(FRAME_A));
                }
            },
        );
        let _ = notches;
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(surface.absolute().size_full())
            .child(div().absolute().size_full().children(self.canvas_children))
            .child(clay.absolute().size_full())
            .child(div().absolute().size_full().children(self.overlay))
    }
}

pub fn top_popout(start: f32, length: f32, depth: f32) -> FrameNotch {
    FrameNotch::Edge {
        edge: Edge::Top,
        start,
        length,
        depth,
        corner: 16.,
        fillet: 16.,
    }
}

pub fn bottom_popout(start: f32, length: f32, depth: f32) -> FrameNotch {
    FrameNotch::Edge {
        edge: Edge::Bottom,
        start,
        length,
        depth,
        corner: 16.,
        fillet: 16.,
    }
}

pub fn corner_popout(width: f32, height: f32) -> FrameNotch {
    FrameNotch::Corner {
        corner: Corner::BottomRight,
        width,
        height,
        radius: 20.,
        fillet: 20.,
    }
}

pub fn corner_tab_popout(width: f32, height: f32) -> FrameNotch {
    FrameNotch::Corner {
        corner: Corner::BottomRight,
        width,
        height,
        radius: 16.,
        fillet: 16.,
    }
}

pub fn popout(rect: (f32, f32, f32, f32)) -> Div {
    div()
        .absolute()
        .left(u(rect.0))
        .top(u(rect.1))
        .w(u(rect.2))
        .h(u(rect.3))
        .flex()
        .items_center()
        .justify_center()
}

pub fn crumb(workspace: &str, thread: &str, branch: &str) -> Crumb {
    Crumb {
        workspace: workspace.to_string().into(),
        thread: thread.to_string().into(),
        branch: branch.to_string().into(),
        max_w: CRUMB_MAX_W,
        on_workspace: None,
        on_thread: None,
        open: false,
        field: None,
        title_opacity: 1.,
    }
}

pub type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

const CRUMB_MAX_W: f32 = 500.;
const CRUMB_GAP: f32 = 11.5;
const CRUMB_PAD: f32 = 28.;
const CRUMB_MONO: f32 = 13.3;

#[derive(IntoElement)]
pub struct Crumb {
    workspace: gpui::SharedString,
    thread: gpui::SharedString,
    branch: gpui::SharedString,
    max_w: f32,
    on_workspace: Option<Handler>,
    on_thread: Option<ThreadHandler>,
    open: bool,
    field: Option<NameField>,
    title_opacity: f32,
}

pub type ThreadHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

impl Crumb {
    pub fn max_w(mut self, w: f32) -> Self {
        self.max_w = w;
        self
    }
    pub fn on_workspace(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_workspace = Some(Rc::new(f));
        self
    }
    pub fn switcher_open(mut self, on: bool) -> Self {
        self.open = on;
        self
    }
    pub fn title_field(mut self, field: Option<NameField>) -> Self {
        self.field = field;
        self
    }
    pub fn title_opacity(mut self, o: f32) -> Self {
        self.title_opacity = o;
        self
    }
    pub fn on_thread(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_thread = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Crumb {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let k = f32::from(window.rem_size()) / 16.;
        let font = |family: gpui::SharedString, weight| gpui::Font {
            weight,
            ..gpui::font(family)
        };
        let run = |s: &str, f: &gpui::Font| gpui::TextRun {
            len: s.len(),
            font: f.clone(),
            color: color(TEXT),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let width = |s: &gpui::SharedString, f: gpui::Font, size: f32| {
            let line =
                window
                    .text_system()
                    .shape_line(s.clone(), px(size * k), &[run(s, &f)], None);
            f32::from(line.width) / k
        };
        let regular = font(ui_font(), gpui::FontWeight::NORMAL);
        let medium = font(ui_font(), WEIGHT_MEDIUM);
        let fixed = 2. * width(&"/".into(), regular.clone(), TYPE_CRUMB)
            + width(
                &self.branch,
                font(mono_font(), gpui::FontWeight::NORMAL),
                CRUMB_MONO,
            )
            .min(CRUMB_BRANCH_MAX_W)
            + 4. * CRUMB_GAP
            + 2. * CRUMB_PAD;
        let caret = if self.on_thread.is_some() {
            CRUMB_CARET_BOX + CRUMB_GAP - CRUMB_CARET_PULL
        } else {
            0.
        };
        let names = (self.max_w - fixed - caret).max(0.);
        let workspace_w = width(&self.workspace, regular.clone(), TYPE_CRUMB);
        let thread_w = width(&self.thread, medium.clone(), TYPE_CRUMB);
        let thread_least = match self.field {
            Some(_) => names / 2.,
            None => thread_w.min(names / 2.),
        };
        let workspace_room = names - thread_least;
        let room = (names - workspace_w).max(thread_least);
        let cut = |s: gpui::SharedString, f: gpui::Font, w: f32, room: f32| {
            if w <= room {
                return s;
            }
            let runs = [run(&s, &f)];
            cx.text_system()
                .line_wrapper(f, px(TYPE_CRUMB * k))
                .truncate_line(s, px(room * k), "…", &runs, TruncateFrom::End)
                .0
        };
        let workspace = cut(self.workspace, regular, workspace_w, workspace_room);
        let thread = cut(self.thread, medium, thread_w, room);
        let turn = motion::glide(
            "crumb-caret-turn",
            if self.open { 0.5 } else { 0. },
            motion::CARET_TURN,
            window,
            cx,
        );
        let open = self.open;
        let sep = || text(TYPE_CRUMB, TEXT_FAINT).child("/");
        let ws = text(TYPE_CRUMB, TEXT_HINT).child(workspace);
        let ws = match self.on_workspace {
            Some(f) => ws
                .id("crumb-workspace")
                .debug_selector(|| "crumb-workspace".into())
                .cursor_pointer()
                .hover(|s| s.text_color(color(TEXT_SECONDARY)))
                .on_click(move |_, w, cx| f(w, cx))
                .into_any_element(),
            None => ws.into_any_element(),
        };
        let has_thread = !thread.is_empty();
        let has_branch = !self.branch.is_empty();
        div()
            .flex()
            .items_center()
            .gap(u(CRUMB_GAP))
            .px(u(CRUMB_PAD))
            .child(ws)
            .when(has_thread, |el| {
                el.child(sep()).child(match self.on_thread {
                    Some(f) => div()
                        .id("crumb-thread")
                        .debug_selector(|| "crumb-thread".into())
                        .flex()
                        .items_center()
                        .gap(u(CRUMB_GAP - CRUMB_CARET_PULL))
                        .cursor_pointer()
                        .group("crumb-thread")
                        .child(match self.field {
                            Some(f) => {
                                (f.font(TYPE_CRUMB, WEIGHT_MEDIUM).room(room)).into_any_element()
                            }
                            None => text_w(TYPE_CRUMB, TEXT, WEIGHT_MEDIUM)
                                .group_hover("crumb-thread", |s| {
                                    s.text_color(color(CRUMB_TITLE_HOVER))
                                })
                                .id("crumb-title")
                                .opacity(self.title_opacity)
                                .debug_selector(|| "crumb-title".into())
                                .tooltip(text_tip(CRUMB_TITLE_TIP))
                                .child(thread)
                                .into_any_element(),
                        })
                        .child(caret_button(turn, open))
                        .on_click(move |e, w, cx| f(e.click_count(), w, cx))
                        .into_any_element(),
                    None => text_w(TYPE_CRUMB, TEXT, WEIGHT_MEDIUM)
                        .opacity(self.title_opacity)
                        .child(thread)
                        .into_any_element(),
                })
            })
            .when(has_branch, |el| {
                let tone = if self.branch.as_ref() == "main" {
                    TEXT_SECONDARY
                } else {
                    CRUMB_BRANCH
                };
                el.child(sep()).child(
                    mono(CRUMB_MONO, tone)
                        .max_w(u(CRUMB_BRANCH_MAX_W))
                        .truncate()
                        .child(self.branch),
                )
            })
    }
}

fn caret_button(turn: f32, open: bool) -> Div {
    let glyph = icon(
        Icon::ChevronDown,
        u(CRUMB_CARET),
        color(if open { CRUMB_CARET_LIT } else { TEXT_HINT }),
    )
    .with_transformation(gpui::Transformation::rotate(gpui::percentage(turn)))
    .group_hover("crumb-thread", |s| s.text_color(color(CRUMB_CARET_LIT)));
    div()
        .size(u(CRUMB_CARET_BOX))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(CRUMB_CARET_RADIUS))
        .when(open, |d| d.bg(color(CRUMB_CARET_BG)))
        .group_hover("crumb-thread", |s| s.bg(color(CRUMB_CARET_BG)))
        .child(glyph)
}

pub const CRUMB_TITLE_TIP: &str = "Click to switch chat, double-click to rename";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarAction {
    ZoomOut,
    ZoomIn,
    ZoomReset,
    Focus,
}

impl BarAction {
    pub const fn tip(self, focus_stage: bool) -> &'static str {
        match self {
            BarAction::ZoomOut => "Zoom out",
            BarAction::ZoomIn => "Zoom in",
            BarAction::ZoomReset => "Back to 100%",
            BarAction::Focus if focus_stage => "Leave the focus stage",
            BarAction::Focus => "Focus: only this chat",
        }
    }
}

const BAR_GROUP: &str = "clerse-bar";

fn bar_icon(i: Icon, size: f32, c: u32) -> gpui::Svg {
    icon(i, u(size), color(c)).group_hover(BAR_GROUP, |s| s.text_color(color(TEXT)))
}

type BarHandler = Rc<dyn Fn(BarAction, &mut Window, &mut App)>;

fn bar_button(a: BarAction, focus_stage: bool, on: &Option<BarHandler>, body: Div) -> AnyElement {
    match on {
        Some(h) => {
            let h = h.clone();
            body.id(gpui::ElementId::Name(format!("bar-{a:?}").into()))
                .debug_selector(move || format!("bar-{a:?}"))
                .group(BAR_GROUP)
                .cursor_pointer()
                .tooltip(text_tip(a.tip(focus_stage)))
                .on_click(move |_: &ClickEvent, w, cx| h(a, w, cx))
                .into_any_element()
        }
        None => body.into_any_element(),
    }
}

pub type Percent = Rc<std::cell::Cell<u32>>;

fn percent_label(percent: &Percent, c: u32) -> gpui::Live {
    let percent = percent.clone();
    gpui::live(move |b, window, cx| {
        let k = f32::from(window.rem_size()) / 16.;
        let label = gpui::SharedString::from(format!("{}%", percent.get()));
        let run = gpui::TextRun {
            len: label.len(),
            font: gpui::font(mono_font()),
            color: color(c),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = (window.text_system()).shape_line(label, px(TYPE_LABEL * k), &[run], None);
        let device = window.scale_factor();
        let left = f32::from(b.left() + (b.size.width - line.width.ceil()) / 2.);
        let at = point(px((left * device).round() / device), b.top());
        line.paint(at, b.size.height, TextAlign::Left, None, window, cx)
            .ok();
    })
    .size_full()
}

#[derive(IntoElement)]
pub struct BottomBar {
    percent: Percent,
    focus: bool,
    on_action: Option<BarHandler>,
}

pub fn bottom_bar(percent: Percent) -> BottomBar {
    BottomBar {
        percent,
        focus: false,
        on_action: None,
    }
}

impl BottomBar {
    pub fn focus(mut self, on: bool) -> Self {
        self.focus = on;
        self
    }
    pub fn on_action(mut self, f: impl Fn(BarAction, &mut Window, &mut App) + 'static) -> Self {
        self.on_action = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for BottomBar {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let on = self.on_action;
        let zoom = div()
            .flex()
            .items_center()
            .gap(u(24.))
            .child(bar_button(
                BarAction::ZoomOut,
                self.focus,
                &on,
                div().child(bar_icon(Icon::Minus, 15., TEXT_SECONDARY)),
            ))
            .child(bar_button(
                BarAction::ZoomReset,
                self.focus,
                &on,
                mono(TYPE_LABEL, TEXT)
                    .w(u(38.))
                    .relative()
                    .child(div().invisible().child("%"))
                    .child(
                        (div().absolute().inset_0())
                            .group_hover(BAR_GROUP, gpui::Styled::invisible)
                            .child(percent_label(&self.percent, TEXT)),
                    )
                    .child(
                        (div().absolute().inset_0().invisible())
                            .group_hover(BAR_GROUP, gpui::Styled::visible)
                            .child(percent_label(&self.percent, TEXT_SECONDARY)),
                    ),
            ))
            .child(bar_button(
                BarAction::ZoomIn,
                self.focus,
                &on,
                div().child(bar_icon(Icon::Plus, 15., TEXT_SECONDARY)),
            ));
        let focus = div()
            .h(u(34.))
            .px(u(10.))
            .flex()
            .items_center()
            .gap(u(9.))
            .rounded(u(9.));
        let focus = if self.focus {
            focus
                .bg(color(FOCUS_PILL))
                .hover(|s| s.bg(color(FOCUS_PILL_HOVER)))
                .child(icon(Icon::Focus, u(14.), color(TEXT)))
                .child(text(TYPE_BODY, TEXT).child("Focus"))
        } else {
            focus
                .child(bar_icon(Icon::Focus, 14., TEXT_SECONDARY))
                .child(
                    text(TYPE_BODY, TEXT_SECONDARY)
                        .group_hover(BAR_GROUP, |s| s.text_color(color(TEXT)))
                        .child("Focus"),
                )
        };
        div()
            .flex()
            .items_center()
            .child(bar_button(BarAction::Focus, self.focus, &on, focus))
            .child(
                div()
                    .ml(u(25.))
                    .mr(u(30.))
                    .w(px(1.))
                    .h(u(18.))
                    .bg(color(FRAME_DIVIDER)),
            )
            .child(zoom)
    }
}

pub fn see_all_button(on: bool, f: Handler) -> Stateful<Div> {
    text(TYPE_LABEL, if on { TEXT } else { TEXT_SECONDARY })
        .id("see-all")
        .debug_selector(|| "see-all".into())
        .flex_1()
        .mx(u(10.))
        .h(u(SEE_ALL_H))
        .rounded(u(8.))
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .map(|b| match on {
            true => b.bg(color(RAIL_SELECTED)),
            false => b.hover(|s| s.bg(color(RAIL_GROUP))),
        })
        .when(on, |b| {
            b.child(div().debug_selector(|| "see-all-on".into()).absolute())
        })
        .on_click(move |_, w, cx| f(w, cx))
        .child("See all")
}

pub const SEE_ALL_H: f32 = 26.;

pub fn minimap_header_on(
    folded: bool,
    see_all: Option<Stateful<Div>>,
    on_toggle: Option<Handler>,
) -> Stateful<Div> {
    let label = text(TYPE_LABEL, TEXT_HINT).child("Map");
    if folded {
        let row = div()
            .id("minimap-header")
            .flex()
            .items_center()
            .justify_center();
        let Some(f) = on_toggle else {
            return row.child(label);
        };
        return row
            .debug_selector(|| "minimap-open".into())
            .group(BAR_GROUP)
            .cursor_pointer()
            .on_click(move |_, w, cx| f(w, cx))
            .child(label.group_hover(BAR_GROUP, |s| s.text_color(color(TEXT))));
    }
    let button = div().flex().items_center().child(
        icon(Icon::Minus, u(14.), color(TEXT_SECONDARY))
            .group_hover(BAR_GROUP, |s| s.text_color(color(TEXT))),
    );
    let row = div()
        .id("minimap-header")
        .flex()
        .items_center()
        .justify_between();
    let Some(f) = on_toggle else {
        return row.child(label).children(see_all).child(button);
    };
    row.child(label).children(see_all).child(
        button
            .id("minimap-hide")
            .debug_selector(|| "minimap-hide".into())
            .group(BAR_GROUP)
            .cursor_pointer()
            .tooltip(text_tip("Hide the map"))
            .on_click(move |_, w, cx| f(w, cx)),
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileState {
    InView,
    Active,
    Behind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MapMark {
    Tile((f32, f32, f32, f32), TileState),
    Lines { x: f32, w: f32, ys: Vec<f32> },
}

type MapRect = (f32, f32, f32, f32);

fn on_map(r: MapRect, bounds: Bounds<gpui::Pixels>, window: &Window) -> Bounds<gpui::Pixels> {
    let (k, device) = (f32::from(window.rem_size()) / 16., window.scale_factor());
    let snap = |v: gpui::Pixels| px((f32::from(v) * device).round() / device);
    let corner = bounds.origin + point(px(r.0 * k), px(r.1 * k));
    let end = corner + point(px(r.2 * k), px(r.3 * k));
    Bounds::from_corners(corner.map(snap), end.map(snap))
}

fn map_corners(
    b: Bounds<gpui::Pixels>,
    radius: f32,
    window: &Window,
) -> gpui::Corners<gpui::Pixels> {
    gpui::Corners::all(u(radius).to_pixels(window.rem_size())).clamp_radii_for_quad_size(b.size)
}

pub fn minimap_marks(marks: Vec<MapMark>) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            for mark in &marks {
                match mark {
                    MapMark::Tile(rect, state) => {
                        let fill = match state {
                            TileState::InView => color(MINIMAP_TILE_IN_VIEW),
                            TileState::Active => color(MINIMAP_TILE_ACTIVE),
                            TileState::Behind => color(RAIL_GROUP).opacity(BEHIND_NUMBERS),
                        };
                        let b = on_map(*rect, bounds, window);
                        let corners = map_corners(b, 2., window);
                        window.paint_quad(gpui::fill(b, fill).corner_radii(corners));
                    }
                    MapMark::Lines { x, w, ys } => {
                        for y in ys {
                            let mut b = on_map((*x, *y, *w, 0.), bounds, window);
                            b.size.height = px(1.);
                            window.paint_quad(gpui::fill(b, color(MINIMAP_TILE_IN_VIEW)));
                        }
                    }
                }
            }
        },
    )
    .absolute()
    .size_full()
}

pub fn minimap_view(view: MapRect) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let b = on_map(view, bounds, window);
            let line = color(MINIMAP_VIEWPORT);
            let outline = gpui::outline(b, line, Default::default()).background(line.opacity(0.));
            window.paint_quad(outline.corner_radii(map_corners(b, 4., window)));
        },
    )
    .absolute()
    .size_full()
}

const BEHIND_NUMBERS: f32 = 0.6;
const MAP_NUMBER_LEAST: f32 = 14.;

pub fn map_number(chat: &RailChat, (x, y, w, h): MapRect) -> Stateful<Div> {
    let &RailChat { number, here, .. } = chat;
    let (ink, fill) = if here {
        (TEXT, RAIL_SELECTED)
    } else {
        (TEXT_SECONDARY, RAIL_GROUP)
    };
    let (wide, high) = (w.max(MAP_NUMBER_LEAST), h.max(MAP_NUMBER_LEAST));
    text_w(TYPE_TAB_META, ink, WEIGHT_MEDIUM)
        .id(("map-chat", chat.id as usize))
        .debug_selector(move || format!("map-chat-{number}"))
        .absolute()
        .left(u(x - (wide - w) / 2.))
        .top(u(y - (high - h) / 2.))
        .w(u(wide))
        .h(u(high))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(4.))
        .bg(color(fill))
        .cursor_pointer()
        .hover(|s| s.text_color(color(TEXT)))
        .when(here, |d| {
            let here = move || format!("map-chat-{number}-here");
            d.child(div().debug_selector(here).absolute())
        })
        .child(gpui::SharedString::from(number.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_bar_controls_carry_the_pages_titles() {
        assert_eq!(BarAction::ZoomOut.tip(false), "Zoom out");
        assert_eq!(BarAction::ZoomReset.tip(false), "Back to 100%");
        assert_eq!(BarAction::ZoomIn.tip(false), "Zoom in");
        assert_eq!(BarAction::Focus.tip(false), "Focus: only this chat");
        assert_eq!(BarAction::Focus.tip(true), "Leave the focus stage");
    }
}
