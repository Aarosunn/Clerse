//! The canvas layer (ADR 0002, thin viewport): a world container offset by the pan, laid out
//! inside [`ZoomScope`] so every rem-sized thing scales; sections, windows, then the line layer
//! as the world's last child (it reads this frame's anchor probes in its paint).
//! Swapping the canvas implementation later means replacing this file only.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use clerse_theme::{components as ui, shapes, tokens::*};
use gpui::{
    AnyElement, AnyView, App, Bounds, ElementId, Entity, GlobalElementId, IntoElement, LayoutId,
    Pixels, Point, Size, StyleRefinement, Window, canvas as paint_canvas, div, point, prelude::*,
    px,
};

use crate::app::route::{LinkSpec, Point as RPoint, exits_left, route};
use crate::canvas::branches::elbow;
use crate::canvas::camera::{ZOOM_MAX, ZOOM_MIN};
use crate::canvas::scene::{LinkKind, Rect, Scene, SectionId, WinId};
use crate::chat::items::dot_state;
use crate::chat::stream::Lit;
use crate::chat::window::{Anchor, Anchors, ThreadWindow};

/// Pan (screen px of world origin) and zoom (1.0 = the mockups' natural size).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub pan: Point<f32>,
    pub zoom: f32,
}

/// Snap a rem size (px, default 16 px at 100% zoom) to the whole zoom percent, so GPUI's glyph
/// caches (`SwashCache`, `TextSystem::raster_bounds`, `wrapper_pool`, `BladeAtlas`), which keep
/// every font size they ever rasterized, hold at most 181 sizes (20% to 200%) however long the
/// camera glides, wheels or pinches.
///
/// One percent is fine enough that a glide or a pinch moves the drawn canvas every frame (a
/// 220 ms zoom from 90% to 100% passes 11 levels in 13 frames); the coarse 5% / 10% grid this
/// replaced made glides visibly step. Every percent the bottom bar can show is exact.
pub fn quantize_rem(rem_px: f32) -> f32 {
    const PCT_PX: f32 = 16. / 100.;
    let pct = (rem_px / PCT_PX)
        .round()
        .clamp(ZOOM_MIN * 100., ZOOM_MAX * 100.);
    pct * PCT_PX
}

/// Finite zoom level matching [`quantize_rem`] (`rem_px / 16`).
pub fn quantize_zoom(zoom: f32) -> f32 {
    quantize_rem(zoom * 16.0) / 16.0
}

/// The least part of its size anything is drawn at inside the canvas's own zoom, in percent:
/// something held on a canvas zoomed all the way out.
const NESTED_MIN: f32 = 5.;

/// [`quantize_zoom`] of a scale inside the canvas's zoom ([`ZoomScope`]): whole percents too, but
/// it goes on under the least zoom.
pub fn nested_zoom(scale: f32) -> f32 {
    (scale * 100.).round().clamp(NESTED_MIN, ZOOM_MAX * 100.) / 100.
}

impl Camera {
    /// Zoom to `zoom` (clamped to [`ZOOM_MIN`]..=[`ZOOM_MAX`]) keeping the screen point `at` fixed. Returns the scale ratio,
    /// which px-valued state (scroll offsets) must be multiplied by.
    pub fn zoom_about(&mut self, zoom: f32, at: Point<f32>) -> f32 {
        let zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        let ratio = zoom / self.zoom;
        let pan = self.pan;
        self.pan = point(at.x - (at.x - pan.x) * ratio, at.y - (at.y - pan.y) * ratio);
        self.zoom = zoom;
        ratio
    }
    /// [`Self::zoom_about`] for a point of the canvas as drawn: what [`Self::snapped`] shows
    /// under `at` stays under it, and the camera keeps the exact `zoom`.
    pub fn zoom_drawn_about(&mut self, zoom: f32, at: Point<f32>, screen: Rect) {
        let mut cam = self.snapped(screen);
        cam.zoom_about(quantize_zoom(zoom), at);
        // Undo the snap, which is a zoom about the screen's centre.
        cam.zoom_about(zoom, centre(screen));
        *self = cam;
    }
    /// Pan so that the canvas as drawn ([`Self::snapped`]) moves by (`dx`, `dy`) screen px.
    pub fn pan_drawn(&mut self, dx: f32, dy: f32) {
        let ratio = self.zoom / quantize_zoom(self.zoom);
        self.pan.x += dx * ratio;
        self.pan.y += dy * ratio;
    }
    /// Camera snapped to the nearest [`quantize_zoom`] level, keeping the centre of `screen`
    /// fixed so grid, lines, sections, windows and radials stay aligned while text renders at a
    /// bounded set of font sizes. Everything drawn, and everything that turns a pointer position
    /// into canvas px, goes through it (`Workbench::drawn_camera`); the exact camera is what is
    /// fitted, glided and saved.
    pub fn snapped(self, screen: Rect) -> Camera {
        let zoom = quantize_zoom(self.zoom);
        let mut cam = self;
        if (zoom - self.zoom).abs() >= 1e-6 {
            cam.zoom_about(zoom, centre(screen));
        }
        cam
    }
    /// The canvas point drawn at window px `p`.
    pub fn world(&self, p: Point<Pixels>) -> (f32, f32) {
        (
            (f32::from(p.x) - self.pan.x) / self.zoom,
            (f32::from(p.y) - self.pan.y) / self.zoom,
        )
    }
    /// The canvas rect drawn at window rect `b`.
    pub fn world_rect(&self, b: Bounds<Pixels>) -> Rect {
        let (x, y) = self.world(b.origin);
        Rect {
            x,
            y,
            w: f32::from(b.size.width) / self.zoom,
            h: f32::from(b.size.height) / self.zoom,
        }
    }
    /// The world rect visible in `screen` (window px).
    pub fn visible(&self, screen: Rect) -> Rect {
        Rect {
            x: (screen.x - self.pan.x) / self.zoom,
            y: (screen.y - self.pan.y) / self.zoom,
            w: screen.w / self.zoom,
            h: screen.h / self.zoom,
        }
    }
}

fn centre(r: Rect) -> Point<f32> {
    point(r.x + r.w / 2., r.y + r.h / 2.)
}

pub fn intersects(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// The smallest rect holding both.
fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

/// Everything a section at `rect` draws (world px): its box with its label or folder tab above
/// and its shadow at the sides, and the Views window beside it. Off screen, none of it is built.
pub fn section_reach(s: &crate::canvas::scene::Section, rect: Rect) -> Rect {
    // As a window's clip (`drawn_window`): 60 px above for the tab, 20 px each side.
    let pad = |r: Rect| Rect {
        x: r.x - 20.,
        y: r.y - 60.,
        w: r.w + 40.,
        h: r.h + 80.,
    };
    // Placed from the section's own rect: they move with a glide.
    let views = s.tiled.iter().flat_map(|t| &t.views).map(|v| {
        let r = union(v.frame, v.tab());
        pad(Rect {
            x: r.x + rect.x - s.rect.x,
            y: r.y + rect.y - s.rect.y,
            ..r
        })
    });
    views.fold(pad(rect), union)
}

/// While the zoom moves the text is drawn from glyph pictures of one size, scaled, instead of new
/// ones each percent: this is that size over the `drawn` zoom's. A glide takes the larger of its
/// ends, `(from, to)`: those of its start are there already, those of its end stay. Halved while
/// that is no less than what is drawn: a picture scaled to under half loses parts of its strokes.
/// Under the fingers (`by_hand`) no end is known: the next 10%. At rest it is 1, the exact size.
pub(crate) fn picture_zoom(drawn: f32, glide: Option<(f32, f32)>, by_hand: bool) -> f32 {
    let pictures = match glide {
        Some((from, to)) => {
            let mut size = quantize_zoom(from).max(quantize_zoom(to));
            while size / 2. > drawn - 0.001 {
                size /= 2.;
            }
            size
        }
        None if by_hand => ((drawn * 10. + 0.001).floor() + 1.) / 10.,
        None => drawn,
    };
    if (pictures - drawn).abs() < 0.001 {
        1.
    } else {
        pictures / drawn
    }
}

// ---------------------------------------------------------------- ZoomScope

/// The scale everything inside the current zoom scope is drawn at (1.0 = design px).
pub fn scale_of(window: &Window) -> f32 {
    f32::from(window.rem_size()) / 16.
}

/// Lays out, prepaints and paints its child with an overridden rem size (`16px * zoom`).
/// `with_rem_size` debug-asserts it runs inside element phases, so it can't go in `render`.
/// Nested scopes multiply: a window's content scale sits inside the canvas zoom.
pub struct ZoomScope {
    /// Scale relative to the enclosing rem size.
    pub scale: f32,
    /// What size of glyph pictures the text inside is drawn from ([`picture_zoom`]); `None`: as
    /// the scope around it.
    pub glyphs: Option<f32>,
    pub child: Option<AnyElement>,
}

impl ZoomScope {
    fn rem(&self, window: &Window) -> Pixels {
        px(16. * nested_zoom(scale_of(window) * self.scale))
    }

    fn with_glyphs(&self, window: &mut Window, f: impl FnOnce(&mut Window)) {
        let zoom = self.glyphs.unwrap_or_else(|| {
            let (around, outer) = (scale_of(window), window.glyph_zoom());
            if outer == 1. {
                return 1.;
            }
            // By the whole percents of both sizes, or each step had a size of picture of its own.
            nested_zoom(around * outer * self.scale) / nested_zoom(around * self.scale)
        });
        window.with_glyph_zoom(zoom, f);
    }
}

impl IntoElement for ZoomScope {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl gpui::Element for ZoomScope {
    type RequestLayoutState = AnyElement;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = self.child.take().expect("laid out once");
        let rem = self.rem(window);
        let id = window.with_rem_size(Some(rem), |w| child.request_layout(w, cx));
        (id, child)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) {
        let rem = self.rem(window);
        self.with_glyphs(window, |w| {
            w.with_rem_size(Some(rem), |w| child.prepaint(w, cx));
        });
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: Bounds<Pixels>,
        child: &mut AnyElement,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let rem = self.rem(window);
        self.with_glyphs(window, |w| {
            w.with_rem_size(Some(rem), |w| child.paint(w, cx));
        });
    }
}

// ---------------------------------------------------------------- lines

/// One link to draw this frame, in world units.
#[derive(Clone, Copy)]
struct LineJob {
    kind: LinkKind,
    from_win: WinId,
    from_item: usize,
    from_att: Option<usize>,
    from_rect: Rect,
    to_rect: Rect,
    /// Touches a window that recedes in the focus stage.
    dim: bool,
    /// A branch line's colour (UX page `.blk`, `.blk.on`, `.blk.dim`).
    tone: BranchTone,
}

/// How a branch line reads: at rest, into the selected branch, or in an unselected chat.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BranchTone {
    Rest,
    Selected,
    Clay,
}

impl BranchTone {
    fn colour(self) -> u32 {
        match self {
            BranchTone::Rest => LINE_BRANCH,
            BranchTone::Selected => LINE_BRANCH_SELECTED,
            BranchTone::Clay => FRAME,
        }
    }
}

/// Last measured anchor offset from its window's top (world units), for the culled-window fallback.
pub type LastOffsets = Rc<RefCell<HashMap<Anchor, f32>>>;

/// Last routing input and result: `route` only re-runs when an anchor or rect moved.
pub type RouteCache = Rc<RefCell<Option<(Vec<LinkSpec>, Vec<Rect>, Vec<Vec<RPoint>>)>>>;

#[allow(clippy::too_many_arguments)]
fn paint_lines(
    bounds: Bounds<Pixels>,
    window: &mut Window,
    jobs: &[LineJob],
    obstacles: &[Rect],
    anchors: &Anchors,
    last: &LastOffsets,
    cache: &RouteCache,
    stage: f32,
) {
    let z = scale_of(window);
    let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let a = anchors.borrow();
    let mut last = last.borrow_mut();
    let specs: Vec<LinkSpec> = jobs
        .iter()
        .map(|j| {
            let key = match j.from_att {
                Some(k) => Anchor::Icon(j.from_win, j.from_item, k),
                None => Anchor::Msg(j.from_win, j.from_item),
            };
            let left = exits_left(&j.from_rect, &j.to_rect);
            // The line leaves from the window edge facing its gutter, level with its anchor (a
            // margin icon, a tool row or a message line); the stroke never crosses the body
            // (canvas-1, canvas-4).
            let x = if left {
                j.from_rect.x
            } else {
                j.from_rect.x + j.from_rect.w
            };
            let y = match a.get(&key) {
                Some(b) => {
                    // An anchor scrolled out of view sticks to the visible body's edge.
                    // min/max, not clamp: a body shorter than the margin must not panic.
                    let raw = match a.get(&Anchor::Body(j.from_win)) {
                        Some(body) => b
                            .center()
                            .y
                            .min(body.bottom() - px(4. * z))
                            .max(body.top() + px(4. * z)),
                        None => b.center().y,
                    };
                    let y = (f32::from(raw) - oy) / z;
                    last.insert(key, y - j.from_rect.y);
                    y
                }
                // Anchor fallback (ADR 0002): a culled window has no probes.
                None => match last.get(&key) {
                    Some(d) => j.from_rect.y + d,
                    None => j.from_rect.y + j.from_rect.h / 2.,
                },
            };
            LinkSpec {
                from: RPoint { x, y },
                from_win: j.from_rect,
                to_win: j.to_rect,
            }
        })
        .collect();
    // A branch's line is its own elbow (`branches::elbow`); the others are routed together.
    let routed: Vec<LinkSpec> = (specs.iter().zip(jobs))
        .filter(|(_, j)| j.kind != LinkKind::Branch)
        .map(|(s, _)| *s)
        .collect();
    let mut cache = cache.borrow_mut();
    let mut routed = match &*cache {
        Some((s, o, p)) if *s == routed && o == obstacles => p.clone(),
        _ => {
            let p = route(&routed, obstacles);
            *cache = Some((routed, obstacles.to_vec(), p.clone()));
            p
        }
    }
    .into_iter();
    let paths = specs.iter().zip(jobs).map(|(s, j)| match j.kind {
        LinkKind::Branch => elbow(&j.from_rect, s.from.y, &j.to_rect),
        _ => routed.next().unwrap_or_default(),
    });
    for (j, pts) in jobs.iter().zip(paths) {
        let screen: Vec<Point<Pixels>> = pts
            .iter()
            .map(|p| point(px(ox + p.x * z), px(oy + p.y * z)))
            .collect();
        let viewer = j.kind == LinkKind::ViewLinked;
        // View lines: linked solid, unlinked dotted.
        let dash = match j.kind {
            LinkKind::Attachment => Some(VIEW_DOT),
            _ => None,
        };
        let (w, c) = match j.kind {
            LinkKind::Attachment => (VIEWER_LINK_WIDTH, VIEW_LINK_OFF),
            LinkKind::ViewLinked => (VIEWER_LINK_WIDTH, VIEW_LINK_ON),
            LinkKind::Branch => (LINE_BRANCH_WIDTH, j.tone.colour()),
        };
        // In the focus stage the whole line layer recedes (UX `.focus-stage .blinks`).
        let c = if stage < 1. {
            color(c).opacity(stage)
        } else if j.dim {
            color(c).opacity(STAGE_OPACITY)
        } else {
            color(c)
        };
        if let Some((d, g)) = dash {
            shapes::paint_dashed_line(window, &screen, (d * z, g * z), px(w * z), c);
        } else if viewer {
            // One solid smooth curve (wide bends) with a dot at each end.
            shapes::paint_boxy_line(window, &screen, px(VIEWER_LINK_RADIUS * z), px(w * z), c);
            for end in [screen.first(), screen.last()].into_iter().flatten() {
                shapes::paint_dot(window, *end, px((VIEWER_LINK_DOT * z).max(2.)), c);
            }
        } else {
            let radius = if j.kind == LinkKind::Branch {
                LINE_BRANCH_RADIUS
            } else {
                10.
            };
            shapes::paint_boxy_line(window, &screen, px(radius * z), px(w * z), c);
        }
    }
}

// ---------------------------------------------------------------- world

/// Everything the canvas draws, borrowed from the workbench for one render.
pub struct World<'a> {
    pub scene: &'a Scene,
    pub windows: &'a HashMap<WinId, Entity<ThreadWindow>>,
    pub anchors: &'a Anchors,
    pub last: &'a LastOffsets,
    pub routes: &'a RouteCache,
    /// Drawn window rects this frame (`select::drawn_rects`), computed once by the workbench.
    pub rects: &'a [(WinId, Rect)],
    /// Windows drawn other than plainly this frame: clipped, fading, lifted (`canvas::motion`).
    pub look: &'a HashMap<WinId, crate::canvas::motion::Look>,
    /// Sections drawn somewhere other than their rect this frame (gliding).
    pub frames: &'a HashMap<SectionId, Rect>,
    /// Views windows on their way into or out of their symbols (`canvas::motion`).
    pub flying: &'a [crate::canvas::motion::Flying],
    /// The canvas area on screen (window px), for culling.
    pub screen: Rect,
    /// Opacity of what is not a window on its way into or out of the focus stage: sections,
    /// their Views windows and the lines (the windows fade themselves).
    pub stage: f32,
    /// The dot stream's lit dots this frame (empty at rest).
    pub stream: Vec<Lit>,
    /// A left press on a chat section's title, edge or gutter.
    pub on_section: SectionPress,
    /// The Views windows' handlers and open field or menu.
    pub views: crate::views::window::Parts,
    /// What the pointer carries, over everything (`canvas::carrying`).
    pub hand: Option<crate::canvas::carrying::InHand>,
    /// The box where it would land, and how strongly it shows.
    pub mark: Option<(Rect, f32)>,
    /// Drawn off screen too: the window, or the section of the chat, with the open name field.
    pub renamed_in: Option<WinId>,
    /// [`picture_zoom`] of this frame.
    pub glyphs: f32,
    /// Sections (by their chat) that keep another title for now: `/clear` plays.
    pub held_titles: HashMap<clerse_protocol::NodeId, gpui::SharedString>,
}

/// What a press on a chat section's title, edge or gutter does (`ui::SectionHit`).
pub type SectionPress =
    Rc<dyn Fn(SectionId, ui::SectionHit, &gpui::MouseDownEvent, &mut Window, &mut App)>;

/// Height of a section head above its fill: 17 px label row + 9 px gap.
const SECTION_HEAD: f32 = 26.;
/// Dot grid phase: the page's dots sit 12 px in from the canvas corner (`applyCam`:
/// `12 * zoom + pan`), and the canvas corner is at world (`RAIL_WIDTH`, `FRAME_TOP`).
pub const GRID_PHASE: (f32, f32) = (
    clerse_theme::tokens::RAIL_WIDTH + 12.,
    clerse_theme::tokens::FRAME_TOP + 12.,
);

/// Paint the dot stream's lit dots on top of their grid dots. `origin` is where grid cell (0, 0)
/// is on screen. Only these few quads: the grid itself is not touched.
fn paint_stream(window: &mut Window, origin: Point<Pixels>, zoom: f32, lit: &[Lit]) {
    let step = DOT_GRID * zoom;
    if step <= 0. || !step.is_finite() {
        return;
    }
    // Zoomed far out the grid thins (`shapes::paint_dot_grid` doubles its spacing below
    // 8 px): light only the dots it still draws.
    let mut thin = 1;
    while step * (thin as f32) < 8. {
        thin *= 2;
    }
    let (fresh, old) = (gpui::rgb(STREAM_FRESH), gpui::rgb(ACCENT));
    for c in lit.iter().filter(|c| c.i % thin == 0 && c.j % thin == 0) {
        let d = ((STREAM_DOT_MIN + (STREAM_DOT_MAX - STREAM_DOT_MIN) * c.glow) * zoom).max(1.);
        let mix = |a: f32, b: f32| a + (b - a) * c.age;
        let colour = gpui::Rgba {
            r: mix(fresh.r, old.r),
            g: mix(fresh.g, old.g),
            b: mix(fresh.b, old.b),
            a: STREAM_ALPHA * c.glow.powf(0.7),
        };
        let corner = point(
            px(c.i as f32 * step - d / 2.),
            px(c.j as f32 * step - d / 2.),
        );
        window.paint_quad(gpui::quad(
            Bounds::new(origin + corner, gpui::size(px(d), px(d))),
            px(d / 2.),
            colour,
            px(0.),
            gpui::transparent_black(),
            Default::default(),
        ));
    }
}

/// Absolute box at a world rect, in rems (so it zooms).
fn at(r: Rect) -> gpui::Div {
    div()
        .absolute()
        .left(u(r.x))
        .top(u(r.y))
        .w(u(r.w))
        .h(u(r.h))
}

/// A window's view. While nobody notifies it and its size stays, what it painted is only placed
/// again: at another spot, and faded by whatever is around it (gpui `layer.rs`).
fn window_view<V: gpui::Render>(e: &Entity<V>) -> AnyElement {
    AnyView::from(e.clone())
        .cached(StyleRefinement::default().size_full())
        .into_any_element()
}

/// A window's view at `r` (world px) drawn as `look` has it: faded, and cut off below `look.clip`
/// (its tab above it and its shadow at the sides still show). A lifted chat scales its outer box
/// `r` (`Motion::show`) without overriding `rem_size`, so lifting never invalidates `ThreadWindow`
/// caches or rasterizes intermediate font sizes into GPUI's unbounded glyph caches.
fn drawn_window(r: Rect, look: crate::canvas::motion::Look, view: AnyElement) -> gpui::Div {
    let win = at(r).when(look.opacity < 1., |d| d.opacity(look.opacity));
    if let Some((w, h)) = look.full {
        return win.overflow_hidden().child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(u(w))
                .h(u(h))
                .child(view),
        );
    }
    let Some(bottom) = look.clip else {
        return win.child(view);
    };
    // The clip box: 60 px above the window for its tab, 20 px each side for its shadow.
    let (above, side) = (60., 20.);
    let clip = Rect {
        x: r.x - side,
        y: r.y - above,
        w: r.w + 2. * side,
        h: (bottom - r.y + above).max(0.),
    };
    at(clip)
        .overflow_hidden()
        .child(win.left(u(side)).top(u(above)).child(view))
}

/// What the pointer carries, at its pose. It is laid out anew at its scale (gpui draws nothing
/// scaled); text comes in whole percents ([`nested_zoom`]), and its boxes make up for what that
/// rounds off, so it stands exactly where its pose says.
fn in_hand(
    h: crate::canvas::carrying::InHand,
    zoom: f32,
    windows: &HashMap<WinId, Entity<ThreadWindow>>,
    views: &mut crate::views::window::Parts,
) -> gpui::Div {
    let s = h.pose.scale;
    let k = zoom * s / nested_zoom(zoom * s);
    let sized = |r: Rect| Rect {
        x: r.x * k,
        y: r.y * k,
        w: r.w * k,
        h: r.h * k,
    };
    let whole = Rect {
        x: 0.,
        y: 0.,
        w: h.size.0,
        h: h.size.1,
    };
    let frame = h.views.map(|v| {
        let tab = v.tab().h;
        let r = sized(whole);
        let v = crate::canvas::views_window::ViewsWin {
            frame: Rect {
                y: tab,
                h: (r.h - tab).max(0.),
                ..r
            },
            ..v
        };
        crate::views::window::element(&v, whole, true, views)
    });
    let view = |e: &Entity<ThreadWindow>, r: Rect| at(sized(r)).child(window_view(e));
    let wins: Vec<_> = (h.windows.iter())
        .filter_map(|(id, r)| Some(view(windows.get(id)?, *r)))
        .chain(h.mini.iter().map(|e| view(e, whole)))
        .collect();
    let inside = div().size_full().relative().children(frame).children(wins);
    at(Rect {
        x: h.pose.corner.0,
        y: h.pose.corner.1,
        w: whole.w * s,
        h: whole.h * s,
    })
    .debug_selector(|| "in-hand".into())
    .opacity(h.pose.opacity)
    // A window in the hand covers what it is over; a miniature lets the wheel through to it.
    .when(!h.small, |d| {
        d.on_scroll_wheel(|_, _, cx| cx.stop_propagation())
    })
    .child(ZoomScope {
        scale: s,
        glyphs: None,
        child: Some(inside.into_any_element()),
    })
}

/// The zoomed, panned world: sections, windows (culled), lines. `camera` is the drawn one
/// ([`Camera::snapped`]).
pub fn canvas(world: World, camera: Camera) -> impl IntoElement {
    let World {
        scene,
        windows,
        anchors,
        last,
        routes,
        rects,
        look,
        frames,
        flying,
        screen,
        stream,
        stage,
        on_section,
        mut views,
        hand,
        mark,
        renamed_in,
        glyphs,
        held_titles,
    } = world;
    let visible = camera.visible(screen);
    let lifted = |id: WinId| (hand.iter()).any(|h| h.windows.iter().any(|(w, _)| *w == id));
    let lifted_views = |v: &crate::canvas::views_window::ViewsWin| {
        (hand.iter()).any(|h| {
            let same = h
                .views
                .as_ref()
                .is_some_and(|o| (o.chat, o.id) == (v.chat, v.id));
            same && !h.small
        })
    };

    let sections = (scene.sections.iter())
        .filter(|s| {
            let rect = frames.get(&s.id).copied().unwrap_or(s.rect);
            let renamed = (s.tiled.as_ref()).is_some_and(|t| renamed_in == Some(t.chat as WinId));
            renamed || intersects(section_reach(s, rect), visible)
        })
        .map(|s| match &s.tiled {
            // A chat's section: its outline and folder tab, its edges and gutters (canvas::drag).
            // While it glides it is drawn where the glide is, without its gutters.
            Some(t) => {
                let rect = frames.get(&s.id).copied().unwrap_or(s.rect);
                let gutters = (t.gutters.iter())
                    .filter(|_| rect == s.rect)
                    .map(|g| {
                        let r = g.rect;
                        let beside = g.dir == clerse_protocol::SplitDir::Row;
                        ((r.x - s.rect.x, r.y - s.rect.y, r.w, r.h), beside)
                    })
                    .collect();
                let (id, on) = (s.id, on_section.clone());
                // The section holds the selected chat when one of its windows is not clay.
                let accent = scene
                    .windows
                    .iter()
                    .any(|w| w.section == Some(s.id) && !w.clay);
                let chat = t.chat;
                let title =
                    (held_titles.get(&chat).cloned()).unwrap_or_else(|| s.label.clone().into());
                at(rect)
                    .debug_selector(move || crate::app::ui_map::section_mark(chat))
                    .opacity(stage)
                    .child(
                        ui::section_frame(title, t.state, (rect.w, rect.h))
                            .gutters(gutters)
                            .dim(!accent)
                            .map(|f| {
                                let renamed =
                                    (views.section_field).take_if(|(chat, ..)| *chat == t.chat);
                                match renamed {
                                    Some((_, field, width)) => f.title_field(field, width),
                                    None => f,
                                }
                            })
                            .on_down(move |hit, e, w, cx| on(id, hit, e, w, cx)),
                    )
                    .children(
                        (t.views.iter())
                            .filter(|v| {
                                let away = |f: &crate::canvas::motion::Flying| {
                                    (f.win.chat, f.win.id) == (v.chat, v.id)
                                };
                                !lifted_views(v) && !flying.iter().any(away)
                            })
                            .map(|v| crate::views::window::element(v, s.rect, accent, &mut views)),
                    )
                    .children(crate::views::window::symbols(
                        &t.symbols,
                        (rect.w, rect.h),
                        accent,
                        &views.on,
                    ))
                    .into_any_element()
            }
            None => {
                // The rect is the fill; the label sits above it (17 px head + 9 px gap).
                let r = Rect {
                    y: s.rect.y - SECTION_HEAD,
                    h: s.rect.h + SECTION_HEAD,
                    ..s.rect
                };
                at(r)
                    .opacity(stage)
                    .child(
                        ui::section_with_detail(
                            &s.label,
                            s.count,
                            s.detail.as_deref(),
                            dot_state(s.dot),
                            s.label_inset,
                        )
                        .size_full()
                        .child(ui::section_fill()),
                    )
                    .into_any_element()
            }
        });
    let flying: Vec<AnyElement> = (flying.iter())
        .map(|f| {
            at(f.rect)
                .opacity(f.opacity * stage)
                .child(crate::views::window::ghost(&f.win, (f.rect.w, f.rect.h)))
                .into_any_element()
        })
        .collect();
    let wins = rects
        .iter()
        .filter(|(id, r)| (renamed_in == Some(*id) || intersects(*r, visible)) && !lifted(*id))
        // Cached views: a window nobody notified, of the same size, is not rendered again, only
        // moved to its rect (gpui `layer.rs`): a pan or a drag costs none of them, and a streamed
        // word only its own. Its probes do not run then; its lines use the offsets measured when
        // it last rendered (`LastOffsets`).
        .filter_map(|(id, r)| {
            windows.get(id).map(|e| {
                let look = look.get(id).copied().unwrap_or_default();
                drawn_window(*r, look, window_view(e))
            })
        });

    let rect_of: HashMap<WinId, Rect> = rects.iter().copied().collect();
    let dimmed = |id: WinId| scene.windows.iter().any(|w| w.id == id && w.dimmed);
    // A folded window is its head on a strip: lines meet it at the strip (the routing's "tab
    // height" and "middle of the rect" then land mid-strip). Only the routed rect shrinks, not the
    // obstacle.
    let routed = |id: WinId| -> Option<Rect> {
        let r = *rect_of.get(&id)?;
        let folded = scene.windows.iter().any(|w| w.id == id && w.folded);
        Some(if folded {
            Rect {
                y: r.y + (r.h - FOLD_STRIP).max(0.),
                h: r.h.min(FOLD_STRIP),
                ..r
            }
        } else {
            r
        })
    };
    let jobs: Vec<LineJob> = scene
        .links
        .iter()
        .filter(|l| scene.line_drawn(l) && !lifted(l.from_win) && !lifted(l.to_win))
        .filter_map(|l| {
            Some(LineJob {
                kind: l.kind,
                from_win: l.from_win,
                from_item: l.from_item,
                from_att: l.from_attachment,
                from_rect: routed(l.from_win)?,
                to_rect: routed(l.to_win)?,
                dim: dimmed(l.from_win) || dimmed(l.to_win),
                tone: if scene.windows.iter().any(|w| w.id == l.to_win && w.clay) {
                    BranchTone::Clay
                } else if scene.selected == Some(l.to_win) {
                    BranchTone::Selected
                } else {
                    BranchTone::Rest
                },
            })
        })
        .collect();
    let obstacles: Vec<Rect> = rects.iter().map(|(_, r)| *r).collect();
    // A branch's line runs behind the windows it passes (artifact: the line layer is the
    // camera's first child); every other line runs in free space and ends on a margin icon, so
    // it stays on top.
    let (under, jobs): (Vec<LineJob>, Vec<LineJob>) =
        jobs.into_iter().partition(|j| j.kind == LinkKind::Branch);
    let lines_under = {
        let (anchors, last) = (anchors.clone(), last.clone());
        // Branch lines never reach the router, so a cache of their own per frame costs nothing.
        let cache: RouteCache = Rc::default();
        paint_canvas(
            |_, _, _| {},
            move |b, _, w, _| paint_lines(b, w, &under, &[], &anchors, &last, &cache, stage),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    };
    let (anchors, last, routes) = (anchors.clone(), last.clone(), routes.clone());
    let lines = paint_canvas(
        |_, _, _| {},
        move |b, _, w, _| paint_lines(b, w, &jobs, &obstacles, &anchors, &last, &routes, stage),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    let pan = camera.pan;
    let zoom = camera.zoom;
    // The dot stream: its own layer over the grid and under the world, so windows cover it. No
    // element at all while nothing is lit.
    let stream = (!stream.is_empty()).then(|| {
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .debug_selector(|| "dot-stream".into())
            .child(
                paint_canvas(
                    |_, _, _| {},
                    move |b, _, w, _| {
                        let origin = point(
                            px(pan.x + GRID_PHASE.0 * zoom),
                            px(pan.y + GRID_PHASE.1 * zoom),
                        );
                        paint_stream(w, b.origin + origin, zoom, &stream);
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
    });
    let (sections, wins): (Vec<_>, Vec<_>) = (sections.collect(), wins.collect());
    // Over every window: where what is held would land, and over that, what is held.
    let mark = mark.map(|(r, o)| at(r).opacity(o).child(ui::landing_box()));
    let hand = hand.map(|h| in_hand(h, camera.zoom, windows, &mut views));
    let world = div()
        .absolute()
        .left(px(camera.pan.x))
        .top(px(camera.pan.y))
        .size_full()
        .children(sections)
        .children(flying)
        .child(lines_under)
        .children(wins)
        .child(lines)
        .children(mark)
        .children(hand);
    // The world is laid out at the canvas zoom; the enclosing rem is the chrome's 16 px.
    let inner = div()
        .absolute()
        .left(px(-screen.x))
        .top(px(-screen.y))
        .w(px(screen.x + screen.w))
        .h(px(screen.y + screen.h))
        .children(stream)
        .child(ZoomScope {
            scale: camera.zoom,
            glyphs: Some(glyphs),
            child: Some(world.into_any_element()),
        });
    // Clipped to the canvas rect: nothing in the world paints over the frame or the rail. The
    // inner box keeps window coordinates (origin at the window's corner).
    div()
        .absolute()
        .left(px(screen.x))
        .top(px(screen.y))
        .w(px(screen.w))
        .h(px(screen.h))
        .overflow_hidden()
        .child(inner)
}

/// Window px size as a plain pair.
pub fn size_f(s: Size<Pixels>) -> (f32, f32) {
    (f32::from(s.width), f32::from(s.height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::{Dot, Section};

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    /// C1: every way of zooming (buttons, keys, wheel) ends in `zoom_about`: the page's 20% to 200%,
    /// and at a limit the camera stays put.
    #[test]
    fn zoom_about_keeps_the_pointer_fixed_and_stops_at_the_pages_limits() {
        let at = point(300., 200.);
        let mut cam = Camera {
            pan: point(100., 50.),
            zoom: 1.,
        };
        assert_eq!(cam.zoom_about(2.5, at), 2.);
        assert_eq!((cam.zoom, cam.pan), (2., point(-100., -100.)));
        assert_eq!(cam.zoom_about(2.1, at), 1.);
        assert_eq!(cam.pan, point(-100., -100.));
        cam.zoom_about(0.1, at);
        assert_eq!(cam.zoom, 0.2);
    }

    /// Between two zoom steps the canvas is drawn at the nearest one: panning and zooming hold the
    /// drawn canvas under the pointer, and the camera itself keeps the exact zoom asked for.
    #[test]
    fn pan_and_zoom_hold_what_is_drawn_under_the_pointer() {
        let screen = rect(64., 50., 1536., 950.);
        let start = Camera {
            pan: point(120., -40.),
            zoom: 0.4644,
        };
        let near = |a: (f32, f32), b: (f32, f32)| {
            assert!((a.0 - b.0).hypot(a.1 - b.1) < 0.02, "{a:?} {b:?}");
        };
        let (from, to) = (point(px(300.), px(200.)), point(px(700.), px(150.)));
        let mut cam = start;
        cam.pan_drawn(400., -50.);
        near(
            cam.snapped(screen).world(to),
            start.snapped(screen).world(from),
        );
        assert_eq!(cam.zoom, start.zoom);
        let mut cam = start;
        // Within one step, then across steps to a zoom between two others.
        for zoom in [0.47, 0.5321, 0.8731, 1.234] {
            cam.zoom_drawn_about(zoom, point(300., 200.), screen);
            assert!((cam.zoom - zoom).abs() < 1e-6);
            near(
                cam.snapped(screen).world(from),
                start.snapped(screen).world(from),
            );
        }
    }

    #[test]
    fn a_section_is_built_while_its_label_or_shadow_can_show() {
        let s = Section {
            id: 1,
            label: "Tile".into(),
            count: None,
            detail: None,
            dot: Dot::None,
            label_inset: 0.,
            rect: rect(1000., 1000., 400., 300.),
            tiled: None,
        };
        let reach = |view: Rect| intersects(section_reach(&s, s.rect), view);
        // The view ends 50 px above the box: its label still shows.
        assert!(reach(rect(1000., 0., 400., 950.)));
        // Far off to the left: not built.
        assert!(!reach(rect(0., 1000., 900., 300.)));
        // Gliding into view: its rect is where the glide has got to.
        assert!(intersects(
            section_reach(&s, rect(100., 1000., 400., 300.)),
            rect(0., 1000., 900., 300.)
        ));
    }

    #[test]
    fn quantized_rem_and_zoom_are_strictly_bounded_and_exact_on_snap_stops() {
        let mut distinct = std::collections::HashSet::new();
        for i in 0..=20000 {
            let z = 0.1 + (i as f32) * 0.00015;
            let r = quantize_rem(z * 16.0);
            distinct.insert(r.to_bits());
            assert!((ZOOM_MIN * 16.0 - 1e-4..=ZOOM_MAX * 16.0 + 1e-4).contains(&r));
        }
        // 20%..=200% by whole percents: 181 font-size levels at most, so a glide or a pinch
        // moves the drawn canvas by 1% at a time (owner 2026-12-20: 5% steps visibly jumped).
        assert_eq!(distinct.len(), 181, "finite glyph-cache zoom buckets");
        let step = quantize_zoom(0.876) - quantize_zoom(0.866);
        assert!((step - 0.01).abs() < 1e-5, "one percent apart: {step}");
        // Every percent the bottom bar shows is exact.
        for pct in 20..=200 {
            let z = pct as f32 / 100.0;
            assert!(
                (quantize_zoom(z) - z).abs() < 1e-6,
                "stop {pct}% must be exact: got {}",
                quantize_zoom(z)
            );
        }
        // Snapped camera keeps the screen centre fixed on intermediate glide zooms.
        let screen = rect(64., 50., 1536., 950.);
        let cam = Camera {
            pan: point(120., -40.),
            zoom: 0.8731,
        };
        let snapped = cam.snapped(screen);
        let cx = screen.x + screen.w / 2.;
        let cy = screen.y + screen.h / 2.;
        assert!(
            ((cx - cam.pan.x) / cam.zoom - (cx - snapped.pan.x) / snapped.zoom).abs() < 1e-3
                && ((cy - cam.pan.y) / cam.zoom - (cy - snapped.pan.y) / snapped.zoom).abs() < 1e-3
        );
    }

    /// A view that fades at one place, painted by [`window_view`], and how often it was built.
    struct Faded {
        inner: Entity<Counted>,
        opacity: f32,
    }
    struct Counted(std::rc::Rc<std::cell::Cell<usize>>);
    impl gpui::Render for Counted {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            self.0.set(self.0.get() + 1);
            div().size_full().bg(gpui::black())
        }
    }
    impl gpui::Render for Faded {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let look = crate::canvas::motion::Look {
                opacity: self.opacity,
                ..Default::default()
            };
            drawn_window(rect(0., 0., 10., 10.), look, window_view(&self.inner))
        }
    }

    #[test]
    fn a_moving_zoom_draws_from_pictures_of_one_size() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} {b}");
        // From the larger end of a glide, both ways; at that end from the exact size.
        for ends in [(2., 1.), (1., 2.)] {
            near(1.3 * picture_zoom(1.3, Some(ends), false), 2.);
            assert_eq!(picture_zoom(2., Some(ends), false), 1.);
        }
        assert_eq!(picture_zoom(0.83, Some((0.83, 0.83)), false), 1., "a pan");
        // From no more than twice the size, over a long way too.
        for pct in 20..=100 {
            let drawn = pct as f32 / 100.;
            for ends in [(0.2, 1.), (1., 0.2)] {
                let by = picture_zoom(drawn, Some(ends), false);
                assert!((0.999..2.01).contains(&by), "{pct}%: {by}");
                let halvings = (drawn * by).log2();
                near(halvings, halvings.round());
            }
        }
        // Under the fingers from the next 10%, never the exact size: that is for rest.
        near(0.83 * picture_zoom(0.83, None, true), 0.9);
        near(0.9 * picture_zoom(0.9, None, true), 1.);
        assert_eq!(picture_zoom(0.83, None, false), 1., "at rest");
    }

    /// A card fading in where it stands shows at the opacity of each step, the full one too (it
    /// stayed nearly invisible), and is not built again for that.
    #[gpui::test]
    fn a_fading_window_shows_at_its_opacity_and_is_not_built_again(cx: &mut gpui::TestAppContext) {
        let built = std::rc::Rc::new(std::cell::Cell::new(0));
        let n = built.clone();
        let (view, cx) = cx.add_window_view(|_, cx| Faded {
            inner: cx.new(|_| Counted(n)),
            opacity: 0.1,
        });
        let before = built.get();
        for opacity in [0.5, 1., 1., 0.25] {
            view.update(cx, |v, cx| {
                v.opacity = opacity;
                cx.notify();
            });
            cx.run_until_parked();
            let faded = format!(
                "{:?}",
                gpui::Background::from(gpui::black().opacity(opacity))
            );
            let scene = cx.scene();
            assert!(
                scene.len() == 1 && scene[0].contains(&faded),
                "{faded}: {scene:?}"
            );
        }
        assert_eq!(built.get(), before);
    }
}
