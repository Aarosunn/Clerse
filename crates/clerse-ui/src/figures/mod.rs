//! Figures in replies: `clerse-genui` draws them, this puts them in the place of their code blocks.

mod shown;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use clerse_genui::paint::{Place, Ruler, paint};
use clerse_theme::components::{DrawFigure, FigureBlock};
use clerse_theme::motion;
use clerse_theme::tokens::TYPE_BODY;
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, Style, Styled as _, Window, canvas, px,
    relative, size,
};

use crate::chat::window::RowId;
use shown::Shown;

const MOST_AT_REST: usize = 48;
const FIRST_WIDTH: f32 = 640.;

type Key = (RowId, String);

#[derive(Default)]
pub(crate) struct Figures {
    shown: HashMap<Key, Shown>,
    of_row: HashMap<RowId, DrawFigure>,
    ruler: Option<Rc<Ruler>>,
}

pub(crate) type Shared = Rc<RefCell<Figures>>;

pub(crate) fn of_row(figures: &Shared, row: RowId) -> DrawFigure {
    if let Some(draw) = figures.borrow().of_row.get(&row) {
        return draw.clone();
    }
    let shared = Rc::downgrade(figures);
    let draw: DrawFigure = Rc::new(move |block| in_place_of(&shared, row, block));
    figures.borrow_mut().of_row.insert(row, draw.clone());
    draw
}

fn in_place_of(figures: &Weak<RefCell<Figures>>, row: RowId, block: FigureBlock) -> AnyElement {
    let Some(figures) = figures.upgrade() else {
        return block.code;
    };
    let within = block.path.split_once('.').map_or(block.path, |p| p.1);
    InReply {
        figures,
        key: (row, within.to_string()),
        source: block.source.to_string(),
        ended: block.ended,
        size: block.size,
        code: Some(block.code),
        drawn: None,
    }
    .into_any_element()
}

impl Figures {
    pub(crate) fn retain(&mut self, rows: &[RowId]) {
        if self.of_row.len() > rows.len() {
            self.of_row.retain(|row, _| rows.contains(row));
            self.shown.retain(|(row, _), _| rows.contains(row));
        }
    }

    fn ruler(&mut self, window: &Window) -> Rc<Ruler> {
        let ruler = self
            .ruler
            .get_or_insert_with(|| Rc::new(Ruler::new(window)));
        ruler.clone()
    }

    fn show(&mut self, key: &Key, source: &str, ended: bool, ruler: &Ruler) -> bool {
        let still = motion::disabled();
        let now = motion::now();
        if let Some(shown) = self.shown.get_mut(key) {
            shown.read(source, ended, still, ruler);
            shown.advance(now);
            return shown.figure().draws();
        }
        self.make_room();
        let shown = Shown::new(source, ended, still, FIRST_WIDTH, ruler);
        let draws = shown.figure().draws();
        self.shown.insert(key.clone(), shown);
        draws
    }

    fn make_room(&mut self) {
        if self.shown.len() < MOST_AT_REST {
            return;
        }
        let at_rest = self.shown.iter().filter(|(_, s)| s.rests());
        if let Some((key, _)) = at_rest.min_by_key(|(_, s)| s.at) {
            let key = key.clone();
            self.shown.remove(&key);
        }
    }

    fn fit(&mut self, key: &Key, width: f32, ruler: &Ruler) -> f32 {
        let Some(shown) = self.shown.get_mut(key) else {
            return 0.;
        };
        shown.fit(width.max(1.), ruler);
        shown.height()
    }
}

struct InReply {
    figures: Shared,
    key: Key,
    source: String,
    ended: bool,
    size: f32,
    code: Option<AnyElement>,
    drawn: Option<AnyElement>,
}

impl InReply {
    fn scale(&self, window: &Window) -> f32 {
        f32::from(window.rem_size()) / 16. * self.size / TYPE_BODY
    }

    fn at_rest(&self) -> impl IntoElement + use<> {
        let (figures, key) = (self.figures.clone(), self.key.clone());
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                if let Some(shown) = figures.borrow().shown.get(&key) {
                    draw(shown, bounds, window, cx);
                }
            },
        )
        .size_full()
    }

    fn moving(&self, window: &Window) -> impl IntoElement + use<> {
        let (figures, key) = (self.figures.clone(), self.key.clone());
        let (view, laid_out) = (window.current_view(), self.height());
        gpui::live(move |bounds, window, cx| {
            let mut figures = figures.borrow_mut();
            let Some(shown) = figures.shown.get_mut(&key) else {
                return;
            };
            shown.advance(motion::now());
            draw(shown, bounds, window, cx);
            if shown.moving() {
                window.request_animation_frame();
            }
            if !shown.moving() || shown.height() != laid_out {
                cx.defer(move |cx| cx.notify(view));
            }
        })
        .size_full()
    }

    fn height(&self) -> f32 {
        let figures = self.figures.borrow();
        figures.shown.get(&self.key).map_or(0., Shown::height)
    }
}

fn draw(shown: &Shown, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let figure = shown.figure();
    let place = Place {
        at: (bounds.left().into(), bounds.top().into()),
        scale: f32::from(bounds.size.width) / figure.width().max(1.),
    };
    paint(&figure.frame(), place, bounds, figure.pulse(), window, cx);
}

impl IntoElement for InReply {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for InReply {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let ruler = self.figures.borrow_mut().ruler(window);
        let draws = (self.figures.borrow_mut()).show(&self.key, &self.source, self.ended, &ruler);
        if !draws && let Some(code) = &mut self.code {
            return (code.request_layout(window, cx), ());
        }
        self.code = None;
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.flex_shrink = 0.;
        let (figures, key, scale) = (self.figures.clone(), self.key.clone(), self.scale(window));
        let id = window.request_measured_layout(style, move |known, room, _, _| {
            let room = match room.width {
                AvailableSpace::Definite(w) => Some(w),
                _ => None,
            };
            let Some(width) = known.width.or(room) else {
                return size(px(0.), px(0.));
            };
            let units = f32::from(width) / scale;
            let height = figures.borrow_mut().fit(&key, units, &ruler);
            size(width, px(height * scale))
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(code) = &mut self.code {
            code.prepaint(window, cx);
            return;
        }
        let moving = (self.figures.borrow().shown.get(&self.key)).is_some_and(Shown::moving);
        let mut drawn = match moving {
            true => self.moving(window).into_any_element(),
            false => self.at_rest().into_any_element(),
        };
        let room = bounds.size.map(AvailableSpace::Definite);
        drawn.prepaint_as_root(bounds.origin, room, window, cx);
        self.drawn = Some(drawn);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(el) = self.code.as_mut().or(self.drawn.as_mut()) {
            el.paint(window, cx);
        }
    }
}
