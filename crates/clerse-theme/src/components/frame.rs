//! The clay frame, its popouts, and the rail.

use super::*;
use crate::icons::{Icon, WORDMARK_PATH, icon};
use crate::mark::mark;
use crate::shapes::{self, Corner, Edge, Notch, Outline};
use gpui::{
    AnyElement, App, Bounds, ClickEvent, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, StatefulInteractiveElement, Styled, Window, anchored, canvas, deferred, div, point,
    px, size, svg,
};
use std::rc::Rc;

/// The workbench frame: canvas surface with dot grid, the clay frame painted over it with
/// notches for popouts, and children in two layers. Chrome does not zoom, so geometry is in
/// design px scaled by the current rem size / 16.
///
/// Layers, bottom to top: surface + dots, `canvas` children, the clay frame, `overlay` children
/// (rail, popout content). Children position themselves with `absolute()`.
#[derive(IntoElement)]
pub struct Frame {
    canvas_rect: (f32, f32, f32, f32),
    notches: Vec<FrameNotch>,
    canvas_children: Vec<AnyElement>,
    overlay: Vec<AnyElement>,
    dots: bool,
}

/// New frame around `canvas_rect` (x, y, w, h in design px) cut by `notches` (design px).
pub fn frame(canvas_rect: (f32, f32, f32, f32), notches: Vec<FrameNotch>) -> Frame {
    Frame {
        canvas_rect,
        notches,
        canvas_children: vec![],
        overlay: vec![],
        dots: true,
    }
}

impl Frame {
    pub fn on_canvas(mut self, e: impl IntoElement) -> Self {
        self.canvas_children.push(e.into_any_element());
        self
    }
    /// The canvas children paint their own (panning) dot grid: skip the fixed one. Every dot is
    /// a primitive in gpui's draw-order tree, the costliest part of a frame.
    pub fn own_grid(mut self) -> Self {
        self.dots = false;
        self
    }
    pub fn overlay(mut self, e: impl IntoElement) -> Self {
        self.overlay.push(e.into_any_element());
        self
    }
}

/// A frame piece in design px (f32), scaled to pixels with the rem size at paint time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FrameNotch {
    /// Popout from an edge: `start` along the canvas edge, `length`, `depth` into the canvas,
    /// `corner` radius of its two outer corners, `fillet` radius of the two joins with the frame.
    Edge {
        edge: Edge,
        start: f32,
        length: f32,
        depth: f32,
        corner: f32,
        fillet: f32,
    },
    /// Piece filling a canvas corner (the minimap).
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
        let notches2 = notches.clone();
        let dots = self.dots;
        let surface = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let k = f32::from(window.rem_size()) / 16.;
                window.paint_quad(gpui::fill(bounds, color(CANVAS)));
                let b = Bounds::new(
                    bounds.origin + point(px(x * k), px(y * k)),
                    size(px(w * k), px(h * k)),
                );
                if !dots {
                    return;
                }
                // Phase measured from canvas-1: dots sit (-0.25, -6.25) from the canvas rect's corner grid.
                shapes::paint_dot_grid(
                    window,
                    b,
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
                    shapes::paint_frame(window, bounds, &o, color(FRAME));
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

/// Notch helpers in design px, measured from canvas-1 (see `shapes` header).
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

/// Content row of a popout: an absolutely positioned box over the notch (x, y, w, h in design px)
/// with its children centred. The clay shape itself comes from [`frame`].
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

/// Top crumb: "clerse / Permission timeouts / main". A thread title too long for the popout
/// ends in an ellipsis (see [`Crumb::max_w`]).
pub fn crumb(workspace: &str, thread: &str, branch: &str) -> Crumb {
    Crumb {
        workspace: workspace.to_string().into(),
        thread: thread.to_string().into(),
        branch: branch.to_string().into(),
        max_w: CRUMB_MAX_W,
        on_workspace: None,
        on_thread: None,
    }
}

/// A chrome click handler.
pub type Handler = Rc<dyn Fn(&mut Window, &mut App)>;

/// The crumb popout's width in canvas-1.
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
}

/// A click on the crumb's chat title or its caret, with its click count (2 = double click).
pub type ThreadHandler = Rc<dyn Fn(usize, &mut Window, &mut App)>;

impl Crumb {
    /// Width the whole row must fit (design px, padding included).
    pub fn max_w(mut self, w: f32) -> Self {
        self.max_w = w;
        self
    }
    /// A click on the workspace name (the thread and branch parts are not clickable).
    pub fn on_workspace(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_workspace = Some(Rc::new(f));
        self
    }
    /// The chat title becomes a button with a caret (the chat switcher, V010-SPEC 2).
    pub fn on_thread(mut self, f: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_thread = Some(Rc::new(f));
        self
    }
}

impl RenderOnce for Crumb {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // gpui's `truncate()` keeps the width a nowrap text measured first (its natural one), so
        // the title is cut here, measured with the fonts `text`/`mono` use.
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
        let fixed = width(&self.workspace, regular.clone(), TYPE_CRUMB)
            + 2. * width(&"/".into(), regular, TYPE_CRUMB)
            + width(
                &self.branch,
                font(mono_font(), gpui::FontWeight::NORMAL),
                CRUMB_MONO,
            )
            + 4. * CRUMB_GAP
            + 2. * CRUMB_PAD;
        let caret = if self.on_thread.is_some() {
            CRUMB_CARET + CRUMB_GAP
        } else {
            0.
        };
        let room = (self.max_w - fixed - caret).max(0.);
        let thread = if width(&self.thread, medium.clone(), TYPE_CRUMB) > room {
            let mut runs = vec![run(&self.thread, &medium)];
            cx.text_system()
                .line_wrapper(medium, px(TYPE_CRUMB * k))
                .truncate_line(self.thread.clone(), px(room * k), "…", &mut runs)
        } else {
            self.thread
        };
        let sep = || text(TYPE_CRUMB, TEXT_FAINT).child("/");
        let ws = text(TYPE_CRUMB, TEXT_HINT).child(self.workspace);
        let ws = match self.on_workspace {
            Some(f) => ws
                .id("crumb-workspace")
                .cursor_pointer()
                .hover(|s| s.text_color(color(TEXT_SECONDARY)))
                .on_click(move |_, w, cx| f(w, cx))
                .into_any_element(),
            None => ws.into_any_element(),
        };
        div()
            .flex()
            .items_center()
            .gap(u(CRUMB_GAP))
            .px(u(CRUMB_PAD))
            .child(ws)
            .child(sep())
            .child(match self.on_thread {
                Some(f) => div()
                    .id("crumb-thread")
                    .debug_selector(|| "crumb-thread".into())
                    .flex()
                    .items_center()
                    .gap(u(CRUMB_GAP))
                    .cursor_pointer()
                    .child(text_w(TYPE_CRUMB, TEXT, WEIGHT_MEDIUM).child(thread))
                    .child(icon(Icon::ChevronDown, u(CRUMB_CARET), color(TEXT_HINT)))
                    .on_click(move |e, w, cx| f(e.click_count(), w, cx))
                    .into_any_element(),
                None => text_w(TYPE_CRUMB, TEXT, WEIGHT_MEDIUM)
                    .child(thread)
                    .into_any_element(),
            })
            .child(sep())
            .child(mono(CRUMB_MONO, TEXT_SECONDARY).child(self.branch))
    }
}

/// What a bottom-bar control does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarAction {
    Section,
    Tidy,
    ZoomOut,
    ZoomIn,
    /// The zoom percent: back to 100%.
    ZoomReset,
    /// The focus stage's "Focus z" pill.
    Focus,
}

/// Group of one bottom-bar control: its icon and label brighten on hover.
const BAR_GROUP: &str = "clerse-bar";

fn bar_icon(i: Icon, size: f32, c: u32) -> gpui::Svg {
    icon(i, u(size), color(c)).group_hover(BAR_GROUP, |s| s.text_color(color(TEXT)))
}

type BarHandler = Rc<dyn Fn(BarAction, &mut Window, &mut App)>;

fn bar_button(a: BarAction, on: &Option<BarHandler>, body: Div) -> AnyElement {
    match on {
        Some(h) => {
            let h = h.clone();
            body.id(gpui::ElementId::Name(format!("bar-{a:?}").into()))
                .debug_selector(move || format!("bar-{a:?}"))
                .group(BAR_GROUP)
                .cursor_pointer()
                .on_click(move |_: &ClickEvent, w, cx| h(a, w, cx))
                .into_any_element()
        }
        None => body.into_any_element(),
    }
}

/// Bottom bar content: Section, Tidy, divider, `-  72%  +`. Clicks go out through `on_action`.
#[derive(IntoElement)]
pub struct BottomBar {
    zoom_percent: u32,
    focus: bool,
    icons_only: bool,
    on_action: Option<BarHandler>,
}

pub fn bottom_bar(zoom_percent: u32) -> BottomBar {
    BottomBar {
        zoom_percent,
        focus: false,
        icons_only: false,
        on_action: None,
    }
}

impl BottomBar {
    /// Focus stage (canvas-5): one lit "Focus z" control replaces Section and Tidy.
    pub fn focus(mut self, on: bool) -> Self {
        self.focus = on;
        self
    }
    /// A narrow canvas: Section and Tidy drop their labels (the bar's narrow length).
    pub fn icons_only(mut self, on: bool) -> Self {
        self.icons_only = on;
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
        let icons_only = self.icons_only;
        let tool = |a: BarAction, i: Icon, label: &str| {
            bar_button(
                a,
                &on,
                div()
                    .flex()
                    .items_center()
                    .gap(u(9.5))
                    .child(bar_icon(i, 14., TEXT_SECONDARY))
                    .children((!icons_only).then(|| {
                        text(TYPE_BODY, TEXT_SECONDARY)
                            .group_hover(BAR_GROUP, |s| s.text_color(color(TEXT)))
                            .child(gpui::SharedString::from(label.to_string()))
                    })),
            )
        };
        let zoom = div()
            .flex()
            .items_center()
            .gap(u(24.))
            .child(bar_button(
                BarAction::ZoomOut,
                &on,
                div().child(bar_icon(Icon::Minus, 15., TEXT_SECONDARY)),
            ))
            .child(bar_button(
                BarAction::ZoomReset,
                &on,
                mono(TYPE_LABEL, TEXT)
                    .group_hover(BAR_GROUP, |s| s.text_color(color(TEXT_SECONDARY)))
                    .child(gpui::SharedString::from(format!("{}%", self.zoom_percent))),
            ))
            .child(bar_button(
                BarAction::ZoomIn,
                &on,
                div().child(bar_icon(Icon::Plus, 15., TEXT_SECONDARY)),
            ));
        if self.focus {
            let pill = div()
                .h(u(34.))
                .px(u(10.))
                .flex()
                .items_center()
                .gap(u(9.))
                .rounded(u(9.))
                .bg(color(FOCUS_PILL))
                .hover(|s| s.bg(color(hover_fill(FOCUS_PILL))))
                .child(icon(Icon::Focus, u(14.), color(TEXT)))
                .child(text(TYPE_BODY, TEXT).child("Focus"))
                .child(kbd("z"));
            return div()
                .flex()
                .items_center()
                .child(bar_button(BarAction::Focus, &on, pill))
                .child(
                    div()
                        .ml(u(19.))
                        .child(div().w(px(1.)).h(u(18.)).bg(color(FRAME_DIVIDER))),
                )
                .child(div().ml(u(30.)).child(zoom));
        }
        div()
            .flex()
            .items_center()
            .child(tool(BarAction::Section, Icon::PanelTop, "Section"))
            .child(
                div()
                    .ml(u(31.))
                    .child(tool(BarAction::Tidy, Icon::LayoutGrid, "Tidy")),
            )
            .child(
                div()
                    .ml(u(25.))
                    .child(div().w(px(1.)).h(u(18.)).bg(color(FRAME_DIVIDER))),
            )
            .child(div().ml(u(30.)).child(zoom))
    }
}

/// Kind of a canvas connection line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// Heavy grey: what a message produced (a diff, terminal output, a file).
    Attachment,
    /// Thin muted orange: where a thread split off.
    Branch,
}

/// A boxy connection line. `points` are in design px relative to the parent's top-left and are
/// scaled with the current rem size at paint time, so the line stays attached under canvas zoom.
/// Put it as an `absolute().size_full()` child of the world container (it fills its parent).
pub fn connector(points: &[(f32, f32)], kind: LineKind) -> impl IntoElement {
    let pts: Vec<(f32, f32)> = points.to_vec();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let k = f32::from(window.rem_size()) / 16.;
            let v: Vec<_> = pts
                .iter()
                .map(|&(x, y)| bounds.origin + point(px(x * k), px(y * k)))
                .collect();
            let (w, c) = match kind {
                LineKind::Attachment => (LINE_ATTACHMENT_WIDTH, LINE_ATTACHMENT),
                LineKind::Branch => (LINE_BRANCH_WIDTH, LINE_BRANCH),
            };
            shapes::paint_boxy_line(window, &v, px(10. * k), px(w * k), color(c));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Minimap header: "Map", the `m` keycap and a minimise dash. Place it in the corner popout.
pub fn minimap_header() -> Div {
    minimap_header_on(None)
}

/// [`minimap_header`] whose `m` keycap and dash call `on_hide` when clicked.
pub fn minimap_header_on(on_hide: Option<Handler>) -> Div {
    let hide = div()
        .flex()
        .items_center()
        .gap(u(8.))
        .child(kbd("m"))
        .child(
            icon(Icon::Minus, u(14.), color(TEXT_SECONDARY))
                .group_hover(BAR_GROUP, |s| s.text_color(color(TEXT))),
        );
    let hide = match on_hide {
        Some(f) => hide
            .id("minimap-hide")
            .debug_selector(|| "minimap-hide".into())
            .group(BAR_GROUP)
            .cursor_pointer()
            .on_click(move |_, w, cx| f(w, cx))
            .into_any_element(),
        None => hide.into_any_element(),
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(text(TYPE_LABEL, TEXT_HINT).child("Map"))
        .child(hide)
}

/// Where a minimap tile sits relative to the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileState {
    /// Outside the viewport: dark.
    Outside,
    /// Inside the viewport: lighter.
    InView,
    /// The selected window: brightest.
    Active,
}

/// A tile in the minimap.
pub fn minimap_tile(rect: (f32, f32, f32, f32), state: TileState) -> Div {
    div()
        .absolute()
        .left(u(rect.0))
        .top(u(rect.1))
        .w(u(rect.2))
        .h(u(rect.3))
        .rounded(u(2.))
        .bg(color(match state {
            TileState::Outside => MINIMAP_TILE,
            TileState::InView => MINIMAP_TILE_IN_VIEW,
            TileState::Active => MINIMAP_TILE_ACTIVE,
        }))
}

/// The thin line glyphs of a text column in the minimap: one 1 px line at each `y`, `w` wide.
pub fn minimap_lines(x: f32, w: f32, ys: &[f32]) -> Div {
    div().absolute().size_full().children(ys.iter().map(|&y| {
        div()
            .absolute()
            .left(u(x))
            .top(u(y))
            .w(u(w))
            .h(px(1.))
            .bg(color(MINIMAP_TILE_IN_VIEW))
    }))
}

/// The minimap viewport outline.
pub fn minimap_viewport(rect: (f32, f32, f32, f32)) -> Div {
    div()
        .absolute()
        .left(u(rect.0))
        .top(u(rect.1))
        .w(u(rect.2))
        .h(u(rect.3))
        .rounded(u(4.))
        .border_1()
        .border_color(color(MINIMAP_VIEWPORT))
}

/// What a rail button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RailAction {
    Home,
    Canvas,
    Reader,
    New,
    Search,
    Inbox,
    Daemon,
    Settings,
}

type RailHandler = Rc<dyn Fn(RailAction, &mut Window, &mut App)>;

/// The 72 px left rail. Data in (`reader` = which view, `inbox` = pending count), clicks out
/// through `on_action`.
#[derive(IntoElement)]
pub struct Rail {
    drawer: Option<AddDrawer>,
    reader: bool,
    inbox: Option<u32>,
    disconnected: bool,
    on_action: Option<RailHandler>,
}

pub fn rail(reader: bool, inbox: Option<u32>) -> Rail {
    Rail {
        drawer: None,
        reader,
        inbox,
        disconnected: false,
        on_action: None,
    }
}

impl Rail {
    /// Daemon socket down: the daemon button dims and says "offline" under it.
    pub fn disconnected(mut self, off: bool) -> Self {
        self.disconnected = off;
        self
    }
    pub fn on_action(mut self, f: impl Fn(RailAction, &mut Window, &mut App) + 'static) -> Self {
        self.on_action = Some(Rc::new(f));
        self
    }
}

/// A row of the rail's Add drawer. Disabled rows are drawn faint and do nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawerRow {
    pub label: &'static str,
    pub icon: Icon,
    pub disabled: bool,
}

impl DrawerRow {
    pub const fn new(label: &'static str, icon: Icon, disabled: bool) -> Self {
        Self {
            label,
            icon,
            disabled,
        }
    }
}

/// Corner radius of the drawer's right side, and the size of its flares into the rail.
const DRAWER_RADIUS: f32 = 16.;

type DrawerPick = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type DrawerDismiss = Rc<dyn Fn(&mut Window, &mut App)>;

struct AddDrawer {
    rows: Vec<DrawerRow>,
    on_pick: DrawerPick,
    on_dismiss: DrawerDismiss,
}

impl Rail {
    /// Open the Add drawer beside the `+` button. A click outside it calls `on_dismiss`.
    pub fn add_drawer(
        mut self,
        rows: Vec<DrawerRow>,
        on_pick: impl Fn(usize, &mut Window, &mut App) + 'static,
        on_dismiss: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.drawer = Some(AddDrawer {
            rows,
            on_pick: Rc::new(on_pick),
            on_dismiss: Rc::new(on_dismiss),
        });
        self
    }
}

/// The drawer panel, a marker at the `+` button's top-left places it (the popover pattern: a
/// transparent backdrop under it catches the click outside; `deferred` paints it above all).
fn drawer_element(d: AddDrawer, window: &Window) -> AnyElement {
    let vp = window.viewport_size();
    let dismiss = d.on_dismiss;
    let backdrop = deferred(
        anchored().position(point(px(0.), px(0.))).child(
            div()
                .id("add-drawer-backdrop")
                .occlude()
                // Not shrinkable: its containing block is the 40 px button.
                .flex_none()
                .w(vp.width)
                .h(vp.height)
                .on_mouse_down(gpui::MouseButton::Left, move |_, w, cx| {
                    cx.stop_propagation();
                    dismiss(w, cx)
                }),
        ),
    )
    .with_priority(1);
    let rows = d.rows.into_iter().enumerate().map(|(i, r)| {
        let row = div()
            .id(gpui::ElementId::Name(format!("add-row-{i}").into()))
            .debug_selector(move || format!("add-row-{i}"))
            .flex()
            .items_center()
            .gap(u(11.))
            .px(u(12.))
            .py(u(8.))
            .rounded(u(9.))
            .child(icon(
                r.icon,
                u(16.),
                color(if r.disabled {
                    TEXT_FAINT
                } else {
                    TEXT_SECONDARY
                }),
            ))
            .child(
                text(
                    TYPE_BODY,
                    if r.disabled {
                        TEXT_FAINT
                    } else {
                        TEXT_SECONDARY
                    },
                )
                .child(gpui::SharedString::from(r.label)),
            );
        if r.disabled {
            return row.into_any_element();
        }
        let pick = d.on_pick.clone();
        row.cursor_pointer()
            .hover(|s| s.bg(color(RAIL_SELECTED)))
            .on_click(move |_: &ClickEvent, w, cx| pick(i, w, cx))
            .into_any_element()
    });
    let panel = div()
        .id("add-drawer")
        .debug_selector(|| "add-drawer".into())
        .occlude()
        .flex_none()
        .w(u(168.))
        .flex()
        .flex_col()
        .gap(u(1.))
        .py(u(8.))
        .pl(u(4.))
        .pr(u(8.))
        .relative()
        // The clay, painted under the rows: the panel plus concave flares into the rail edge.
        .child(
            canvas(
                |_, _, _| {},
                |bounds, _, window, _| {
                    let k = f32::from(window.rem_size()) / 16.;
                    let (r, fl) = (px(DRAWER_RADIUS * k), px(DRAWER_RADIUS * k));
                    let panel = Bounds::new(
                        bounds.origin + point(px(0.), fl),
                        size(bounds.size.width, bounds.size.height - fl * 2.),
                    );
                    shapes::paint_rail_drawer(window, panel, r, fl, color(FRAME));
                },
            )
            .absolute()
            .top(u(-DRAWER_RADIUS))
            .bottom(u(-DRAWER_RADIUS))
            .left_0()
            .right_0(),
        )
        .children(rows);
    // The button's left edge is 16 px from the rail's right edge; the panel starts 8 px above it.
    let marker = div()
        .absolute()
        .left(u((RAIL_WIDTH - 40.) / 2. + 40.))
        .top(u(-8.));
    div()
        .child(backdrop)
        .child(marker.child(
            deferred(anchored().anchor(gpui::Corner::TopLeft).child(panel)).with_priority(2),
        ))
        .into_any_element()
}

fn rail_button(a: RailAction, i: Icon, selected: bool, on: &Option<RailHandler>) -> AnyElement {
    rail_button_in(a, i, selected, TEXT_SECONDARY, on)
}

fn rail_button_in(
    a: RailAction,
    i: Icon,
    selected: bool,
    idle: u32,
    on: &Option<RailHandler>,
) -> AnyElement {
    let b = div()
        .id(gpui::ElementId::Name(format!("rail-{a:?}").into()))
        .debug_selector(move || format!("rail-{a:?}"))
        .size(u(40.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(u(10.))
        .flex_none()
        .child(icon(
            i,
            u(RAIL_GLYPH),
            color(if selected { TEXT } else { idle }),
        ));
    let b = if selected {
        b.bg(color(RAIL_SELECTED))
    } else {
        b
    };
    match on {
        // The daemon button does nothing: it only names the connection on hover (below).
        Some(_) if a == RailAction::Daemon => b.into_any_element(),
        Some(h) => {
            let h = h.clone();
            let b = if selected {
                b
            } else {
                b.hover(|s| s.bg(color(hover_fill(RAIL_GROUP))))
            };
            b.cursor_pointer()
                .on_click(move |_: &ClickEvent, w, cx| h(a, w, cx))
                .into_any_element()
        }
        None => b.into_any_element(),
    }
}

/// The daemon button, with a small "Daemon running" / "offline" label beside it on hover (live
/// mode only: `hover`). Invisible at rest, so it never changes a resting screen.
fn daemon_button(b: AnyElement, offline: bool, hover: bool) -> AnyElement {
    if !hover {
        return b;
    }
    let label = if offline { "offline" } else { "Daemon running" };
    div()
        .id("rail-daemon-hover")
        .relative()
        .group("rail-daemon")
        .child(b)
        .child(
            div()
                .absolute()
                .left(u(48.))
                .top(u(9.))
                .invisible()
                .group_hover("rail-daemon", |s| s.visible())
                .px(u(7.))
                .py(u(3.))
                .rounded(u(6.))
                .bg(color(RAISED_CARD))
                .child(text(TYPE_TAB_META, TEXT_SECONDARY).child(label)),
        )
        .into_any_element()
}

fn rail_group(buttons: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(u(2.))
        .p(u(4.))
        .rounded(u(14.))
        .bg(color(RAIL_GROUP))
        .children(buttons)
}

impl RenderOnce for Rail {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let on = self.on_action;
        let open = self.drawer.is_some();
        let new = div()
            .relative()
            .child(rail_button(RailAction::New, Icon::Plus, open, &on))
            .children(self.drawer.map(|d| drawer_element(d, window)));
        let logo = div()
            .id("rail-Home")
            .debug_selector(|| "rail-Home".into())
            .size(u(40.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(u(10.))
            .bg(color(RAIL_BUTTON))
            // Grey in the rail (brand board).
            .child(mark(u(24.)).mono(color(TEXT_SECONDARY)));
        let logo = match &on {
            Some(h) => {
                let h = h.clone();
                logo.cursor_pointer()
                    .on_click(move |_: &ClickEvent, w, cx| h(RailAction::Home, w, cx))
                    .into_any_element()
            }
            None => logo.into_any_element(),
        };
        let label = svg()
            .path(WORDMARK_PATH)
            .w(u(14.))
            .h(u(42.3))
            .flex_none()
            .text_color(color(TEXT_SECONDARY));
        // The wordmark is the logo's caption: a click on it does what the logo does.
        let label = div()
            .id("rail-wordmark")
            .debug_selector(|| "rail-wordmark".into())
            .child(label);
        let label = match &on {
            Some(h) => {
                let h = h.clone();
                label
                    .cursor_pointer()
                    .on_click(move |_: &ClickEvent, w, cx| h(RailAction::Home, w, cx))
                    .into_any_element()
            }
            None => label.into_any_element(),
        };
        let inbox = div()
            .relative()
            .child(rail_button(
                RailAction::Inbox,
                Icon::CircleAlert,
                false,
                &on,
            ))
            .children(
                self.inbox
                    .map(|n| badge(n).absolute().top(u(2.)).left(u(21.))),
            );
        div()
            .absolute()
            .left_0()
            .top_0()
            .w(u(RAIL_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(u(20.))
            .pb(u(18.))
            .child(logo)
            .child(div().mt(u(18.)).child(label))
            .child(div().mt(u(24.)).child(rail_group(vec![
                rail_button(RailAction::Canvas, Icon::Flow, !self.reader, &on),
                rail_button(RailAction::Reader, Icon::BookOpen, self.reader, &on),
            ])))
            .child(div().mt(u(16.)).child(rail_group(vec![
                new.into_any_element(),
                rail_button(RailAction::Search, Icon::Search, false, &on),
            ])))
            .child(div().flex_1())
            .child(div().mb(u(11.)).child(inbox))
            .children(
                self.disconnected
                    .then(|| text(TYPE_TAB_META, TEXT_FAINT).mb(u(4.)).child("offline")),
            )
            .child(rail_group(vec![
                daemon_button(
                    rail_button_in(
                        RailAction::Daemon,
                        Icon::Server,
                        false,
                        if self.disconnected {
                            TEXT_FAINT
                        } else {
                            TEXT_SECONDARY
                        },
                        &on,
                    ),
                    self.disconnected,
                    on.is_some(),
                ),
                rail_button(RailAction::Settings, Icon::Settings, false, &on),
            ]))
    }
}
