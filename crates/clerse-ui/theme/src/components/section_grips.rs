use super::section::{PIN_BOX, SectionHead, SectionName, TITLE_X};
use super::*;
use gpui::{
    App, Bounds, CursorStyle, DispatchPhase, Hitbox, HitboxBehavior, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, RenderOnce, Styled, Window, canvas, fill, point,
    px, size,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionHit {
    Title,
    Pin,
    Edge(HitZone),
    Gutter(usize),
}

pub type GutterSpec = ((f32, f32, f32, f32), bool);

pub struct SectionGrips {
    pub chat: i64,
    pub rect: (f32, f32, f32, f32),
    pub gutters: Vec<GutterSpec>,
    pub tiles: Vec<(f32, f32, f32, f32)>,
    pub head: SectionHead,
}

type Thumbs = Box<dyn Fn(&App) -> Vec<Hitbox>>;
type OnDown = Box<dyn Fn(usize, SectionHit, &MouseDownEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Grips {
    sections: Vec<SectionGrips>,
    name: fn(i64) -> String,
    thumbs: Thumbs,
    on_down: OnDown,
}

pub fn section_grips(
    sections: Vec<SectionGrips>,
    name: fn(i64) -> String,
    thumbs: impl Fn(&App) -> Vec<Hitbox> + 'static,
    on_down: impl Fn(usize, SectionHit, &MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Grips {
    Grips {
        sections,
        name,
        thumbs: Box::new(thumbs),
        on_down: Box::new(on_down),
    }
}

struct Grip {
    section: usize,
    named: bool,
    hit: SectionHit,
    cursor: CursorStyle,
    hitbox: Hitbox,
}

impl Grip {
    fn name(&self) -> String {
        match self.hit {
            SectionHit::Title => "section-head".into(),
            SectionHit::Pin => "section-pin".into(),
            SectionHit::Edge(zone) => format!("section-{zone:?}"),
            SectionHit::Gutter(i) => format!("gutter-{i}"),
        }
    }
}

struct Placed {
    grips: Vec<Grip>,
    thumbs: Vec<Hitbox>,
}

impl Placed {
    fn under_pointer(&self, window: &Window) -> Option<&Grip> {
        match self.thumbs.iter().any(|t| t.is_hovered(window)) {
            true => None,
            false => (self.grips.iter()).rfind(|g| g.hitbox.is_hovered(window)),
        }
    }

    fn gutter_under(&self, window: &Window) -> Option<(usize, usize)> {
        let g = self.under_pointer(window)?;
        match g.hit {
            SectionHit::Gutter(i) => Some((g.section, i)),
            _ => None,
        }
    }
}

type Place = (bool, SectionHit, CursorStyle, Bounds<f32>);

impl SectionGrips {
    fn edges(&self, k: f32) -> impl Iterator<Item = Place> {
        let (_, _, w, h) = self.rect;
        let gutters = self
            .gutters
            .iter()
            .enumerate()
            .map(move |(i, &(r, beside))| {
                let cursor = match beside {
                    true => CursorStyle::ResizeColumn,
                    false => CursorStyle::ResizeRow,
                };
                (
                    true,
                    SectionHit::Gutter(i),
                    cursor,
                    gutter_rect(r, beside, k),
                )
            });
        let last = (self.tiles.iter())
            .flat_map(move |&tile| last_tile_rects(tile, (w, h), k))
            .map(|at| (false, at));
        let own = HandleSpec::SECTION.rects((w, h), k).map(|at| (true, at));
        let edges =
            (last.chain(own)).map(|(named, (z, at))| (named, SectionHit::Edge(z), z.cursor(), at));
        gutters.chain(edges)
    }

    fn tab(&self, k: f32, window: &Window, cx: &App) -> [Option<Place>; 2] {
        let head = &self.head;
        let name_end = head.name_end(self.rect.2, window, cx);
        let from = |x: f32, w: f32| {
            Bounds::new(point(x * k, -SECTION_TAB * k), size(w * k, SECTION_TAB * k))
        };
        let title = matches!(head.name, SectionName::Title(_)).then(|| {
            let at = from(TITLE_X, name_end - TITLE_X);
            (true, SectionHit::Title, HitZone::Head.cursor(), at)
        });
        let pin = head.has_pin.then(|| {
            let at = from(name_end, PIN_BOX);
            (true, SectionHit::Pin, CursorStyle::PointingHand, at)
        });
        [title, pin]
    }

    fn bounds(&self, k: f32, origin: Point<Pixels>) -> Bounds<Pixels> {
        let (x, y, w, h) = self.rect;
        Bounds::new(
            origin + point(px(x * k), px(y * k)),
            size(px(w * k), px(h * k)),
        )
    }
}

fn paint_gutter_bar(gutter: Bounds<Pixels>, beside: bool, k: f32, window: &mut Window) {
    let (thick, long) = (px(3. * k), px(44. * k));
    let bar = match beside {
        true => size(thick, long),
        false => size(long, thick),
    };
    let at = Bounds::centered_at(gutter.center(), bar);
    window.paint_quad(fill(at, color(GUTTER_BAR)).corner_radii(px(3. * k)));
}

impl RenderOnce for Grips {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Grips {
            sections,
            name,
            thumbs,
            on_down,
        } = self;
        let sections = Rc::new(sections);
        let placed = sections.clone();
        let place = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let k = f32::from(window.rem_size()) / 16.;
            let most = |s: &SectionGrips| s.gutters.len() + 3 * s.tiles.len() + 5;
            let mut grips = Vec::with_capacity(placed.iter().map(most).sum());
            let mut put = |section, (named, hit, cursor, at): Place, window: &mut Window| {
                let s: &SectionGrips = &placed[section];
                let (origin, at) = (s.bounds(k, bounds.origin).origin, at.map(px));
                let at = Bounds::new(origin + at.origin, at.size);
                grips.push(Grip {
                    section,
                    named,
                    hit,
                    cursor,
                    hitbox: window.insert_hitbox(at, HitboxBehavior::Normal),
                });
            };
            for (i, s) in placed.iter().enumerate() {
                s.edges(k).for_each(|place| put(i, place, window));
            }
            for (i, s) in placed.iter().enumerate() {
                for place in s.tab(k, window, cx).into_iter().flatten() {
                    put(i, place, window);
                }
            }
            Placed {
                grips,
                thumbs: thumbs(cx),
            }
        };
        let paint =
            move |bounds: Bounds<Pixels>, placed: Placed, window: &mut Window, _: &mut App| {
                let k = f32::from(window.rem_size()) / 16.;
                for (i, s) in sections.iter().enumerate() {
                    let only_a_path = Bounds::default();
                    window.with_mark(
                        || name(s.chat),
                        only_a_path,
                        1.,
                        |window| {
                            for g in placed.grips.iter().filter(|g| g.named && g.section == i) {
                                window.with_mark(|| g.name(), g.hitbox.bounds, 1., |_| {});
                            }
                        },
                    );
                }
                for g in &placed.grips {
                    window.set_cursor_style(g.cursor, &g.hitbox);
                }
                for thumb in &placed.thumbs {
                    window.set_cursor_style(CursorStyle::OpenHand, thumb);
                }
                let lit = placed.gutter_under(window);
                if let Some((section, i)) = lit {
                    let (r, beside) = sections[section].gutters[i];
                    let at = Bounds::new(point(r.0, r.1), size(r.2, r.3)).map(|v| px(v * k));
                    let origin = sections[section].bounds(k, bounds.origin).origin;
                    let at = Bounds::new(origin + at.origin, at.size);
                    paint_gutter_bar(at, beside, k, window);
                }
                let view = window.current_view();
                let placed = Rc::new(placed);
                let pressed = placed.clone();
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && placed.gutter_under(window) != lit {
                        cx.notify(view);
                    }
                });
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                        return;
                    }
                    if let Some(g) = pressed.under_pointer(window) {
                        cx.stop_propagation();
                        on_down(g.section, g.hit, e, window, cx);
                    }
                });
            };
        canvas(place, paint).absolute().top_0().left_0().size_full()
    }
}
