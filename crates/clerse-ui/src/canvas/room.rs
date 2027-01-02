use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use clerse_protocol::{NodeId, SectionLayout};
use clerse_theme::components::Outside;
use clerse_theme::motion::{MAKE_ROOM, Tween};
use clerse_theme::shapes::Bulge;
use clerse_theme::tokens::{OUTLINE_PAD, SECTION_TAB};
use gpui::{Context, MouseButton, Window};

use crate::app::workbench::{Source, Workbench};
use crate::canvas::relax::GAP;
use crate::canvas::scene::{Rect, SectionId, WinId};
use crate::canvas::section::Drawn;
use crate::chat::live::Live;

const CLEAR: f32 = 24.;

#[derive(Clone, Debug)]
pub struct Beside {
    pub win: WinId,
    pub opens_to: f32,
    pub outside: Outside,
    pub closing: bool,
}

impl Beside {
    fn is(&self, other: &Beside) -> bool {
        let at = |b: &Beside| (b.win, b.opens_to, b.outside.edge, b.outside.hang);
        at(self) == at(other)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    home: f64,
    by: f32,
}

impl Shift {
    pub fn by(self) -> f32 {
        self.by
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slid(HashMap<NodeId, Shift>);

impl Slid {
    fn own(&self, s: &SectionLayout) -> Option<Shift> {
        self.0.get(&s.root).filter(|to| to.home == s.x).copied()
    }

    pub fn by(&self, s: &SectionLayout) -> f32 {
        self.own(s).map_or(0., Shift::by)
    }

    pub fn drawn<'a>(&self, d: &'a Drawn) -> Cow<'a, Drawn> {
        let by = self.by(&d.layout);
        if by == 0. {
            return Cow::Borrowed(d);
        }
        let mut aside = d.clone();
        aside.layout.x += f64::from(by);
        Cow::Owned(aside)
    }

    pub fn take(&mut self, root: NodeId) -> Option<Shift> {
        self.0.remove(&root)
    }

    pub fn put_back(&mut self, root: NodeId, to: Shift) {
        self.0.insert(root, to);
    }
}

#[derive(Default)]
pub(crate) struct Room {
    pub(crate) holders: Vec<Beside>,
    changed: Option<f64>,
    pressed: HashSet<MouseButton>,
    slides: HashMap<NodeId, Tween>,
}

fn wanted(beside: &Beside, own: NodeId, sections: &[Drawn]) -> HashMap<NodeId, f32> {
    let mut out = HashMap::new();
    let line = beside.outside.edge - beside.opens_to - OUTLINE_PAD;
    let own = sections.iter().find(|d| d.layout.root == own);
    let Some(own) = own.map(Drawn::frame).filter(|own| line < own.x) else {
        return out;
    };
    let Bulge { top, bottom, .. } = beside.outside.bulge();
    let popup = Rect {
        x: line,
        y: top,
        w: own.x - line,
        h: bottom - top,
    };
    let with_tab = |d: &Drawn| {
        let f = d.frame();
        Rect {
            y: f.y - SECTION_TAB,
            h: f.h + SECTION_TAB,
            ..f
        }
    };
    let mut left: Vec<(&Drawn, Rect)> = (sections.iter())
        .map(|d| (d, with_tab(d)))
        .filter(|(_, f)| f.x + f.w <= own.x)
        .collect();
    left.sort_by(|(_, a), (_, b)| (b.x + b.w).total_cmp(&(a.x + a.w)));
    let mut moved: Vec<Rect> = vec![];
    for (d, f) in left {
        let gives = |right: f32, to: &Rect, gap: f32| {
            if to.y - gap < f.y + f.h && f.y < to.y + to.h + gap {
                to.x - gap - right
            } else {
                0.
            }
        };
        let by = (moved.iter())
            .map(|m| gives(f.x + f.w, m, GAP))
            .fold(gives(f.x + f.w, &popup, CLEAR), f32::min);
        if by < -0.5 {
            out.insert(d.layout.root, by);
            moved.push(Rect { x: f.x + by, ..f });
        }
    }
    out
}

fn wanted_by<'a>(popups: impl Iterator<Item = &'a Beside>, l: &Live) -> HashMap<NodeId, f32> {
    let mut all: HashMap<NodeId, f32> = HashMap::new();
    for b in popups {
        for (root, by) in wanted(b, l.section_of(b.win as NodeId), &l.sections) {
            let most = all.entry(root).or_default();
            *most = most.min(by);
        }
    }
    all
}

impl Workbench {
    pub(crate) fn make_room(&mut self, window: &Window) {
        let now = self.now_ms();
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let room = &mut self.room;
        let began = room.changed.take().unwrap_or(now);
        if room.holders.is_empty() && l.ui.slid.0.is_empty() {
            return;
        }
        if !room.pressed.is_empty() {
            room.slides.clear();
            return;
        }
        let all = wanted_by(room.holders.iter(), l);
        let (mut next, mut slides) = (HashMap::new(), HashMap::new());
        for d in &l.sections {
            let (root, own) = (d.layout.root, l.ui.slid.own(&d.layout));
            let to = all.get(&root).copied().unwrap_or(0.);
            if to == 0. && own.is_none() {
                continue;
            }
            let going = own.and(room.slides.get(&root)).copied();
            let mut slide = going.unwrap_or(Tween::at_rest(own.map_or(0., Shift::by)));
            slide.go(to, began, MAKE_ROOM);
            let (home, by) = (d.layout.x, slide.value(now));
            if slide.running(now) {
                window.request_animation_frame();
            } else if by == 0. {
                continue;
            }
            next.insert(root, Shift { home, by });
            slides.insert(root, slide);
        }
        room.slides = slides;
        if next != l.ui.slid.0 {
            l.ui.slid.0 = next;
            l.dirty = true;
        }
    }

    pub(crate) fn stands_beside(&mut self, beside: &[Beside], window: &Window) {
        let was = &self.room.holders;
        if beside.len() != was.len() || !beside.iter().zip(was).all(|(now, was)| now.is(was)) {
            self.room.changed = Some(self.now_ms());
            window.request_animation_frame();
        }
        self.room.holders = beside.to_vec();
    }

    pub(crate) fn buttons(
        &mut self,
        change: impl FnOnce(&mut HashSet<MouseButton>),
        cx: &mut Context<Self>,
    ) {
        let held = !self.room.pressed.is_empty();
        change(&mut self.room.pressed);
        let slid = (self.live_ref()).is_some_and(|l| !l.ui.slid.0.is_empty());
        let waits = !self.room.holders.is_empty() || slid;
        if held && self.room.pressed.is_empty() && waits {
            cx.notify();
        }
    }

    pub(crate) fn at_home(&self, section: Option<SectionId>, r: Rect) -> Rect {
        let l = self.live_ref();
        let own = l.and_then(|l| Some((l, l.sections.iter().find(|d| Some(d.id) == section)?)));
        let by = own.map_or(0., |(l, d)| l.ui.slid.by(&d.layout));
        Rect { x: r.x - by, ..r }
    }

    pub(crate) fn at_rest(&self, section: Option<SectionId>, r: Rect) -> Rect {
        let home = self.at_home(section, r);
        let (Some(l), Some(open)) = (self.live_ref(), self.left_popup_owner()) else {
            return home;
        };
        let stay = self
            .room
            .holders
            .iter()
            .filter(|b| b.win == open && !b.closing);
        let asked = wanted_by(stay, l);
        let own = l.sections.iter().find(|d| Some(d.id) == section);
        let by = own.and_then(|d| asked.get(&d.layout.root)).copied();
        home.moved((by.unwrap_or_default(), 0.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::layout::chat_section;
    use crate::canvas::section::{Home, Open};
    use clerse_theme::components::{Hang, Reach};
    use std::{cell::Cell, rc::Rc};

    fn chat(root: NodeId, x: f64, y: f64) -> Drawn {
        let home = Home::new((400., 600.), false);
        Drawn {
            id: chat_section(root as usize),
            layout: home.layout(root, (x, y)),
            home,
            open: Open::default(),
            views: vec![],
            flows: false,
            way: None,
        }
    }

    fn popup(edge: f32, top: f32) -> Beside {
        let reach = Reach {
            out: 0.,
            height: 200.,
        };
        Beside {
            win: 1,
            opens_to: 296.,
            outside: Outside {
                edge,
                hang: Hang::Down(top),
                reach: Rc::new(Cell::new(reach)),
            },
            closing: false,
        }
    }

    #[test]
    fn a_row_gives_way_by_what_each_neighbour_needs() {
        let own = chat(1, 0., 0.);
        let edge = own.frame().x + 14.;
        let line = edge - 310.;
        let near = chat(2, -480., 0.);
        let f = near.frame();
        let by = line - 24. - (f.x + f.w);
        let all = |third: f64| [chat(3, third, 0.), near.clone(), own.clone()];
        let got = wanted(&popup(edge, 100.), 1, &all(-988.));
        assert_eq!(got, HashMap::from([(2, by), (3, by)]), "80 px between them");
        let got = wanted(&popup(edge, 100.), 1, &all(-1028.));
        assert_eq!(got, HashMap::from([(2, by), (3, by + 40.)]));
        let got = wanted(&popup(edge, 100.), 1, &all(-3000.));
        assert_eq!(got, HashMap::from([(2, by)]), "far enough already");
    }

    #[test]
    fn a_section_that_is_not_in_the_way_stays() {
        let own = chat(1, 0., 0.);
        let edge = own.frame().x + 14.;
        let (below, right) = (chat(2, -480., 700.), chat(3, 480., 0.));
        let all = [own, below, right];
        assert_eq!(wanted(&popup(edge, 100.), 1, &all), HashMap::new());
        let inside = popup(edge + 900., 100.);
        assert_eq!(wanted(&inside, 1, &all), HashMap::new(), "past no box");
    }

    #[test]
    fn a_slide_counts_only_from_the_place_it_began() {
        let d = chat(2, -480., 0.);
        let shift = Shift {
            home: -480.,
            by: -250.,
        };
        let mut slid = Slid(HashMap::from([(2, shift)]));
        assert_eq!(slid.drawn(&d).layout.x, -730.);
        assert_eq!(slid.drawn(&chat(2, -500., 0.)).layout.x, -500.);
        assert_eq!(slid.take(2), Some(shift));
        assert_eq!(slid.by(&d.layout), 0.);
        slid.put_back(2, shift);
        assert_eq!(slid.by(&d.layout), -250.);
    }
}
