use std::collections::HashMap;

use clerse_protocol::{
    Call, Card, NodeId, SectionLayout, SectionTile, TurnOptions, ViewId, ViewsWindowId,
};
use clerse_theme::motion;
use clerse_theme::tokens::{PULL_GRAB, TAB_GRAB};
use gpui::{AppContext as _, Context, Pixels, Point, Window};

use crate::app::workbench::{EscapeEndsADrag, Source, Workbench, glide_ms};
use crate::canvas::carry::{Carry, Peek, Place, Pose, Pt};
use crate::canvas::drag::arrange_live;
use crate::canvas::landing::{self, Held, TabAt, Target};
use crate::canvas::motion::{Shown, lerp};
use crate::canvas::paint::{CardView, CardViews, nested_zoom};
use crate::canvas::relax::Mover;
use crate::canvas::scene::{Rect, Scene, Win, WinId};
use crate::canvas::section::{self, Drawn, Solved};
use crate::canvas::views_window::{self, ViewsWin};
use crate::chat::live::Live;
use crate::viewer::{self, place};
use crate::views::window::{TabPlaces, WinKey};

pub const CARRY_SLOP: f32 = 5.;

pub(crate) enum Mini {
    Card(CardView),
    Views(ViewsWin),
}

pub(crate) struct Small {
    pub draw: Mini,
    pub size: (f32, f32),
    pub from: Rect,
    pub grab: Pt,
    pub lifted: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pulled {
    pub win: WinId,
    pub item: usize,
    pub what: Pull,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pull {
    Undock {
        head: NodeId,
    },
    Branch {
        message: NodeId,
        text: String,
        options: TurnOptions,
    },
    Stays(&'static str),
    Reply {
        node: NodeId,
        text: String,
    },
    Figure {
        node: NodeId,
        block: String,
        source: String,
    },
}

pub(crate) struct Carrying {
    held: Held,
    chat: NodeId,
    pressed_at: Point<Pixels>,
    pointer: Point<Pixels>,
    double: bool,
    small: Option<Small>,
    pulled: Option<Pulled>,
    carried: Option<Carry>,
    looked_up: Option<Pt>,
    tiled: bool,
    solved: HashMap<NodeId, Solved>,
    last_asked: Option<((NodeId, Target), Landed)>,
    as_guest: Option<Held>,
    tab: Option<WinKey>,
    peek: Peek<WinKey>,
    opened_stacks: Vec<WinKey>,
    let_go_at: Rect,
    drawn_scale: f32,
    _keys: Option<(gpui::Subscription, EscapeEndsADrag)>,
}

type Landed = Option<(SectionLayout, Rect)>;

enum Asked {
    Here(Target, Rect),
    Home,
    Next,
}

pub struct InHand {
    pub pose: Pose,
    pub size: (f32, f32),
    pub windows: Vec<(WinId, Rect)>,
    pub views: Option<ViewsWin>,
    pub mini: Option<CardView>,
    pub small: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Arriving {
    chat: NodeId,
    what: Comes,
    to: Goes,
    asked: Vec<Call>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Goes {
    In(Target),
    Free(Rect),
}

#[derive(Clone, Debug, PartialEq)]
enum Comes {
    Branch(NodeId),
    NewBranch { message: NodeId, after: NodeId },
    Note { reply: NodeId, after: ViewId },
    Figure { node: NodeId, block: String },
}

fn standing(scene: &Scene, chat: NodeId, held: Held) -> Option<(Rect, Vec<WinId>)> {
    let window = |id: WinId| {
        let w = scene.windows.iter().find(|w| w.id == id)?;
        Some((w.rect, vec![id]))
    };
    match held {
        Held::Tile(SectionTile::Branch(n)) => window(n as WinId),
        Held::Card(c) => window(viewer::card_win(c)),
        Held::Tile(SectionTile::Views(id)) | Held::Tab(id) => {
            let mut views = (scene.sections.iter())
                .filter_map(|s| s.tiled.as_ref())
                .flat_map(|t| &t.views);
            let v = views.find(|v| (v.chat, v.id) == (chat, id))?;
            let drawn = |id: &WinId| scene.windows.iter().any(|w| w.id == *id);
            Some((v.tile(), v.cards.iter().copied().filter(drawn).collect()))
        }
        Held::Tile(t) => {
            let is = |w: &&Win| w.side.key().is_some_and(|k| k.tile() == t);
            window(scene.windows.iter().find(is)?.id)
        }
    }
}

fn tiled(scene: &Scene, card: Card) -> bool {
    let id = viewer::card_win(card);
    (scene.windows.iter()).any(|w| w.id == id && w.section.is_some())
}

fn own_row(d: &Drawn, held: Held, places: &TabPlaces) -> Vec<(ViewsWindowId, TabAt)> {
    let Held::Tab(w) = held else {
        return vec![];
    };
    let places = places.borrow();
    let at = |id| Some((id, *places.get(&(d.layout.root, id))?));
    let row = views_window::tabs(&d.layout, &d.open, w);
    row.into_iter()
        .map(at)
        .collect::<Option<_>>()
        .unwrap_or_default()
}

impl Carrying {
    fn in_hand(&self) -> bool {
        self.carried.as_ref().is_some_and(Carry::held)
    }

    pub(crate) fn stale(&mut self) {
        (self.looked_up, self.last_asked) = (None, None);
        self.solved.clear();
    }

    fn place(&mut self, l: &Live, scene: &Scene, tabs: &TabPlaces, p: Pt) -> Option<(Place, Rect)> {
        (self.tab, self.as_guest) = (None, None);
        if scene.is_expanded() {
            return None;
        }
        if let Some(from) = &self.pulled {
            let own = scene.windows.iter().find(|w| w.id == from.win)?;
            if own.rect.contains(p) || matches!(from.what, Pull::Stays(_)) {
                return None;
            }
        }
        let own = |d: &&Drawn| d.layout.root == self.chat;
        let from = l.sections.iter().find(own);
        let crosses = match self.held {
            Held::Card(_) => self.pulled.is_none(),
            held => from.is_some_and(|d| !landing::windows_that_cross(d, held).is_empty()),
        };
        let others = (l.sections.iter())
            .filter(|d| crosses && !own(d) && d.layout.root != crate::derive::NO_CHAT);
        for d in l
            .sections
            .iter()
            .filter(own)
            .chain(others)
            .collect::<Vec<_>>()
        {
            let by = l.ui.slid.by(&d.layout);
            match self.place_in(&l.ui.slid.drawn(d), from.filter(|_| crosses), by, tabs, p) {
                Asked::Here(t, r) => return Some((Place::In(d.layout.root, t), r)),
                Asked::Home => return None,
                Asked::Next => {}
            }
        }
        let Held::Card(Card::View(_)) = self.held else {
            return None;
        };
        Some((Place::Free, self.floats(p)))
    }

    fn place_in(
        &mut self,
        d: &Drawn,
        crosses_from: Option<&Drawn>,
        aside: f32,
        tabs: &TabPlaces,
        p: Pt,
    ) -> Asked {
        let chat = d.layout.root;
        let over = landing::over(d, p);
        if chat != self.chat && !over {
            return Asked::Next;
        }
        let guest = (crosses_from.filter(|from| from.layout.root != chat))
            .and_then(|from| landing::guest(from, self.held, d));
        let (d, held) = guest
            .as_ref()
            .map_or((d, self.held), |(d, held)| (d, *held));
        self.as_guest = guest.is_some().then_some(held);
        let now = (self.solved.entry(chat)).or_insert_with(|| section::solve(&d.layout));
        if matches!(held, Held::Card(_)) && d.frame().contains(p) {
            let places = tabs.borrow();
            let may = |w| landing::fits(&d.layout, held, w);
            let row = (places.iter()).filter(|(k, _)| k.0 == chat && may(k.1));
            if let Some(tab) = landing::hidden_tab(d, now, row.map(|(k, t)| (k.1, t.rect)), p) {
                self.tab = Some((chat, tab));
                return Asked::Home;
            }
            self.peek.off();
        }
        let row = own_row(d, held, tabs);
        if let Some(t) = landing::target(d, now, held, &row, p) {
            if self
                .last_asked
                .as_ref()
                .is_none_or(|(at, _)| *at != (chat, t))
            {
                let got = landing::preview(d, held, t, &row);
                let home = |s: SectionLayout| SectionLayout {
                    x: s.x - f64::from(aside),
                    ..s
                };
                self.last_asked = Some(((chat, t), got.and_then(|(s, r)| Some((home(s), r?)))));
            }
            let got = self.last_asked.as_ref().and_then(|(_, got)| got.as_ref());
            return got.map_or(Asked::Home, |(_, r)| Asked::Here(t, *r));
        }
        if !matches!(held, Held::Card(_)) {
            return match over || crosses_from.is_none() {
                true => Asked::Home,
                false => Asked::Next,
            };
        }
        let window =
            (now.tiles.iter()).any(|(t, r)| matches!(t, SectionTile::Views(_)) && r.contains(p));
        match d.frame().contains(p) && (self.tiled || window) {
            true => Asked::Home,
            false => Asked::Next,
        }
    }

    fn floats(&self, p: Pt) -> Rect {
        let (x, y) = (self.carried.as_ref()).map_or((0., 0.), Carry::grab);
        let r = Rect {
            x: p.0 - x,
            y: p.1 - y,
            ..self.let_go_at
        };
        match (&self.pulled, &self.small) {
            (Some(p), Some(s)) if matches!(p.what, Pull::Figure { .. }) => {
                let (w, h) = s.size;
                Rect { w, h, ..r }
            }
            (Some(_), _) => {
                let (w, h) = place::LOOSE_MIN;
                Rect { w, h, ..r }
            }
            (None, _) => r,
        }
    }

    fn real(&self) -> Held {
        match (self.held, self.pulled.as_ref().map(|p| &p.what)) {
            (Held::Tab(w), _) => Held::Tile(SectionTile::Views(w)),
            (_, Some(Pull::Undock { head: n })) => Held::Tile(SectionTile::Branch(*n)),
            (h, _) => h,
        }
    }
}

impl Workbench {
    pub(crate) fn start_carry(
        &mut self,
        held: Held,
        chat: NodeId,
        at: Point<Pixels>,
        small: Option<Small>,
        cx: &mut Context<Self>,
    ) {
        self.motion.finish();
        self.drop_carry(cx);
        let home = match &small {
            Some(s) => Some(s.from),
            None => standing(&self.scene, chat, held).map(|(r, _)| r),
        };
        let Some(home) = home else {
            return;
        };
        (self.glide, self.section_fit, self.camera_auto) = (None, None, false);
        self.carrying = Some(Carrying {
            held,
            chat,
            pressed_at: at,
            pointer: at,
            double: false,
            small,
            pulled: None,
            carried: None,
            looked_up: None,
            tiled: match held {
                Held::Card(v) => tiled(&self.scene, v),
                _ => false,
            },
            solved: HashMap::new(),
            last_asked: None,
            as_guest: None,
            tab: None,
            peek: Peek::default(),
            opened_stacks: vec![],
            let_go_at: home,
            drawn_scale: 1.,
            _keys: None,
        });
    }

    pub(crate) fn start_tab_carry(
        &mut self,
        w: ViewsWindowId,
        chat: NodeId,
        tab: Rect,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(d) =
            (self.live_ref()).and_then(|l| l.sections.iter().find(|d| d.layout.root == chat))
        else {
            return;
        };
        let top = views_window::top(&d.layout, &d.open, w);
        let now = section::solve(&d.layout);
        let (Some(tile), Some(win)) = (
            now.tile(SectionTile::Views(top)),
            views_window::find(&d.layout, w),
        ) else {
            return;
        };
        let cards = views_window::open_cards(win, &d.open);
        let small = Small {
            draw: Mini::Views(ViewsWin::at(chat, win, cards, tile)),
            size: (tile.w, tile.h),
            from: tab,
            grab: TAB_GRAB,
            lifted: false,
        };
        self.start_carry(Held::Tab(w), chat, at, Some(small), cx);
    }

    pub(crate) fn grab_card(
        &mut self,
        card: Card,
        at: Point<Pixels>,
        double: bool,
        cx: &mut Context<Self>,
    ) {
        let chat = (self.live_ref()).and_then(|l| {
            let win = viewer::card_win(card);
            let own = (l.sections.iter())
                .find(|d| d.open.views.contains(&card) || d.views.contains(&win))
                .map(|d| d.layout.root);
            let Card::View(view) = card else {
                return own;
            };
            let v = l.model.views.iter().find(|v| v.id == view)?;
            let root = || v.node_id.and_then(|n| l.model.root_of(n));
            own.or_else(root).or(Some(0))
        });
        if let Some(chat) = chat {
            self.start_carry(Held::Card(card), chat, at, None, cx);
            if let Some(c) = &mut self.carrying {
                c.double = double;
            }
        }
    }

    pub(crate) fn carry_pulled(
        &mut self,
        pulled: Pulled,
        chat: NodeId,
        at: Point<Pixels>,
        size: (f32, f32),
        from: Rect,
        cx: &mut Context<Self>,
    ) {
        let Some(mut win) = self.pulled_window(&pulled, size) else {
            return;
        };
        win.carried = true;
        let held = match &pulled.what {
            Pull::Undock { head: n } => Held::Tile(SectionTile::Branch(*n)),
            Pull::Branch { .. } | Pull::Stays(_) => Held::Tile(SectionTile::Branch(0)),
            Pull::Reply { .. } | Pull::Figure { .. } => Held::Card(landing::NEW_CARD),
        };
        let small = Small {
            draw: Mini::Card(CardView::Window(cx.new(|_| win))),
            size,
            from,
            grab: PULL_GRAB,
            lifted: false,
        };
        self.start_carry(held, chat, at, Some(small), cx);
        if let Some(c) = &mut self.carrying {
            c.pulled = Some(pulled);
        }
    }

    pub fn show_carried(&mut self, held: Held, at: Pt, mark: Rect, cx: &mut Context<Self>) {
        let chat = self
            .scene
            .sections
            .first()
            .map_or(0, |s| (s.tiled.as_ref()).map_or(0, |t| t.chat));
        self.start_carry(held, chat, Point::default(), None, cx);
        if let Some(c) = &mut self.carrying {
            let mut on = Carry::new(c.let_go_at, c.let_go_at.w, TAB_GRAB, false, false, true, 0.);
            let to = Place::In(
                chat,
                Target::Beside(SectionTile::Chat, clerse_protocol::TileSide::Right),
            );
            on.over(at, to, mark, 0.);
            on.step(motion::BOX_SETTLE_MS as f64);
            c.carried = Some(on);
        }
    }

    pub(crate) fn in_hand(&self) -> bool {
        self.carrying.as_ref().is_some_and(Carrying::in_hand)
    }

    pub(crate) fn held_tab(&self) -> Option<WinKey> {
        let c = self.carrying.as_ref()?;
        match c.held {
            Held::Tab(w) if c.carried.is_some() => Some((c.chat, w)),
            _ => None,
        }
    }

    pub(crate) fn may_carry(&self) -> bool {
        (self.carrying.as_ref()).is_some_and(|c| c.carried.as_ref().is_none_or(Carry::held))
    }

    #[cfg(test)]
    pub(crate) fn play_held(&mut self) {
        let on = self.carrying.as_mut().and_then(|c| c.carried.as_mut());
        on.expect("something is held").play();
    }

    #[cfg(test)]
    pub(crate) fn pulled_from(&self) -> Option<Rect> {
        self.carrying.as_ref()?.small.as_ref().map(|s| s.from)
    }

    pub(crate) fn carry_moved(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let now = self.now_ms();
        let world = |p| self.drawn_camera().world(p);
        let Some(c) = &self.carrying else {
            return;
        };
        let d = to - c.pressed_at;
        let start = c.carried.is_none() && f32::from(d.x).hypot(f32::from(d.y)) >= CARRY_SLOP;
        let press = world(c.pressed_at);
        let Some(c) = &mut self.carrying else {
            return;
        };
        c.pointer = to;
        if start {
            let home = c.let_go_at;
            let (wide, grab) = match &c.small {
                Some(s) => (s.size.0, s.grab),
                None => (home.w, (press.0 - home.x, press.1 - home.y)),
            };
            let home_free = matches!(c.held, Held::Card(_)) && !c.tiled && c.small.is_none();
            let still = glide_ms(1) == 0.;
            c.carried = Some(Carry::new(
                home,
                wide,
                grab,
                c.small.is_some(),
                home_free,
                still,
                now,
            ));
            if let Held::Card(v) = c.held
                && tiled(&self.scene, v)
            {
                c.let_go_at = place::pulled_out(home);
            }
            let this = cx.entity().downgrade();
            let hears = cx.intercept_keystrokes(move |e, _, cx| {
                if e.keystroke.key == "escape" {
                    let ended = this
                        .update(cx, super::super::app::workbench::Workbench::carry_home)
                        .unwrap_or(false);
                    if ended {
                        cx.stop_propagation();
                    }
                }
            });
            c._keys = Some((hears, self.shells.escape_ends_a_drag()));
            self.box_fade = None;
            self.dim_pulled(true, cx);
        }
        if self.in_hand() {
            cx.notify();
        }
    }

    fn dim_pulled(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(p) = (self.carrying.as_ref()).and_then(|c| c.pulled.as_ref()) else {
            return;
        };
        if let Some(w) = self.windows.get(&p.win) {
            let item = on.then_some(p.item);
            let figure = match &p.what {
                Pull::Figure { node, block, .. } => Some((*node, block.clone())),
                _ => None,
            };
            w.update(cx, |w, cx| {
                match figure {
                    Some(f) => w.figures.borrow_mut().set_held(on.then_some(f)),
                    None => w.pulled = item,
                }
                cx.notify();
            });
        }
    }

    pub(crate) fn carry_home(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.in_hand() {
            self.carrying.take_if(|c| c.carried.is_none());
            return false;
        }
        if !self.on_canvas() {
            self.drop_carry(cx);
        }
        let now = self.now_ms();
        if let Some(c) = &mut self.carrying {
            c.go_home(now);
        }
        self.tabs_back();
        self.suppress_head_click = true;
        cx.notify();
        true
    }

    pub(crate) fn carry_released(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if !self.in_hand() {
            return false;
        }
        if !self.on_canvas() {
            return self.carry_home(cx);
        }
        self.carry_moved(at, cx);
        let (p, now) = (self.drawn_camera().world(at), self.now_ms());
        let views = CardViews {
            windows: &self.windows,
            terminals: &self.terminals,
        };
        let Source::Live(l) = &mut self.source else {
            return false;
        };
        let Some(c) = &mut self.carrying else {
            return false;
        };
        let place = c.place(l, &self.scene, &self.tab_places, p);
        let over_own = (c.pulled.as_ref())
            .and_then(|f| self.windows.get(&f.win))
            .is_some_and(|w| w.read(cx).rect().contains(p));
        match place {
            Some((to, rect)) => {
                let lifted = standing(&self.scene, c.chat, c.real()).map_or(rect, |(r, _)| r);
                c.let_go_at = lifted;
                if put_down(l, &self.scene, c, to, rect, &mut self.arriving) {
                    if let (Held::Card(v), Place::In(_, Target::Symbol(_))) = (c.held, to)
                        && c.small.is_none()
                    {
                        c.lift(views.get(viewer::card_win(v)), lifted);
                    }
                    if let Some(on) = &mut c.carried {
                        on.over(p, to, rect, now);
                        on.let_go(to, rect, now);
                    }
                    c._keys = None;
                } else {
                    c.go_home(now);
                }
                l.dirty = true;
                let stays_in_section = matches!(to, Place::In(at, _) if at == c.chat);
                let went_out = c.landing_kept() && !stays_in_section;
                let key = c.landed_in(to).filter(|_| went_out);
                if let (Place::In(chat, _), Some(held), true) = (to, c.as_guest, c.landing_kept()) {
                    (c.chat, c.held) = (chat, held);
                }
                self.keep_camera = went_out;
                if let Some(key) = key {
                    self.select_landed(key, cx);
                }
            }
            None => {
                if let Some(Pull::Stays(why)) = c.pulled.as_ref().map(|p| &p.what)
                    && !over_own
                {
                    l.model.status = (*why).into();
                    l.dirty = true;
                }
                c.go_home(now);
            }
        }
        self.tabs_back();
        cx.notify();
        true
    }

    fn select_landed(&mut self, key: WinKey, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && l.selected_section() != Some(key.0)
        {
            l.model.select_newest_shown(key.0);
        }
        self.light_views(key);
        cx.notify();
    }

    fn tabs_back(&mut self) {
        if let Some(l) = self.live_mut()
            && !l.ui.peeked.is_empty()
        {
            l.ui.peeked.clear();
            l.dirty = true;
        }
    }

    fn peek_frame(&mut self, now: f64) -> bool {
        let views = CardViews {
            windows: &self.windows,
            terminals: &self.terminals,
        };
        let Source::Live(l) = &mut self.source else {
            return false;
        };
        let Some(c) = self.carrying.as_mut().filter(|c| c.in_hand()) else {
            return false;
        };
        let Some((chat, tab)) = c.tab else {
            return false;
        };
        if !c.peek.over((chat, tab), now) {
            return true;
        }
        let Some(d) = l.sections.iter().find(|d| d.layout.root == chat) else {
            return false;
        };
        c.opened_stacks
            .insert(0, (chat, views_window::top(&d.layout, &d.open, tab)));
        if let Held::Card(v) = c.held
            && c.small.is_none()
            && d.open.views.contains(&v)
            && let Some(own) = views_window::of_card(&d.layout, v)
            && views_window::tabs(&d.layout, &d.open, tab).contains(&own.id)
            && let Some((at, _)) = standing(&self.scene, chat, c.held)
        {
            c.lift(views.get(viewer::card_win(v)), at);
        }
        c.tab = None;
        l.ui.peeked.push((chat, tab));
        l.dirty = true;
        true
    }

    pub(crate) fn carry_clicked(&mut self) {
        let Some(c) = self.carrying.take_if(|c| c.carried.is_none()) else {
            return;
        };
        if let Held::Card(card @ Card::View(v)) = c.held
            && c.double
            && tiled(&self.scene, card)
            && let Some(l) = self.live_mut()
        {
            crate::views::drag::max_toggle(l, v);
        }
    }

    pub(crate) fn drop_carry(&mut self, cx: &mut Context<Self>) {
        self.dim_pulled(false, cx);
        self.tabs_back();
        let now = self.now_ms();
        let Some(c) = self.carrying.take() else {
            return;
        };
        let Some(on) = &c.carried else {
            return;
        };
        self.box_fade = on.fade_box(now);
        if c.small.as_ref().is_none_or(|s| s.lifted) {
            let wins = standing(&self.scene, c.chat, c.real()).map_or(vec![], |(_, w)| w);
            self.rescale_held(&wins, c.drawn_scale, 1., cx);
        }
    }

    fn rescale_held(&self, wins: &[WinId], from: f32, to: f32, cx: &Context<Self>) {
        let zoom = self.drawn_camera().zoom;
        let ratio = nested_zoom(zoom * to) / nested_zoom(zoom * from);
        if ratio == 1. {
            return;
        }
        for w in wins.iter().filter_map(|id| self.windows.get(id)) {
            let s = &w.read(cx).scroll;
            s.set_offset(s.offset() * ratio);
        }
    }

    pub(crate) fn carry_frame(
        &mut self,
        shown: &Shown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<InHand>, Option<(Rect, f32)>) {
        let now = self.now_ms();
        let hand = self.hand_frame(shown, now, cx);
        let waits = self.peek_frame(now);
        if let Some(h) = hand {
            let mut mark = None;
            if let Some(on) = self.carrying.as_ref().and_then(|c| c.carried.as_ref()) {
                let opacity = on.box_opacity(now);
                if opacity > 0. {
                    mark = Some((on.box_at(now), opacity));
                }
                let rests = on.landed(now) && self.waits_for_note();
                if (on.running(now) && !rests) || waits {
                    window.request_animation_frame();
                }
            }
            return (Some(h), mark);
        }
        self.box_fade.take_if(|f| f.opacity(now) <= 0.);
        let mark = self.box_fade.map(|f| (f.rect, f.opacity(now)));
        if mark.is_some() {
            window.request_animation_frame();
        }
        (None, mark)
    }

    fn hand_frame(&mut self, shown: &Shown, now: f64, cx: &mut Context<Self>) -> Option<InHand> {
        let cam = self.drawn_camera();
        let p = cam.world(self.carrying.as_ref()?.pointer);
        let waits_for_note = self.waits_for_note();
        let c = self.carrying.as_mut()?;
        c.carried.as_ref()?;
        let mut home = standing(&self.scene, c.chat, c.real());
        let landing = !c.in_hand();
        if landing
            && let Some(s) = &c.small
            && (c.carried.as_ref()).is_some_and(|on| on.goes_in() || s.lifted && on.goes_home())
            && let Some((r, _)) = &home
        {
            let was_mini = !s.lifted;
            c.carried.as_mut()?.becomes((r.w, r.h));
            (c.small, c.let_go_at) = (None, *r);
            if was_mini {
                c.drawn_scale = 1.;
            }
        }
        if c.small.is_none() && home.is_none() {
            self.drop_carry(cx);
            return None;
        }
        if let Source::Live(l) = &self.source
            && !landing
            && c.looked_up != Some(p)
        {
            let place = c.place(l, &self.scene, &self.tab_places, p);
            c.looked_up = Some(p);
            let on = c.carried.as_mut()?;
            let at_home = c.small.as_ref().map(|s| s.from);
            let at_home = at_home.or(home.as_ref().map(|h| h.0))?;
            on.home_is(at_home);
            let (to, rect) = place.unwrap_or((Place::Home, at_home));
            on.over(p, to, rect, now);
        }
        let on = c.carried.as_mut()?;
        on.step(now);
        if landing
            && c.small.is_none()
            && let Some((r, _)) = &home
            && (*r != c.let_go_at || !on.goes_in())
        {
            on.lands_at(*r);
        }
        if on.landed(now) && !waits_for_note && (on.free_landed() || !shown.moving) {
            self.drop_carry(cx);
            return None;
        }
        let pose = on.pose(now);
        let was = std::mem::replace(&mut c.drawn_scale, pose.scale);
        if let Some(s) = &c.small {
            if s.lifted
                && let Mini::Card(CardView::Window(w)) = &s.draw
            {
                let ratio = nested_zoom(cam.zoom * pose.scale) / nested_zoom(cam.zoom * was);
                if ratio != 1. {
                    let scroll = &w.read(cx).scroll;
                    scroll.set_offset(scroll.offset() * ratio);
                }
            }
            return Some(InHand {
                pose,
                size: if s.lifted { pose.size } else { s.size },
                windows: vec![],
                views: match &s.draw {
                    Mini::Views(v) => Some(v.clone()),
                    Mini::Card(_) => None,
                },
                mini: match &s.draw {
                    Mini::Card(w) => Some(w.clone()),
                    Mini::Views(_) => None,
                },
                small: true,
            });
        }
        let (rect, wins) = home.take()?;
        let views = match c.real() {
            Held::Tile(SectionTile::Views(id)) => (self.scene.sections.iter())
                .flat_map(|s| s.tiled.iter().flat_map(|t| &t.views))
                .find(|v| (v.chat, v.id) == (c.chat, id))
                .cloned(),
            _ => None,
        };
        let section = (self.scene.windows.iter())
            .find(|w| wins.contains(&w.id))
            .and_then(|w| w.section);
        let glide = section
            .and_then(|s| shown.eased.get(&s))
            .filter(|_| landing);
        let card = matches!(c.held, Held::Card(_));
        let tile = match glide {
            _ if card => Rect {
                w: pose.size.0,
                h: pose.size.1,
                ..rect
            },
            Some(&e) => lerp(c.let_go_at, rect, e),
            None => rect,
        };
        let windows = (wins.iter())
            .filter_map(|id| {
                let shown = (!card)
                    .then(|| shown.rects.iter().find(|(w, _)| landing && w == id))
                    .flatten();
                let end = self.scene.windows.iter().find(|w| w.id == *id)?.rect;
                Some((*id, in_tile(shown.map(|(_, r)| *r), end, rect, tile)))
            })
            .collect();
        self.rescale_held(&wins, was, pose.scale, cx);
        Some(InHand {
            pose,
            size: (tile.w, tile.h),
            windows,
            views,
            mini: None,
            small: false,
        })
    }

    fn waits_for_note(&self) -> bool {
        let to_free = |a: &Arriving| matches!(a.to, Goes::Free(_));
        self.arriving.as_ref().is_some_and(to_free)
            && (self.carrying.as_ref())
                .is_some_and(|c| c.pulled.is_some() && c.small.is_some() && c.landing_kept())
    }

    pub(crate) fn figure_is_asked_for(&self, node: NodeId, block: &str) -> bool {
        let makes = |c: &Call| {
            matches!(c, Call::ViewCreate { item, .. }
                if item.node_id == Some(node) && item.path.as_deref() == Some(block))
        };
        (self.arriving.as_ref()).is_some_and(|a| a.asked.iter().any(makes))
    }

    pub(crate) fn place_arrived(&mut self) {
        let (now, waits_for_note) = (self.now_ms(), self.waits_for_note());
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let refused = l.model.take_refused();
        let refused =
            (self.arriving.as_ref()).is_some_and(|a| a.asked.iter().any(|c| refused.contains(c)));
        if (refused || !l.model.connected)
            && let Some(c) = self.carrying.as_mut().filter(|_| waits_for_note)
        {
            c.go_home(now);
        }
        let lost = !l.model.connected
            && (self.arriving.as_ref()).is_some_and(|a| matches!(a.what, Comes::Figure { .. }));
        if refused || lost {
            self.arriving = None;
        }
        let Some(a) = &self.arriving else {
            return;
        };
        let (held, made_by) = match &a.what {
            &Comes::Branch(n) => {
                let open = |m: &clerse_protocol::Node| m.id == n && !m.content.docked;
                if !l.model.nodes.iter().any(open) {
                    return;
                }
                let by = Call::BranchDock {
                    node_id: n,
                    docked: true,
                };
                (Held::Tile(SectionTile::Branch(n)), by)
            }
            &Comes::NewBranch { message, after } => {
                let made = (l.model.nodes.iter())
                    .filter(|n| n.id > after && n.is_branch())
                    .find(|n| n.content.branch_of == Some(message));
                let Some(n) = made.map(|n| n.id) else {
                    return;
                };
                let by = Call::NodeDelete { node_id: n };
                if !l.model.takes_back(&by) {
                    return;
                }
                (Held::Tile(SectionTile::Branch(n)), by)
            }
            &Comes::Note { reply, after } => {
                let note = (l.model.views.iter())
                    .filter(|v| v.id > after && v.node_id == Some(reply))
                    .find(|v| v.item.kind == clerse_protocol::ViewKind::Note);
                let Some(v) = note else {
                    return;
                };
                (
                    Held::Card(Card::View(v.id)),
                    Call::ViewDelete { view_id: v.id },
                )
            }
            Comes::Figure { node, block } => {
                let Some((v, made_by)) = l.model.figure_there(*node, block) else {
                    return;
                };
                (Held::Card(Card::View(v)), made_by)
            }
        };
        let Some(a) = self.arriving.take() else {
            return;
        };
        l.dirty = true;
        match (a.to, held) {
            (Goes::In(target), _) => {
                let Some(d) = l.sections.iter().find(|d| d.layout.root == a.chat) else {
                    return;
                };
                let Some((layout, _)) = landing::preview(d, held, target, &[]) else {
                    return;
                };
                let (drawn, new) = section::moves(
                    &l.sections,
                    std::slice::from_ref(&d.layout),
                    vec![layout],
                    mover(d),
                );
                let calls = l.model.arrange_into(&drawn, &new, &made_by);
                l.send_all(calls);
            }
            (Goes::Free(rect), Held::Card(Card::View(v))) => {
                let rect = l.without_way(viewer::view_win(v), a.chat, rect);
                if let Some(v) = l.model.views.iter_mut().find(|o| o.id == v) {
                    v.place = Some(place::place_of(rect));
                }
                l.send_all(vec![place::loose_at(v, rect)]);
            }
            (Goes::Free(_), _) => {}
        }
        if let Some(c) = (self.carrying.as_mut()).filter(|c| c.landing_kept())
            && let Some(Pull::Reply { .. } | Pull::Branch { .. } | Pull::Figure { .. }) =
                c.pulled.as_ref().map(|p| &p.what)
        {
            c.held = held;
        }
    }
}

impl Carrying {
    fn lift(&mut self, w: Option<CardView>, at: Rect) {
        self.small = w.map(|w| Small {
            draw: Mini::Card(w),
            size: (at.w, at.h),
            from: at,
            grab: (self.carried.as_ref()).map_or((0., 0.), Carry::grab),
            lifted: true,
        });
    }

    fn landed_in(&self, to: Place) -> Option<WinKey> {
        let Place::In(chat, target) = to else {
            return None;
        };
        if let Some(Held::Tile(SectionTile::Views(id))) = self.as_guest {
            return Some((chat, id));
        }
        let Held::Card(v) = self.held else {
            return None;
        };
        let (layout, _) = self.last_asked.as_ref()?.1.as_ref()?;
        let w = views_window::of_card(layout, v)?;
        (!matches!(target, Target::Symbol(_))).then_some((chat, w.id))
    }

    pub(crate) fn lands_loose(&self, id: WinId) -> bool {
        matches!(self.held, Held::Card(c) if viewer::card_win(c) == id)
            && self.carried.as_ref().is_some_and(Carry::free_landed)
    }

    fn landing_kept(&self) -> bool {
        (self.carried.as_ref()).is_some_and(|on| !on.held() && !on.goes_home())
    }

    fn before(&self, d: &Drawn) -> SectionLayout {
        let own = self.opened_stacks.iter().filter(|k| k.0 == d.layout.root);
        own.fold(d.layout.clone(), |s, k| {
            landing::tab_back(&s, k.1, &d.home, &d.open)
        })
    }

    fn go_home(&mut self, now: f64) {
        self._keys = None;
        if let Some(on) = &mut self.carried {
            let home = on.home();
            on.let_go(Place::Home, home, now);
        }
    }
}

fn in_tile(shown: Option<Rect>, end: Rect, whole: Rect, now: Rect) -> Rect {
    if let Some(r) = shown.filter(|r| *r != end) {
        return Rect {
            x: r.x - now.x,
            y: r.y - now.y,
            ..r
        };
    }
    let (kx, ky) = (now.w / whole.w.max(1.), now.h / whole.h.max(1.));
    Rect {
        x: (end.x - whole.x) * kx,
        y: (end.y - whole.y) * ky,
        w: end.w * kx,
        h: end.h * ky,
    }
}

fn name_of(scene: &Scene, s: &SectionLayout, t: SectionTile) -> String {
    let title = |id: WinId| {
        let w = scene.windows.iter().find(|w| w.id == id);
        w.map_or_else(String::new, |w| w.title.clone())
    };
    match t {
        SectionTile::Views(id) => {
            views_window::find(s, id).map_or_else(String::new, views_window::name)
        }
        SectionTile::Agents(_) => "agents window".into(),
        SectionTile::Shells(_) => "shells window".into(),
        SectionTile::Chat => title(s.root as WinId),
        SectionTile::Branch(n) => title(n as WinId),
    }
}

fn put_down(
    l: &mut Live,
    scene: &Scene,
    c: &Carrying,
    to: Place,
    rect: Rect,
    arriving: &mut Option<Arriving>,
) -> bool {
    if let Some(p) = &c.pulled {
        let to = match to {
            Place::In(_, t) => Goes::In(t),
            _ => Goes::Free(rect),
        };
        let chat = c.chat;
        *arriving = pull_out(l, &p.what).map(|(what, asked)| Arriving {
            chat,
            what,
            to,
            asked,
        });
        return arriving.is_some();
    }
    let Place::In(chat, target) = to else {
        if let (Held::Card(Card::View(v)), Place::Free) = (c.held, to) {
            return float_card(l, v, c.chat, rect);
        }
        return false;
    };
    let layout = c.last_asked.as_ref().and_then(|(_, got)| got.as_ref());
    let (Some((layout, _)), Some(d)) = (
        layout.cloned(),
        l.sections.iter().find(|d| d.layout.root == chat).cloned(),
    ) else {
        return false;
    };
    let (tile, tab) = match c.held {
        Held::Card(card) if chat != c.chat => {
            return cross_card(l, card, c, &d, layout, target);
        }
        held if chat != c.chat => return cross_windows(l, held, c.chat, &d, layout),
        Held::Card(card) => {
            let mut layout = layout;
            let left =
                views_window::of_card(&d.layout, card).filter(|_| d.open.views.contains(&card));
            if let Some(w) = left.filter(|w| c.opened_stacks.contains(&(chat, w.id))) {
                layout = landing::left_stack(layout, w.id, card, &d.home, &d.open);
            }
            let was = c.before(&d);
            return tile_card(l, card, &d, &was, layout, target);
        }
        Held::Tile(t) => (t, false),
        Held::Tab(w) => (SectionTile::Views(w), true),
    };
    let name = name_of(scene, &d.layout, tile);
    let (label, said) = match target {
        Target::Stack(on) => {
            let on = name_of(scene, &d.layout, SectionTile::Views(on));
            (
                format!("stack {name}"),
                format!("{name} is a tab beside {on} now (u undoes)"),
            )
        }
        Target::Row(_) => (
            "move a tab".into(),
            format!("{name} moved in the row (u undoes)"),
        ),
        _ if tab => (
            format!("unstack {name}"),
            format!("{name} has a place of its own (u undoes)"),
        ),
        _ => ("move a tile".into(), format!("{name} moved (u undoes)")),
    };
    let moved = arrange_live(l, &d.layout, layout, mover(&d), &label);
    if moved {
        l.model.status = said;
    }
    moved
}

fn mover(d: &Drawn) -> Mover {
    Mover {
        section: d.id,
        dir: None,
    }
}

fn pull_out(l: &mut Live, what: &Pull) -> Option<(Comes, Vec<Call>)> {
    let (calls, comes) = match what {
        Pull::Undock { head } => {
            let n = l.model.nodes.iter().find(|n| n.id == *head);
            let name = n.map_or_default(crate::derive::branch_name);
            let calls = l.model.dock_branch(*head, false, &name);
            (calls, Comes::Branch(*head))
        }
        Pull::Branch {
            message, options, ..
        } => {
            let nodes = &l.model.nodes;
            let first = nodes.iter().find(|n| n.id == *message);
            let comes = Comes::NewBranch {
                message: first.and_then(|n| n.content.resend_of).unwrap_or(*message),
                after: nodes.iter().map(|n| n.id).max().unwrap_or(0),
            };
            (l.model.branch_beside(*message, options.clone()), comes)
        }
        Pull::Reply { node, text } => {
            let after = l.model.views.iter().map(|v| v.id).max().unwrap_or(0);
            let comes = Comes::Note {
                reply: *node,
                after,
            };
            (l.model.reply_to_note(*node, text), comes)
        }
        Pull::Figure {
            node,
            block,
            source,
        } => {
            let comes = Comes::Figure {
                node: *node,
                block: block.clone(),
            };
            (l.model.figure_out(*node, block, source), comes)
        }
        Pull::Stays(_) => return None,
    };
    let asked = calls.clone();
    l.send_all(calls);
    (!asked.is_empty()).then_some((comes, asked))
}

fn card_name(l: &Live, card: Card) -> Option<String> {
    match card {
        Card::View(id) => {
            let v = l.model.views.iter().find(|v| v.id == id)?;
            Some(format!("View {}", v.item.title))
        }
        Card::Terminal { terminal } => {
            let t = l.model.terminals.iter().find(|t| t.id == terminal)?;
            Some(crate::derive::terminal_name(t))
        }
    }
}

fn tile_card(
    l: &mut Live,
    card: Card,
    d: &Drawn,
    was: &SectionLayout,
    layout: SectionLayout,
    target: Target,
) -> bool {
    let Some(name) = card_name(l, card) else {
        return false;
    };
    let into = match target {
        Target::Symbol(id) => views_window::find(&d.layout, id).map(views_window::name),
        _ => None,
    };
    let step = (card.view()).and_then(|view| place::step(&l.model, view, None, d.layout.root));
    let (label, said) = match (into, &step) {
        (Some(w), _) => (
            format!("put {name} into {w}"),
            format!("{name} is in {w}, which stays minimised (u undoes)"),
        ),
        (None, Some(_)) => (format!("tile {name}"), format!("{name} tiled (u undoes)")),
        (None, None) => (format!("move {name}"), format!("{name} moved (u undoes)")),
    };
    let moved = match step {
        Some((undo, redo)) => {
            let (drawn, new) = section::moves(
                &l.sections,
                std::slice::from_ref(was),
                vec![layout],
                mover(d),
            );
            let calls = l.model.arrange_with(&drawn, &new, &label, undo, redo);
            let moved = !calls.is_empty();
            l.send_all(calls);
            moved
        }
        None => arrange_live(l, was, layout, mover(d), &label),
    };
    if moved {
        l.ui.card_max.take_if(|v| Card::View(*v) == card);
        l.model.status = said;
    }
    moved
}

fn cross_card(
    l: &mut Live,
    card: Card,
    c: &Carrying,
    d: &Drawn,
    layout: SectionLayout,
    target: Target,
) -> bool {
    let chat = d.layout.root;
    let steps = match card {
        Card::View(view) => place::cross(&l.model, view, chat),
        Card::Terminal { .. } => Some((vec![], vec![])),
    };
    let (Some((undo, redo)), Some(name)) = (steps, card_name(l, card)) else {
        return false;
    };
    let into = match target {
        Target::Symbol(id) => views_window::find(&d.layout, id).map(views_window::name),
        _ => None,
    };
    let (label, said) = match into {
        Some(w) => (
            format!("put {name} into {w}"),
            format!("{name} is in {w}, which stays minimised (u undoes)"),
        ),
        None => {
            let to = viewer::chat_name(&l.model, chat);
            let verb = if c.tiled { "move" } else { "tile" };
            (
                format!("{verb} {name}"),
                format!("{name} moved to the section of {to} (u undoes)"),
            )
        }
    };
    let (mut was, mut changed) = (vec![c.before(d)], vec![layout]);
    if let Some(from) = l.sections.iter().find(|s| s.layout.root == c.chat) {
        let before = c.before(from);
        changed.push(landing::without(from, &before, card));
        was.push(before);
    }
    let (drawn, new) = section::moves(&l.sections, &was, changed, mover(d));
    let calls = l.model.arrange_with(&drawn, &new, &label, undo, redo);
    let moved = !calls.is_empty();
    l.send_all(calls);
    if moved {
        l.ui.card_max.take_if(|v| Card::View(*v) == card);
        l.model.status = said;
    }
    moved
}

fn cross_windows(l: &mut Live, held: Held, from: NodeId, d: &Drawn, layout: SectionLayout) -> bool {
    let Some(from) = l.sections.iter().find(|s| s.layout.root == from) else {
        return false;
    };
    let all = landing::windows_that_cross(from, held);
    let name = match all[..] {
        [id] => views_window::find(&from.layout, id).map_or_else(String::new, views_window::name),
        _ => format!("{} terminal windows", all.len()),
    };
    let was = [d.layout.clone(), from.layout.clone()];
    let changed = vec![layout, landing::without_windows(from, held)];
    let (drawn, new) = section::moves(&l.sections, &was, changed, mover(d));
    let calls = l.model.arrange(&drawn, &new, Some(&format!("move {name}")));
    let moved = !calls.is_empty();
    l.send_all(calls);
    if moved {
        let to = viewer::chat_name(&l.model, d.layout.root);
        l.model.status = format!("{name} moved to the section of {to} (u undoes)");
    }
    moved
}

fn float_card(l: &mut Live, view: ViewId, chat: NodeId, rect: Rect) -> bool {
    let Some(v) = l.model.views.iter().find(|v| v.id == view) else {
        return false;
    };
    let (name, loose) = (v.item.title.clone(), v.place.is_some());
    let label = if loose {
        format!("move View {name}")
    } else {
        format!("pull View {name} out")
    };
    let rect = l.without_way(viewer::view_win(view), chat, rect);
    let calls = place::put(&mut l.model, view, Some(rect), chat, &label);
    let moved = !calls.is_empty();
    if moved {
        l.model.show_views(&calls);
        l.ui.card_max.take_if(|v| *v == view);
        if !loose {
            l.model.status = format!("View {name} pulled out of the section: it floats (u undoes)");
        }
    }
    l.send_all(calls);
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_new_to_the_section_moves_with_its_tile() {
        let r = |x, y, w, h| Rect { x, y, w, h };
        let (end, held) = (r(500., 100., 600., 200.), r(300., 700., 300., 400.));
        assert_eq!(in_tile(Some(end), end, end, held), r(0., 0., 300., 400.));
        assert_eq!(in_tile(None, end, end, held), r(0., 0., 300., 400.));
        let on_its_way = r(310., 680., 320., 380.);
        assert_eq!(
            in_tile(Some(on_its_way), end, end, held),
            r(10., -20., 320., 380.)
        );
        let part = r(800., 200., 300., 100.);
        assert_eq!(
            in_tile(Some(part), part, end, held),
            r(150., 200., 150., 200.)
        );
    }
}
