//! The canvas layer (ADR 0002).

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
use crate::canvas::room::Beside;
use crate::canvas::scene::{LinkKind, Rect, Scene, SectionId, WinId};
use crate::chat::stream::Lit;
use crate::chat::window::{Anchor, Anchors, ThreadWindow};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub pan: Point<f32>,
    pub zoom: f32,
}

/// To whole percents: gpui (`TextSystem::raster_bounds`) keeps every font size it ever drew, so
/// there must be few (ADR 0002).
pub fn quantize_rem(rem_px: f32) -> f32 {
    const PCT_PX: f32 = 16. / 100.;
    let pct = (rem_px / PCT_PX)
        .round()
        .clamp(ZOOM_MIN * 100., ZOOM_MAX * 100.);
    pct * PCT_PX
}

pub fn quantize_zoom(zoom: f32) -> f32 {
    quantize_rem(zoom * 16.0) / 16.0
}

const NESTED_MIN: f32 = 5.;

pub fn nested_zoom(scale: f32) -> f32 {
    (scale * 100.).round().clamp(NESTED_MIN, ZOOM_MAX * 100.) / 100.
}

impl Camera {
    pub fn zoom_about(&mut self, zoom: f32, at: Point<f32>) -> f32 {
        let zoom = zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        let ratio = zoom / self.zoom;
        let pan = self.pan;
        self.pan = point(at.x - (at.x - pan.x) * ratio, at.y - (at.y - pan.y) * ratio);
        self.zoom = zoom;
        ratio
    }
    pub fn zoom_drawn_about(&mut self, zoom: f32, at: Point<f32>, screen: Rect) {
        let mut cam = self.snapped(screen);
        cam.zoom_about(quantize_zoom(zoom), at);
        cam.zoom_about(zoom, centre(screen));
        *self = cam;
    }
    pub fn pan_drawn(&mut self, dx: f32, dy: f32) {
        let ratio = self.zoom / quantize_zoom(self.zoom);
        self.pan.x += dx * ratio;
        self.pan.y += dy * ratio;
    }
    pub fn snapped(self, screen: Rect) -> Camera {
        let zoom = quantize_zoom(self.zoom);
        let mut cam = self;
        if (zoom - self.zoom).abs() >= 1e-6 {
            cam.zoom_about(zoom, centre(screen));
        }
        cam
    }
    pub fn world(&self, p: Point<Pixels>) -> (f32, f32) {
        (
            (f32::from(p.x) - self.pan.x) / self.zoom,
            (f32::from(p.y) - self.pan.y) / self.zoom,
        )
    }
    pub fn world_rect(&self, b: Bounds<Pixels>) -> Rect {
        let (x, y) = self.world(b.origin);
        Rect {
            x,
            y,
            w: f32::from(b.size.width) / self.zoom,
            h: f32::from(b.size.height) / self.zoom,
        }
    }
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

pub fn section_reach(s: &crate::canvas::scene::Section, rect: Rect) -> Rect {
    let pad = |r: Rect| Rect {
        x: r.x - 20.,
        y: r.y - 60.,
        w: r.w + 40.,
        h: r.h + 80.,
    };
    let views = s.tiled.iter().flat_map(|t| &t.views).map(|v| {
        let r = super::select::union(v.frame, v.tab());
        pad(Rect {
            x: r.x + rect.x - s.rect.x,
            y: r.y + rect.y - s.rect.y,
            ..r
        })
    });
    views.fold(pad(rect), super::select::union)
}

/// The size of the glyph pictures over the `drawn` zoom's (`with_glyph_zoom`,
/// `crates/vendor/gpui-0.3/gpui/src/layer.rs`). One scaled to under half loses parts of its strokes. `glide`:
/// its ends. At rest: 1.
pub(crate) fn picture_zoom(drawn: f32, glide: Option<(f32, f32)>, by_hand: bool) -> f32 {
    let pictures = match glide {
        Some((from, to)) => {
            let mut size = quantize_zoom(from).max(quantize_zoom(to));
            while size / 2. > drawn + 0.001 {
                size /= 2.;
            }
            size
        }
        None if by_hand && drawn < 1. => ((drawn * 10. + 0.001).floor() + 1.) / 10.,
        // As far apart as a layer may be scaled (`SCALES` in gpui's `layer.rs`): more often would
        // render the windows for the pictures alone.
        None if by_hand => (((drawn.log2() * 5. + 0.001).floor() + 1.) / 5.).exp2(),
        None => drawn,
    };
    if (pictures - drawn).abs() < 0.001 {
        1.
    } else {
        pictures / drawn
    }
}

pub fn scale_of(window: &Window) -> f32 {
    f32::from(window.rem_size()) / 16.
}

pub struct ZoomScope {
    pub scale: f32,
    pub glyphs: Option<f32>,
    pub child: Option<AnyElement>,
}

impl ZoomScope {
    fn rem(&self, window: &Window) -> Pixels {
        px(16. * nested_zoom(scale_of(window) * self.scale))
    }

    fn with_glyphs<R>(&self, window: &mut Window, f: impl FnOnce(&mut Window) -> R) -> R {
        let zoom = self.glyphs.unwrap_or_else(|| {
            let (around, outer) = (scale_of(window), window.glyph_zoom());
            if outer == 1. {
                return 1.;
            }
            nested_zoom(around * outer * self.scale) / nested_zoom(around * self.scale)
        });
        window.with_glyph_zoom(zoom, f)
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
        let id = self.with_glyphs(window, |w| {
            w.with_rem_size(Some(rem), |w| child.request_layout(w, cx))
        });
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

#[derive(Clone, Copy)]
struct LineJob {
    kind: LinkKind,
    from_win: WinId,
    to_win: WinId,
    from_rect: Rect,
    to_rect: Rect,
    dim: bool,
    tone: BranchTone,
}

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

pub type LastOffsets = Rc<RefCell<HashMap<Anchor, f32>>>;

pub type RouteCache = Rc<RefCell<Option<(Vec<LinkSpec>, Vec<Rect>, Vec<Vec<RPoint>>)>>>;

#[derive(Clone)]
struct Probed {
    anchors: Anchors,
    last: LastOffsets,
}

fn paint_lines(
    bounds: Bounds<Pixels>,
    window: &mut Window,
    jobs: &[LineJob],
    obstacles: &[Rect],
    probed: &Probed,
    cache: &RouteCache,
    stage: f32,
) {
    let z = scale_of(window);
    let (ox, oy) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let a = probed.anchors.borrow();
    let mut last = probed.last.borrow_mut();
    let specs: Vec<LinkSpec> = jobs
        .iter()
        .map(|j| {
            let key = Anchor::Line(j.from_win, j.to_win);
            let left = exits_left(&j.from_rect, &j.to_rect);
            let x = if left {
                j.from_rect.x
            } else {
                j.from_rect.x + j.from_rect.w
            };
            let y = match a.get(&key) {
                Some(b) => {
                    // Not `clamp`: a body shorter than the margin would panic.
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
        let branch = j.kind == LinkKind::Branch;
        let (w, r, c) = if branch {
            (LINE_BRANCH_WIDTH, LINE_BRANCH_RADIUS, j.tone.colour())
        } else {
            (VIEWER_LINK_WIDTH, VIEWER_LINK_RADIUS, VIEW_LINK_ON)
        };
        let c = if stage < 1. {
            color(c).opacity(stage)
        } else if j.dim {
            color(c).opacity(STAGE_OPACITY)
        } else {
            color(c)
        };
        shapes::paint_boxy_line(window, &screen, px(r * z), px(w * z), c);
        if !branch {
            for end in [screen.first(), screen.last()].into_iter().flatten() {
                shapes::paint_dot(window, *end, px((VIEWER_LINK_DOT * z).max(2.)), c);
            }
        }
    }
}

pub struct World<'a> {
    pub scene: &'a Scene,
    pub windows: &'a HashMap<WinId, Entity<ThreadWindow>>,
    pub anchors: &'a Anchors,
    pub last: &'a LastOffsets,
    pub routes: &'a RouteCache,
    pub rects: &'a [(WinId, Rect)],
    pub look: &'a HashMap<WinId, crate::canvas::motion::Look>,
    pub frames: &'a HashMap<SectionId, Rect>,
    pub tiles: &'a HashMap<crate::canvas::motion::Key, (Rect, f32)>,
    pub flying: &'a [crate::canvas::motion::Flying],
    pub screen: Rect,
    pub stage: f32,
    pub stream: Vec<Lit>,
    pub on_section: SectionPress,
    pub views: crate::views::window::Parts,
    pub hand: Option<crate::canvas::carrying::InHand>,
    pub mark: Option<(Rect, f32)>,
    pub renamed_in: Option<WinId>,
    pub glyphs: f32,
    pub held_titles: HashMap<clerse_protocol::NodeId, gpui::SharedString>,
    pub beside: &'a [Beside],
}

pub type SectionPress =
    Rc<dyn Fn(SectionId, ui::SectionHit, &gpui::MouseDownEvent, &mut Window, &mut App)>;

const SECTION_HEAD: f32 = 26.;
pub const GRID_PHASE: (f32, f32) = (
    clerse_theme::tokens::RAIL_WIDTH + 12.,
    clerse_theme::tokens::FRAME_TOP + 12.,
);

fn paint_stream(window: &mut Window, origin: Point<Pixels>, zoom: f32, lit: &[Lit]) {
    let Some(step) = shapes::dot_step(zoom) else {
        return;
    };
    let brick = gpui::rgb(BRICK);
    for c in lit {
        let d = ((STREAM_DOT_MIN + (STREAM_DOT_MAX - STREAM_DOT_MIN) * c.glow) * zoom).max(1.);
        let colour = gpui::Rgba {
            a: STREAM_ALPHA * c.glow.powf(0.7),
            ..brick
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

fn at(r: Rect) -> gpui::Div {
    placed(div(), r)
}

fn placed<S: Styled>(s: S, r: Rect) -> S {
    s.absolute().left(u(r.x)).top(u(r.y)).w(u(r.w)).h(u(r.h))
}

fn window_view<V: gpui::Render>(e: &Entity<V>) -> AnyElement {
    let whole = StyleRefinement::default().size_full();
    AnyView::from(e.clone()).cached(whole).into_any_element()
}

fn drawn_window<V: gpui::Render>(
    r: Rect,
    look: crate::canvas::motion::Look,
    e: &Entity<V>,
) -> AnyElement {
    if look.opacity >= 1. && look.full.is_none() && look.clip.is_none() {
        let there = placed(StyleRefinement::default(), r);
        return AnyView::from(e.clone()).cached(there).into_any_element();
    }
    let view = window_view(e);
    let win = at(r).when(look.opacity < 1., |d| d.opacity(look.opacity));
    if let Some((w, h)) = look.full {
        let whole = div().absolute().top_0().left_0().w(u(w)).h(u(h));
        return (win.overflow_hidden())
            .child(whole.child(view))
            .into_any_element();
    }
    let Some(bottom) = look.clip else {
        return win.child(view).into_any_element();
    };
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
        .into_any_element()
}

/// gpui draws nothing scaled: it is laid out anew at its scale, in whole percents, and its boxes
/// make up for the rounding.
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
        crate::views::window::element(&v, (v.tile(), 1.), whole, true, views)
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
    .when(h.pose.opacity < 1., |d| d.opacity(h.pose.opacity))
    .when(!h.small, |d| d.on_scroll(|_, _, cx| cx.stop_propagation()))
    .child(ZoomScope {
        scale: s,
        glyphs: None,
        child: Some(inside.into_any_element()),
    })
}

pub fn canvas(world: World, camera: Camera, cx: &App) -> AnyElement {
    let World {
        scene,
        windows,
        anchors,
        last,
        routes,
        rects,
        look,
        frames,
        tiles,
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
        beside,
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

    let dim = |s: SectionId| (scene.windows.iter()).all(|w| w.section != Some(s) || w.clay);
    let picked = (scene.windows.iter()).find(|w| Some(w.id) == scene.selected);
    let agent_of = |s: SectionId, chat: clerse_protocol::NodeId| {
        if scene.views_lit {
            return ui::AgentLook::Claude;
        }
        let id = (picked.filter(|w| w.section == Some(s))).map_or(chat as WinId, |w| w.id);
        (windows.get(&id)).map_or(ui::AgentLook::Claude, |w| w.read(cx).shown_agent())
    };
    let title_of = |s: &crate::canvas::scene::Section, chat| -> gpui::SharedString {
        (held_titles.get(&chat).cloned()).unwrap_or_else(|| s.label.clone())
    };
    let typed = (views.section_field.as_ref())
        .map(|(chat, field, room)| (*chat, field.text().clone(), *room));
    let beside_of = |id: SectionId| {
        let own = move |b: &&Beside| {
            (scene.windows.iter()).any(|w| w.id == b.win && w.section == Some(id))
        };
        beside.iter().filter(own)
    };
    let sections = (scene.sections.iter())
        .filter(|s| {
            let rect = frames.get(&s.id).copied().unwrap_or(s.rect);
            let renamed = (s.tiled.as_ref()).is_some_and(|t| renamed_in == Some(t.chat as WinId));
            let reach = section_reach(s, rect);
            let reach = match beside_of(s.id).next() {
                Some(_) => Rect {
                    x: reach.x - LEFT_POPUP_W,
                    w: reach.w + LEFT_POPUP_W,
                    ..reach
                },
                None => reach,
            };
            renamed || intersects(reach, visible)
        })
        .map(|s| match &s.tiled {
            Some(t) => {
                let rect = frames.get(&s.id).copied().unwrap_or(s.rect);
                let chat = t.chat;
                let accent = !dim(s.id);
                at(rect)
                    .debug_selector(move || crate::app::ui_map::section_mark(chat))
                    .opacity(stage)
                    .child(
                        ui::section_frame(title_of(s, chat), t.state, (rect.w, rect.h))
                            .id(("section", s.id as u64))
                            .agent(agent_of(s.id, chat))
                            .dim(!accent)
                            .plain(t.alone.is_some())
                            .pinned(t.pinned)
                            .outside(
                                (beside_of(s.id))
                                    .map(|b| b.outside.clone().seen_from((rect.x, rect.y)))
                                    .collect(),
                            )
                            .map(|f| {
                                let renamed =
                                    (views.section_field).take_if(|(chat, ..)| *chat == t.chat);
                                match renamed {
                                    Some((_, field, width)) => f.title_field(field, width),
                                    None => f,
                                }
                            }),
                    )
                    .children(
                        (t.views.iter())
                            .filter(|v| {
                                let away = |f: &crate::canvas::motion::Flying| {
                                    (f.win.chat, f.win.id) == (v.chat, v.id)
                                };
                                !lifted_views(v) && !flying.iter().any(away)
                            })
                            .map(|v| {
                                let key = crate::canvas::motion::place(v);
                                let tile = tiles.get(&key).copied().unwrap_or((v.tile(), 1.));
                                crate::views::window::element(v, tile, rect, accent, &mut views)
                            }),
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
                let r = Rect {
                    y: s.rect.y - SECTION_HEAD,
                    h: s.rect.h + SECTION_HEAD,
                    ..s.rect
                };
                at(r)
                    .opacity(stage)
                    .child(ui::lane(
                        ("lane", s.id as u64),
                        ui::Lane {
                            label: s.label.clone(),
                            count: s.count,
                            size: (r.w, r.h),
                        },
                    ))
                    .into_any_element()
            }
        });
    let (held, grips): (Vec<_>, Vec<_>) = (scene.sections.iter())
        .filter_map(|s| {
            let t = s.tiled.as_ref()?;
            let rect = frames.get(&s.id).copied().unwrap_or(s.rect);
            if !intersects(section_reach(s, rect), visible) {
                return None;
            }
            let gutters = (t.gutters.iter())
                .filter(|_| rect == s.rect)
                .map(|g| {
                    let r = g.rect;
                    let beside = g.dir == clerse_protocol::SplitDir::Row;
                    ((r.x - s.rect.x, r.y - s.rect.y, r.w, r.h), beside)
                })
                .collect();
            let tiles = (scene.windows.iter())
                .filter(|w| w.section == Some(s.id) && rect == s.rect)
                .map(|w| (w.rect.x - rect.x, w.rect.y - rect.y, w.rect.w, w.rect.h))
                .collect();
            let name = match &typed {
                Some((chat, text, room)) if *chat == t.chat => ui::SectionName::Typed {
                    text: text.clone(),
                    room: *room,
                },
                _ => ui::SectionName::Title(title_of(s, t.chat)),
            };
            let head = ui::SectionHead {
                name,
                dim: dim(s.id),
                has_pin: t.pinned.is_some(),
            };
            let grips = ui::SectionGrips {
                chat: t.chat,
                rect: (rect.x, rect.y, rect.w, rect.h),
                gutters,
                tiles,
                head,
            };
            Some((s.id, grips))
        })
        .unzip();
    let grips = (!grips.is_empty()).then(|| {
        let in_sections = scene.windows.iter().filter(|w| w.section.is_some());
        let shown: Vec<_> = in_sections
            .filter_map(|w| windows.get(&w.id).cloned())
            .collect();
        ui::section_grips(
            grips,
            crate::app::ui_map::section_mark,
            move |cx| {
                shown
                    .iter()
                    .flat_map(|w| w.read(cx).shown_thumbs())
                    .collect()
            },
            move |i, hit, e, w, cx| on_section(held[i], hit, e, w, cx),
        )
    });
    let flying: Vec<AnyElement> = (flying.iter())
        .map(|f| {
            at(f.rect)
                .opacity(f.opacity * stage)
                .child(crate::views::window::ghost(&f.win, (f.rect.w, f.rect.h)))
                .into_any_element()
        })
        .collect();
    let in_section = |id: WinId| (scene.windows.iter()).any(|w| w.id == id && w.section.is_some());
    let (tiled, loose): (Vec<_>, Vec<_>) = (rects.iter()).partition(|(id, _)| in_section(*id));
    let wins = |of: Vec<&(WinId, Rect)>| -> Vec<AnyElement> {
        of.into_iter()
            .filter(|(id, r)| (renamed_in == Some(*id) || intersects(*r, visible)) && !lifted(*id))
            .filter_map(|(id, r)| {
                windows.get(id).map(|e| {
                    let look = look.get(id).copied().unwrap_or_default();
                    drawn_window(*r, look, e)
                })
            })
            .collect()
    };

    let rect_of: HashMap<WinId, Rect> = rects.iter().copied().collect();
    let dimmed = |id: WinId| scene.windows.iter().any(|w| w.id == id && w.dimmed);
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
                to_win: l.to_win,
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
    let (under, jobs): (Vec<LineJob>, Vec<LineJob>) =
        jobs.into_iter().partition(|j| j.kind == LinkKind::Branch);
    let probed = Probed {
        anchors: anchors.clone(),
        last: last.clone(),
    };
    let lines_under = {
        let probed = probed.clone();
        let cache: RouteCache = Rc::default();
        paint_canvas(
            |_, _, _| {},
            move |b, _, w, _| paint_lines(b, w, &under, &[], &probed, &cache, stage),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    };
    let routes = routes.clone();
    let lines = paint_canvas(
        |_, _, _| {},
        move |b, _, w, _| paint_lines(b, w, &jobs, &obstacles, &probed, &routes, stage),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    let pan = camera.pan;
    let zoom = camera.zoom;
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
    let sections: Vec<_> = sections.collect();
    let (tiled, loose) = (wins(tiled), wins(loose));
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
        .children(tiled)
        .children(grips)
        .children(loose)
        .child(lines)
        .children(mark)
        .children(hand);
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
    div()
        .absolute()
        .left(px(screen.x))
        .top(px(screen.y))
        .w(px(screen.w))
        .h(px(screen.h))
        .overflow_hidden()
        .child(inner)
        .into_any_element()
}

pub fn size_f(s: Size<Pixels>) -> (f32, f32) {
    (f32::from(s.width), f32::from(s.height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::scene::Section;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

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
            rect: rect(1000., 1000., 400., 300.),
            tiled: None,
        };
        let reach = |view: Rect| intersects(section_reach(&s, s.rect), view);
        assert!(reach(rect(1000., 0., 400., 950.)));
        assert!(!reach(rect(0., 1000., 900., 300.)));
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
        assert_eq!(distinct.len(), 181, "finite glyph-cache zoom buckets");
        let step = quantize_zoom(0.876) - quantize_zoom(0.866);
        assert!((step - 0.01).abs() < 1e-5, "one percent apart: {step}");
        for pct in 20..=200 {
            let z = pct as f32 / 100.0;
            assert!(
                (quantize_zoom(z) - z).abs() < 1e-6,
                "stop {pct}% must be exact: got {}",
                quantize_zoom(z)
            );
        }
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

    struct Faded {
        inner: Entity<Counted>,
        opacity: f32,
    }
    struct Counted(std::rc::Rc<std::cell::Cell<usize>>);
    fn ink() -> gpui::Hsla {
        clerse_theme::tokens::color(clerse_theme::tokens::TEXT)
    }
    impl gpui::Render for Counted {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            self.0.set(self.0.get() + 1);
            div()
                .size_full()
                .bg(clerse_theme::tokens::color(clerse_theme::tokens::TEXT))
        }
    }
    impl gpui::Render for Faded {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let look = crate::canvas::motion::Look {
                opacity: self.opacity,
                ..Default::default()
            };
            drawn_window(rect(0., 0., 10., 10.), look, &self.inner)
        }
    }

    #[test]
    fn a_moving_zoom_draws_from_pictures_of_one_size() {
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-4, "{a} {b}");
        for ends in [(2., 1.), (1., 2.)] {
            near(1.3 * picture_zoom(1.3, Some(ends), false), 2.);
            assert_eq!(picture_zoom(2., Some(ends), false), 1.);
        }
        assert_eq!(picture_zoom(0.83, Some((0.83, 0.83)), false), 1., "a pan");
        for pct in 20..=100 {
            let drawn = pct as f32 / 100.;
            for ends in [(0.2, 1.), (1., 0.2)] {
                let by = picture_zoom(drawn, Some(ends), false);
                assert!((0.999..2.01).contains(&by), "{pct}%: {by}");
                assert!(
                    by != 1. || drawn == 1.,
                    "{pct}% on the way: laid out as at rest"
                );
                let halvings = (drawn * by).log2();
                near(halvings, halvings.round());
            }
        }
        near(0.83 * picture_zoom(0.83, None, true), 0.9);
        near(0.9 * picture_zoom(0.9, None, true), 1.);
        near(1.6 * picture_zoom(1.6, None, true), 0.8f32.exp2());
        near(2. * picture_zoom(2., None, true), 1.2f32.exp2());
        assert_eq!(picture_zoom(0.83, None, false), 1., "at rest");
    }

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
            let faded = format!("{:?}", gpui::Background::from(ink().opacity(opacity)));
            let scene = cx.scene();
            assert!(
                scene.len() == 1 && scene[0].contains(&faded),
                "{faded}: {scene:?}"
            );
        }
        assert_eq!(built.get(), before);
    }
}
