use super::*;
use gpui::{
    AnyElement, App, Bounds, Context, ElementId, Global, IntoElement, ParentElement, Pixels, Point,
    RenderImage, RenderOnce, SharedString, Styled, Task, Window, canvas, div, px,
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
use std::sync::Arc;

/// KaTeX sets its letters this much larger than the text, as they are smaller at the same size.
const LETTERS: f32 = 1.21;
const EDGE: f32 = 0.2;
const LONGEST_SOURCE: usize = 4_000;
const LARGEST_PICTURE: f32 = 8. * 1024. * 1024.;
const KEPT_BYTES: usize = 24 * 1024 * 1024;

fn lay_out(source: &str, color: u32) -> Option<DisplayList> {
    if source.len() > LONGEST_SOURCE {
        return None;
    }
    let inner = |open, close| source.strip_prefix(open)?.strip_suffix(close);
    let code = inner("$$", "$$").or_else(|| inner("\\[", "\\]"))?;
    let nodes = ratex_parser::parse(code).ok()?;
    let part = |shift: u32| ((color >> shift) & 0xff) as f32 / 255.;
    let options = LayoutOptions {
        color: Color::rgb(part(16), part(8), part(0)),
        ..LayoutOptions::default()
    };
    let laid = layout(&nodes, &options);
    validate_layout(&laid).ok()?;
    let list = to_display_list(&laid);
    let has_size = list.width > 0. && list.total_height() > 0.;
    (has_size && list.items.iter().all(has_letter)).then_some(list)
}

fn has_letter(item: &DisplayItem) -> bool {
    let DisplayItem::GlyphPath {
        font, char_code, ..
    } = item
    else {
        return true;
    };
    FontId::parse(font).is_some_and(|font| get_char_metrics(font, *char_code).is_some())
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

    /// Gives back what is over the limit and on no screen, the oldest first.
    fn put(&mut self, look: Look, picture: Arc<RenderImage>) -> Vec<Arc<RenderImage>> {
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

#[derive(Default)]
struct Shown {
    laid: Option<(SharedString, u32, Option<Arc<DisplayList>>)>,
    picture: Option<(Look, Arc<RenderImage>)>,
    making: Option<(Look, Task<()>)>,
}

impl Shown {
    fn lay_out(&mut self, source: &SharedString, color: u32) -> Option<Arc<DisplayList>> {
        match &self.laid {
            Some((s, c, list)) if s == source && *c == color => list.clone(),
            _ => {
                let list = lay_out(source, color).map(Arc::new);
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
        let made = (cx.background_executor()).spawn(async move { picture(&list, em) });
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
                for gone in cx.default_global::<Pictures>().put(look, picture) {
                    cx.defer(move |cx| cx.drop_image(gone, None));
                }
            }
            None => self.laid = Some((look.source, look.color, None)),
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
    let tree = Tree::from_str(&svg, &Options::default()).ok()?;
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
    // `paint_image` rounds a side up: one that is whole already must not get a pixel more.
    let side = scale * 0.99999 / window.scale_factor();
    let drawn = picture.size(0).map(|n| px(i32::from(n) as f32 * side));
    let painted = window.paint_image(Bounds::new(at, drawn), px(0.).into(), picture, 0, false);
    debug_assert!(painted.is_ok(), "{painted:?}");
}

#[derive(IntoElement)]
pub(super) struct ReplyFormula {
    pub(super) source: SharedString,
    pub(super) size: f32,
    pub(super) color: u32,
    pub(super) id: SharedString,
    pub(super) or_code: AnyElement,
}

impl RenderOnce for ReplyFormula {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = ElementId::from(self.id.clone());
        let shown = window.use_keyed_state(id, cx, |_, _| Shown::default());
        let laid = shown.update(cx, |shown, _| shown.lay_out(&self.source, self.color));
        let Some(list) = laid else {
            return self.or_code;
        };
        let em = self.size * LETTERS;
        let (width, height) = (list.width as f32, list.total_height() as f32);
        let around = (width + 2. * EDGE, height + 2. * EDGE);
        let on_screen = f32::from(u(em).to_pixels(window.rem_size())) * window.scale_factor();
        let most = (LARGEST_PICTURE / 4. / around.0 / around.1).sqrt();
        let look = Look {
            source: self.source,
            color: self.color,
            em: on_screen.min(most),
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
        .flex_none()
        .w(u(around.0 * em))
        .h(u(around.1 * em));
        let line = div().flex_none().min_w_full().flex().justify_center();
        let frame = div().w_full().min_w_0();
        let id = SharedString::from(format!("formula{}", self.id));
        sideways(id, frame, line.child(drawing)).into_any_element()
    }
}

#[cfg(test)]
mod tests;
