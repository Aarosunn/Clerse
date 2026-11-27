//! The canvas layer (PLAN §3, thin viewport): a world container offset by the pan, laid out
//! inside [`ZoomScope`] so every rem-sized thing scales; sections, windows, then the line layer
//! as the world's last child (it reads this frame's anchor probes in its paint).
//! Swapping the canvas implementation later means replacing this file only.

use std::{cell::RefCell, collections::HashMap, rc::Rc};

use clerse_theme::{components as ui, shapes, tokens::*};
use gpui::{
    AnyElement, App, Bounds, ElementId, Entity, GlobalElementId, IntoElement, LayoutId, Pixels,
    Point, Size, Window, canvas as paint_canvas, div, point, prelude::*, px,
};

use super::window::{Anchor, Anchors, ThreadWindow};
use crate::route::{LinkSpec, Point as RPoint, exits_left, route};
use crate::scene::{LinkKind, Rect, Scene, WinId};

/// Pan (screen px of world origin) and zoom (1.0 = the mockups' natural size).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub pan: Point<f32>,
    pub zoom: f32,
}

impl Camera {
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

pub fn intersects(a: Rect, b: Rect) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
}

/// Where each drawn window sits: its rect, or the union of its stack (keyed by the front window).
/// Back members of a stack and hidden windows are absent.
pub fn drawn_rects(scene: &Scene, hidden: &std::collections::HashSet<WinId>) -> Vec<(WinId, Rect)> {
    let mut out: Vec<(WinId, Rect)> = vec![];
    for (i, w) in scene.windows.iter().enumerate() {
        if hidden.contains(&w.id) {
            continue;
        }
        if let Some(s) = w.stack {
            let later = scene.windows[i + 1..].iter().any(|o| o.stack == Some(s));
            if later {
                continue;
            }
            let r = scene
                .windows
                .iter()
                .filter(|o| o.stack == Some(s))
                .fold(w.rect, |acc, o| union(acc, o.rect));
            out.push((w.id, r));
        } else {
            out.push((w.id, w.rect));
        }
    }
    out
}

// ---------------------------------------------------------------- ZoomScope

/// Lays out, prepaints and paints its child with an overridden rem size (`16px * zoom`).
/// `with_rem_size` debug-asserts it runs inside element phases, so it can't go in `render`.
struct ZoomScope {
    rem: Pixels,
    child: Option<AnyElement>,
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
        let id = window.with_rem_size(Some(self.rem), |w| child.request_layout(w, cx));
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
        window.with_rem_size(Some(self.rem), |w| child.prepaint(w, cx));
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
        window.with_rem_size(Some(self.rem), |w| child.paint(w, cx));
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
}

/// Last measured anchor offset from its window's top (world units), for the culled/LOD fallback.
pub type LastOffsets = Rc<RefCell<HashMap<Anchor, f32>>>;

fn paint_lines(
    bounds: Bounds<Pixels>,
    window: &mut Window,
    jobs: &[LineJob],
    obstacles: &[Rect],
    anchors: &Anchors,
    last: &LastOffsets,
) {
    let z = f32::from(window.rem_size()) / 16.;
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
            let y = match a.get(&key) {
                Some(b) => {
                    let raw = match j.kind {
                        LinkKind::Branch => b.center().y,
                        LinkKind::Attachment => b.center().y,
                    };
                    // An anchor scrolled out of view sticks to the visible body's edge.
                    let raw = match a.get(&Anchor::Body(j.from_win)) {
                        Some(body) => {
                            raw.clamp(body.top() + px(4. * z), body.bottom() - px(4. * z))
                        }
                        None => raw,
                    };
                    let y = (f32::from(raw) - oy) / z;
                    last.insert(key, y - j.from_rect.y);
                    y
                }
                // Anchor fallback (PLAN §3): culled or LOD window has no probes.
                None => match last.get(&key) {
                    Some(d) => j.from_rect.y + d,
                    None => j.from_rect.y + j.from_rect.h / 2.,
                },
            };
            // The line leaves from the window edge facing its gutter.
            let x = if exits_left(&j.from_rect, &j.to_rect) {
                j.from_rect.x
            } else {
                j.from_rect.x + j.from_rect.w
            };
            LinkSpec {
                from: RPoint { x, y },
                from_win: j.from_rect,
                to_win: j.to_rect,
            }
        })
        .collect();
    for (j, pts) in jobs.iter().zip(route(&specs, obstacles)) {
        let screen: Vec<Point<Pixels>> = pts
            .iter()
            .map(|p| point(px(ox + p.x * z), px(oy + p.y * z)))
            .collect();
        let (w, c) = match j.kind {
            LinkKind::Attachment => (LINE_ATTACHMENT_WIDTH, LINE_ATTACHMENT),
            LinkKind::Branch => (LINE_BRANCH_WIDTH, LINE_BRANCH),
        };
        shapes::paint_boxy_line(window, &screen, px(10. * z), px(w * z), color(c));
    }
}

// ---------------------------------------------------------------- world

/// Everything the canvas draws, borrowed from the workbench for one render.
pub struct World<'a> {
    pub scene: &'a Scene,
    pub hidden: &'a std::collections::HashSet<WinId>,
    pub windows: &'a HashMap<WinId, Entity<ThreadWindow>>,
    pub anchors: &'a Anchors,
    pub last: &'a LastOffsets,
    /// The canvas area on screen (window px), for culling.
    pub screen: Rect,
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

/// The zoomed, panned world: sections, windows (culled), lines.
pub fn canvas(world: World, camera: Camera) -> impl IntoElement {
    let World {
        scene,
        hidden,
        windows,
        anchors,
        last,
        screen,
    } = world;
    let visible = camera.visible(screen);
    let rects = drawn_rects(scene, hidden);

    let sections = scene.sections.iter().map(|s| {
        // The rect is the fill; the label sits above it (17 px head + 9 px gap).
        let r = Rect {
            y: s.rect.y - 26.,
            h: s.rect.h + 26.,
            ..s.rect
        };
        at(r).child(
            ui::section_with_detail(&s.label, s.count, s.detail.as_deref())
                .size_full()
                .child(ui::section_fill()),
        )
    });
    let wins = rects
        .iter()
        .filter(|(_, r)| intersects(*r, visible))
        .filter_map(|(id, r)| windows.get(id).map(|e| at(*r).child(e.clone())));

    let rect_of: HashMap<WinId, Rect> = rects.iter().copied().collect();
    let jobs: Vec<LineJob> = scene
        .links
        .iter()
        .filter_map(|l| {
            Some(LineJob {
                kind: l.kind,
                from_win: l.from_win,
                from_item: l.from_item,
                from_att: l.from_attachment,
                from_rect: *rect_of.get(&l.from_win)?,
                to_rect: *rect_of.get(&l.to_win)?,
            })
        })
        .collect();
    let obstacles: Vec<Rect> = rects.iter().map(|(_, r)| *r).collect();
    let (anchors, last) = (anchors.clone(), last.clone());
    let lines = paint_canvas(
        |_, _, _| {},
        move |b, _, w, _| paint_lines(b, w, &jobs, &obstacles, &anchors, &last),
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();

    // ponytail: the theme Frame paints a fixed dot grid; this repaints the canvas with a grid that
    // follows pan and zoom. Drop it once `Frame` takes a grid origin and scale.
    let pan = camera.pan;
    let zoom = camera.zoom;
    let grid = paint_canvas(
        |_, _, _| {},
        move |b, _, w, _| {
            let r = Bounds::new(
                point(px(screen.x), px(screen.y)),
                gpui::size(px(screen.w), px(screen.h)),
            );
            w.paint_quad(gpui::fill(r, color(CANVAS)));
            // canvas-1 phase: dots at world (71.75 + 24n, 17.75 + 24n).
            let origin = point(px(pan.x + 71.75 * zoom), px(pan.y + 17.75 * zoom));
            shapes::paint_dot_grid(w, r, b.origin + origin, zoom, color(CANVAS_DOT));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full();
    let world = div()
        .absolute()
        .left(px(camera.pan.x))
        .top(px(camera.pan.y))
        .size_full()
        .children(sections)
        .children(wins)
        .child(lines);
    div().absolute().size_full().child(grid).child(ZoomScope {
        rem: px(16. * camera.zoom),
        child: Some(world.into_any_element()),
    })
}

/// Window px size as a plain pair.
pub fn size_f(s: Size<Pixels>) -> (f32, f32) {
    (f32::from(s.width), f32::from(s.height))
}
