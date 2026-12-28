use super::*;
use gpui::{
    AnyElement, App, Bounds, Context, ElementId, Global, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, RenderImage, RenderOnce, SharedString, Styled, Task, Window,
    canvas, div, px,
};
use image::{Frame, RgbaImage};
use ratex_font::{FontId, get_char_metrics};
use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_svg::{SvgColorSyntax, SvgOptions, render_to_svg_with_color_syntax};
use ratex_types::color::Color;
use ratex_types::display_item::{DisplayItem, DisplayList};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Tree};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

const KATEX_LETTERS_TO_TEXT: f32 = 1.21;
const EDGE: f32 = 0.2;
const LONGEST_SOURCE: usize = 4_000;
const LARGEST_PICTURE: f32 = 8. * 1024. * 1024.;
const LONGEST_TEXTURE_SIDE: f32 = 8192.;
const SMALLEST_READABLE_EM: f32 = 16.;
const POINTS_PER_INCH: f32 = 72.;
const KEPT_BYTES: usize = 24 * 1024 * 1024;

fn caught<T>(work: impl FnOnce() -> Option<T>) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok().flatten()
}

fn size_in_ems(list: &DisplayList) -> (f32, f32) {
    let around = |side: f64| side as f32 + 2. * EDGE;
    (around(list.width), around(list.total_height()))
}

fn largest_em(list: &DisplayList) -> f32 {
    let (width, height) = size_in_ems(list);
    let by_side = LONGEST_TEXTURE_SIDE / width.max(height);
    (LARGEST_PICTURE / 4. / width / height).sqrt().min(by_side)
}

fn lay_out(source: &str, color: u32) -> Result<DisplayList, String> {
    if source.len() > LONGEST_SOURCE {
        return Err(format!("it is too long: more than {LONGEST_SOURCE} bytes"));
    }
    let inner = |open, close| source.strip_prefix(open)?.strip_suffix(close);
    let code = inner("$$", "$$").or_else(|| inner("\\[", "\\]"));
    let code = code.ok_or("its marks are no pair")?;
    let nodes = ratex_parser::parse(code).map_err(|e| e.to_string())?;
    let part = |shift: u32| ((color >> shift) & 0xff) as f32 / 255.;
    let options = LayoutOptions {
        color: Color::rgb(part(16), part(8), part(0)),
        ..LayoutOptions::default()
    };
    let laid = layout(&nodes, &options);
    validate_layout(&laid).map_err(|e| format!("{e:?}"))?;
    let list = to_display_list(&laid);
    if list.width <= 0. || list.total_height() <= 0. {
        return Err("nothing of it is seen".to_owned());
    }
    if largest_em(&list) < SMALLEST_READABLE_EM {
        return Err("it is too long: it takes too much room".to_owned());
    }
    match list.items.iter().find_map(lacking) {
        Some(sign) => Err(format!("the fonts have no sign {sign:?}")),
        None => Ok(list),
    }
}

fn lacking(item: &DisplayItem) -> Option<char> {
    let DisplayItem::GlyphPath {
        font, char_code, ..
    } = item
    else {
        return None;
    };
    let has = |font| get_char_metrics(font, *char_code).is_some();
    let sign = char::from_u32(*char_code).unwrap_or(char::REPLACEMENT_CHARACTER);
    (!FontId::parse(font).is_some_and(has)).then_some(sign)
}

const LONGEST_REASON: usize = 200;

fn read(source: &str, color: u32) -> Result<DisplayList, SharedString> {
    let read = caught(|| Some(lay_out(source, color)));
    read.unwrap_or_else(|| Err("reading it failed".to_owned()))
        .map_err(|why| {
            let words: Vec<&str> = why.split_whitespace().collect();
            let line: String = words.join(" ").chars().take(LONGEST_REASON).collect();
            line.into()
        })
}

pub fn formula_is_drawn(source: &str) -> bool {
    let list = read(source, TEXT_PROSE).ok();
    list.is_some_and(|list| caught(|| picture(&list, SMALLEST_READABLE_EM)).is_some())
}

#[derive(Clone, Debug, PartialEq)]
struct Look {
    source: SharedString,
    color: u32,
    em: f32,
}

#[derive(Default)]
struct Pictures {
    kept: VecDeque<(Look, Arc<RenderImage>)>,
}

impl Global for Pictures {}

impl Pictures {
    fn get(&mut self, look: &Look) -> Option<Arc<RenderImage>> {
        let at = self.kept.iter().position(|(l, _)| l == look)?;
        let found = self.kept.remove(at)?;
        let picture = found.1.clone();
        self.kept.push_back(found);
        Some(picture)
    }

    fn put_and_take_old_ones(
        &mut self,
        look: Look,
        picture: Arc<RenderImage>,
    ) -> Vec<Arc<RenderImage>> {
        self.kept.push_back((look, picture));
        let bytes = |p: &RenderImage| p.as_bytes(0).map_or(0, <[u8]>::len);
        let mut held: usize = self.kept.iter().map(|(_, p)| bytes(p)).sum();
        let mut gone = vec![];
        self.kept.retain(|(_, p)| {
            let goes = held > KEPT_BYTES && Arc::strong_count(p) == 1;
            if goes {
                held -= bytes(p);
                gone.push(p.clone());
            }
            !goes
        });
        gone
    }
}

type Laid = Result<Arc<DisplayList>, SharedString>;

#[derive(Default)]
struct Shown {
    laid: Option<(SharedString, u32, Laid)>,
    picture: Option<(Look, Arc<RenderImage>)>,
    making: Option<(Look, Task<()>)>,
}

impl Shown {
    fn lay_out(&mut self, source: &SharedString, color: u32) -> Laid {
        match &self.laid {
            Some((s, c, list)) if s == source && *c == color => list.clone(),
            _ => {
                let list = read(source, color).map(Arc::new);
                *self = Shown {
                    laid: Some((source.clone(), color, list.clone())),
                    ..Shown::default()
                };
                list
            }
        }
    }

    fn want(&mut self, look: Look, list: &Arc<DisplayList>, cx: &mut Context<Self>) {
        if (self.picture.as_ref()).is_some_and(|(has, _)| *has == look) {
            self.making = None;
            return;
        }
        if let Some(picture) = cx.default_global::<Pictures>().get(&look) {
            self.picture = Some((look, picture));
            self.making = None;
            return;
        }
        if (self.making.as_ref()).is_some_and(|(making, _)| *making == look) {
            return;
        }
        let (list, em) = (list.clone(), look.em);
        let made = (cx.background_executor()).spawn(async move { caught(|| picture(&list, em)) });
        let wanted = look.clone();
        let task = cx.spawn(async move |this, cx| {
            let made = made.await;
            _ = this.update(cx, |shown, cx| shown.made(wanted, made, cx));
        });
        self.making = Some((look, task));
    }

    fn made(&mut self, look: Look, made: Option<RenderImage>, cx: &mut Context<Self>) {
        match made {
            Some(picture) => {
                let picture = Arc::new(picture);
                self.picture = Some((look.clone(), picture.clone()));
                for gone in cx
                    .default_global::<Pictures>()
                    .put_and_take_old_ones(look, picture)
                {
                    cx.defer(move |cx| cx.drop_image(gone, None));
                }
            }
            None => {
                let why = Err("its picture could not be made".into());
                self.laid = Some((look.source, look.color, why));
            }
        }
        cx.notify();
    }
}

fn picture(list: &DisplayList, em: f32) -> Option<RenderImage> {
    let options = SvgOptions {
        font_size: em.into(),
        padding: (em * EDGE).into(),
        stroke_width: (em * 0.04).into(),
        embed_glyphs: true,
        ..SvgOptions::default()
    };
    let svg = render_to_svg_with_color_syntax(list, &options, SvgColorSyntax::Rgb);
    let a_point_is_a_pixel = Options {
        dpi: POINTS_PER_INCH,
        ..Options::default()
    };
    let tree = Tree::from_str(&svg, &a_point_is_a_pixel).ok()?;
    let (width, height) = tree.size().to_int_size().dimensions();
    let mut drawn = Pixmap::new(width, height)?;
    resvg::render(&tree, Transform::identity(), &mut drawn.as_mut());
    let bytes = drawn.pixels().iter().flat_map(|pixel| {
        let c = pixel.demultiply();
        [c.blue(), c.green(), c.red(), c.alpha()]
    });
    let pixels = RgbaImage::from_raw(width, height, bytes.collect())?;
    Some(RenderImage::new(vec![Frame::new(pixels)]))
}

fn paint(at: Point<Pixels>, scale: f32, picture: Arc<RenderImage>, window: &mut Window) {
    let side = scale / window.scale_factor();
    let drawn = picture.size(0).map(|n| px(i32::from(n) as f32 * side));
    let place = Bounds::new(at, drawn);
    let painted = window.paint_image(place, place, px(0.).into(), picture, 0, false);
    debug_assert!(painted.is_ok(), "{painted:?}");
}

fn drawing(
    id: SharedString,
    source: &SharedString,
    (color, size): (u32, f32),
    window: &mut Window,
    cx: &mut App,
) -> Result<(Div, f32), SharedString> {
    let shown = window.use_keyed_state(ElementId::from(id), cx, |_, _| Shown::default());
    let list = shown.update(cx, |shown, _| shown.lay_out(source, color))?;
    let em = size * KATEX_LETTERS_TO_TEXT;
    let (width, height) = size_in_ems(&list);
    let on_screen = f32::from(u(em).to_pixels(window.rem_size())) * window.scale_factor();
    let look = Look {
        source: source.clone(),
        color,
        em: on_screen.min(largest_em(&list)),
    };
    let is_zooming = window.glyph_zoom() != 1.;
    let picture = shown.update(cx, |shown, cx| {
        if !is_zooming || shown.picture.is_none() {
            shown.want(look, &list, cx);
        }
        shown.picture.clone()
    });
    let drawing = canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window, _| {
            if let Some((look, picture)) = picture {
                paint(bounds.origin, on_screen / look.em, picture, window);
            }
        },
    )
    .size_full();
    let formula = div()
        .debug_selector(|| "formula".into())
        .flex_none()
        .w(u(width * em))
        .h(u(height * em))
        .child(drawing);
    Ok((formula, height * em))
}

#[derive(IntoElement)]
pub(super) struct ReplyFormula {
    pub(super) source: SharedString,
    pub(super) size: f32,
    pub(super) color: u32,
    pub(super) id: SharedString,
    pub(super) or_code: AnyElement,
    pub(super) button: Option<FixButton>,
}

impl RenderOnce for ReplyFormula {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = (self.color, self.size);
        let why = match drawing(self.id.clone(), &self.source, look, window, cx) {
            Ok((formula, _)) => {
                let line = div().flex_none().min_w_full().flex().justify_center();
                let frame = div().w_full().min_w_0();
                let id = SharedString::from(format!("formula{}", self.id));
                return sideways(id, frame, line.child(formula)).into_any_element();
            }
            Err(why) => why,
        };
        let id = SharedString::from(format!("seen{}", self.id));
        let seen = window.use_keyed_state(id, cx, |_, _| Seen::default());
        let fix = self.button.as_ref().map(|b| &b.fix);
        let at_rest = self.button.as_ref().is_some_and(|b| b.at_rest);
        let (changes, had_button) = seen.update(cx, |seen, _| seen.now(fix, at_rest));
        let Some(button) = self.button else {
            return self.or_code;
        };
        let broken = Broken {
            id: self.id,
            of: BrokenFormula {
                source: self.source,
                why,
            },
            size: self.size,
            color: self.color,
            code: self.or_code,
            button,
            changes,
            had_button,
        };
        broken.draw(window, cx)
    }
}

mod fix;
pub(super) use fix::FixButton;
use fix::{Broken, Seen};
pub use fix::{BrokenFormula, FormulaButtons, FormulaFix, FormulaFixes, OnFormula, fix_of};

#[cfg(test)]
mod tests;
