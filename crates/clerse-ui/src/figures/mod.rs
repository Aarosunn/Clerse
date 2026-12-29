mod card;
mod change;
mod drawn;
mod name;
mod shown;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};

use clerse_genui::paint::Ruler;
use clerse_protocol::{AsideId, NodeId};
use clerse_theme::components::{AgentLook, DrawFigure, FigureBlock};
use clerse_theme::motion;
use gpui::{AnyElement, App, Bounds, IntoElement as _, Pixels, Point, Window};

use crate::chat::window::{RowId, RowKind};
pub(crate) use card::{card_size, out, title};
pub(crate) use change::{Ask, Change, has_been};
use drawn::InPlace;
pub(crate) use name::repeats;
use name::{Repeats, name};
use shown::Shown;

const MOST_AT_REST: usize = 48;
const FIRST_WIDTH: f32 = 640.;
const CARD: RowId = RowId::new(0, RowKind::Other, 0);

type Key = (RowId, String);

pub(crate) type Out = HashSet<(NodeId, String)>;

#[derive(Clone, Debug, PartialEq)]
pub struct FigureGrab {
    pub block: String,
    pub source: String,
    pub ended: bool,
    pub bounds: Bounds<Pixels>,
    pub at: Point<Pixels>,
}

pub(crate) type OnGrab = Rc<dyn Fn(RowId, FigureGrab, &mut Window, &mut App)>;

#[derive(Default)]
pub(crate) struct Figures {
    shown: HashMap<Key, Shown>,
    of_row: HashMap<RowId, (bool, DrawFigure)>,
    ruler: Option<Rc<Ruler>>,
    width: Option<f32>,
    repeats: Repeats,
    out: Rc<Out>,
    held: Option<(NodeId, String)>,
    on_grab: Option<OnGrab>,
}

pub(crate) type Shared = Rc<RefCell<Figures>>;

pub(crate) fn of_row(figures: &Shared, row: RowId, goes_on: bool) -> DrawFigure {
    if let Some((_, draw)) = (figures.borrow().of_row.get(&row)).filter(|of| of.0 == goes_on) {
        return draw.clone();
    }
    let draw = in_place(figures, row, goes_on);
    (figures.borrow_mut().of_row).insert(row, (goes_on, draw.clone()));
    draw
}

pub(crate) fn of_aside(figures: &Shared, aside: AsideId, goes_on: bool) -> DrawFigure {
    in_place(figures, RowId::new(aside, RowKind::Other, 0), goes_on)
}

pub(crate) fn of_note(figures: &Shared) -> DrawFigure {
    in_place(figures, CARD, false)
}

fn in_place(figures: &Shared, row: RowId, goes_on: bool) -> DrawFigure {
    let shared = Rc::downgrade(figures);
    Rc::new(move |block| in_place_of(&shared, row, goes_on, block))
}

fn in_place_of(
    figures: &Weak<RefCell<Figures>>,
    row: RowId,
    goes_on: bool,
    block: FigureBlock,
) -> AnyElement {
    let Some(figures) = figures.upgrade() else {
        return block.code;
    };
    let within = block.path.split_once('.').map_or(block.path, |p| p.1);
    let key = (row, within.to_string());
    let (of, out, held, on_grab) = {
        let f = figures.borrow();
        let nth = f.repeats.get(&key).copied().unwrap_or(0);
        let of = (row.node, name(block.source, nth));
        let (out, held) = (f.out.contains(&of), f.held.as_ref() == Some(&of));
        (of, out, held, f.on_grab.clone())
    };
    if out {
        return gpui::div().into_any_element();
    }
    InPlace {
        figures,
        key,
        name: of.1,
        source: block.source.to_string(),
        ended: block.ended,
        goes_on,
        size: block.size,
        agent: block.agent,
        on_grab,
        held,
        code: Some(block.code),
        slot: block.slot,
        drawn: None,
    }
    .into_any_element()
}

pub(crate) fn on_card(figures: &Shared, source: &str, size: f32, code: AnyElement) -> AnyElement {
    InPlace {
        figures: figures.clone(),
        key: (CARD, String::new()),
        name: String::new(),
        source: source.to_string(),
        ended: true,
        goes_on: false,
        size,
        agent: AgentLook::Claude,
        on_grab: None,
        held: false,
        code: Some(code),
        slot: None,
        drawn: None,
    }
    .into_any_element()
}

impl Figures {
    pub(crate) fn set_out(&mut self, out: &Rc<Out>) -> bool {
        if self.out == *out {
            return false;
        }
        let was = std::mem::replace(&mut self.out, out.clone());
        let changed: HashSet<NodeId> = was.symmetric_difference(out).map(|o| o.0).collect();
        self.of_row.retain(|row, _| !changed.contains(&row.node));
        true
    }

    pub(crate) fn set_repeats(&mut self, repeats: Repeats) {
        let was = std::mem::replace(&mut self.repeats, repeats);
        let now = &self.repeats;
        let keys = was.keys().chain(now.keys());
        let changed: HashSet<RowId> = (keys.filter(|k| was.get(k) != now.get(k)))
            .map(|k| k.0)
            .collect();
        self.of_row.retain(|row, _| !changed.contains(row));
    }

    pub(crate) fn set_held(&mut self, held: Option<(NodeId, String)>) {
        let was = std::mem::replace(&mut self.held, held.clone());
        let changed = [was, held].map(|h| h.map(|(node, _)| node));
        self.of_row
            .retain(|row, _| !changed.contains(&Some(row.node)));
    }

    pub(crate) fn set_on_grab(&mut self, on_grab: Option<OnGrab>) {
        if self.on_grab.is_some() != on_grab.is_some() {
            self.of_row.clear();
            self.on_grab = on_grab;
        }
    }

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
        let width = self.width.unwrap_or(FIRST_WIDTH);
        let shown = Shown::new(source, ended, still, width, ruler);
        let draws = shown.figure().draws();
        self.shown.insert(key.clone(), shown);
        draws
    }

    fn hold_buttons(&mut self, key: &Key, held: bool, ruler: &Ruler) {
        if let Some(shown) = self.shown.get_mut(key) {
            shown.hold_buttons(held, ruler);
        }
    }

    fn turn(&mut self, key: &Key, walk: usize, on: bool, window: &Window) {
        let ruler = self.ruler(window);
        if let Some(shown) = self.shown.get_mut(key) {
            shown.turn(walk, on, &*ruler);
        }
    }

    fn make_room(&mut self) {
        if self.shown.len() < MOST_AT_REST {
            return;
        }
        let at_rest = self.shown.iter().filter(|(_, s)| s.rests());
        if let Some((key, _)) = at_rest.min_by_key(|(_, s)| (s.figure().is_turned(), s.at)) {
            let key = key.clone();
            self.shown.remove(&key);
        }
    }

    fn fit(&mut self, key: &Key, width: f32, ruler: &Ruler) -> f32 {
        let Some(shown) = self.shown.get_mut(key) else {
            return 0.;
        };
        let width = width.max(1.);
        shown.fit(width, ruler);
        self.width = Some(width);
        shown.height()
    }
}
