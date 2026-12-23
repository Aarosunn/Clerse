use super::section::{DOT, DOT_GAP, TITLE_X, fit_title};
use super::*;
use gpui::{
    App, Bounds, CursorStyle, DispatchPhase, Hitbox, HitboxBehavior, IntoElement, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, RenderOnce, SharedString, Styled, Window,
    canvas, fill, point, px, size,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionHit {
    Title,
    Edge(HitZone),
    Gutter(usize),
}

pub type GutterSpec = ((f32, f32, f32, f32), bool);

pub struct SectionGrips {
    pub chat: i64,
    pub rect: (f32, f32, f32, f32),
    pub gutters: Vec<GutterSpec>,
    pub head: Option<(SharedString, bool)>,
}

type OnDown = Box<dyn Fn(usize, SectionHit, &MouseDownEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Grips {
    sections: Vec<SectionGrips>,
    name: fn(i64) -> String,
    on_down: OnDown,
}

pub fn section_grips(
    sections: Vec<SectionGrips>,
    name: fn(i64) -> String,
    on_down: impl Fn(usize, SectionHit, &MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Grips {
    Grips {
        sections,
        name,
        on_down: Box::new(on_down),
    }
}

struct Grip {
    section: usize,
    hit: SectionHit,
    cursor: CursorStyle,
    hitbox: Hitbox,
}

impl Grip {
    fn name(&self) -> String {
        match self.hit {
            SectionHit::Title => "section-head".into(),
            SectionHit::Edge(zone) => format!("section-{zone:?}"),
            SectionHit::Gutter(i) => format!("gutter-{i}"),
        }
    }
}

fn under_pointer<'a>(grips: &'a [Grip], window: &Window) -> Option<&'a Grip> {
    grips.iter().rfind(|g| g.hitbox.is_hovered(window))
}

fn gutter_under(grips: &[Grip], window: &Window) -> Option<(usize, usize)> {
    let g = under_pointer(grips, window)?;
    match g.hit {
        SectionHit::Gutter(i) => Some((g.section, i)),
        _ => None,
    }
}

impl SectionGrips {
    fn places(
        &self,
        k: f32,
        window: &Window,
        cx: &App,
    ) -> Vec<(SectionHit, CursorStyle, Bounds<f32>)> {
        let (_, _, w, h) = self.rect;
        let gutters = self.gutters.iter().enumerate().map(|(i, &(r, beside))| {
            let cursor = match beside {
                true => CursorStyle::ResizeColumn,
                false => CursorStyle::ResizeRow,
            };
            (SectionHit::Gutter(i), cursor, gutter_rect(r, beside, k))
        });
        let edges = HandleSpec::SECTION.rects((w, h), k);
        let edges = (edges.into_iter()).map(|(z, at)| (SectionHit::Edge(z), z.cursor(), at));
        let head = self.head.iter().map(|(title, dim)| {
            let (_, title_w) = fit_title(title, w, *dim, window, cx);
            let at = Bounds::new(
                point(TITLE_X * k, -SECTION_TAB * k),
                size((DOT + DOT_GAP + title_w) * k, SECTION_TAB * k),
            );
            (SectionHit::Title, HitZone::Head.cursor(), at)
        });
        gutters.chain(edges).chain(head).collect()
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
            on_down,
        } = self;
        let sections = Rc::new(sections);
        let placed = sections.clone();
        let place = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
            let k = f32::from(window.rem_size()) / 16.;
            let mut grips = vec![];
            for (section, s) in placed.iter().enumerate() {
                let origin = s.bounds(k, bounds.origin).origin;
                for (hit, cursor, at) in s.places(k, window, cx) {
                    let at = at.map(px);
                    grips.push((
                        section,
                        hit,
                        cursor,
                        Bounds::new(origin + at.origin, at.size),
                    ));
                }
            }
            grips.sort_by_key(|(_, hit, ..)| *hit == SectionHit::Title);
            (grips.into_iter())
                .map(|(section, hit, cursor, at)| Grip {
                    section,
                    hit,
                    cursor,
                    hitbox: window.insert_hitbox(at, HitboxBehavior::Normal),
                })
                .collect::<Vec<_>>()
        };
        let paint =
            move |bounds: Bounds<Pixels>, grips: Vec<Grip>, window: &mut Window, _: &mut App| {
                let k = f32::from(window.rem_size()) / 16.;
                for (i, s) in sections.iter().enumerate() {
                    let only_a_path = Bounds::default();
                    window.with_mark(
                        || name(s.chat),
                        only_a_path,
                        1.,
                        |window| {
                            for g in grips.iter().filter(|g| g.section == i) {
                                window.with_mark(|| g.name(), g.hitbox.bounds, 1., |_| {});
                            }
                        },
                    );
                }
                for g in &grips {
                    window.set_cursor_style(g.cursor, &g.hitbox);
                }
                let lit = gutter_under(&grips, window);
                if let Some((section, i)) = lit {
                    let (r, beside) = sections[section].gutters[i];
                    let at = Bounds::new(point(r.0, r.1), size(r.2, r.3)).map(|v| px(v * k));
                    let origin = sections[section].bounds(k, bounds.origin).origin;
                    let at = Bounds::new(origin + at.origin, at.size);
                    paint_gutter_bar(at, beside, k, window);
                }
                let view = window.current_view();
                let grips = Rc::new(grips);
                let pressed = grips.clone();
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && gutter_under(&grips, window) != lit {
                        cx.notify(view);
                    }
                });
                window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || e.button != MouseButton::Left {
                        return;
                    }
                    if let Some(g) = under_pointer(&pressed, window) {
                        cx.stop_propagation();
                        on_down(g.section, g.hit, e, window, cx);
                    }
                });
            };
        canvas(place, paint).absolute().top_0().left_0().size_full()
    }
}
