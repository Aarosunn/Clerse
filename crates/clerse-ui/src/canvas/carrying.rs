//! The workbench's half of the one drag (`canvas::carry`): what is in the hand, which place the
//! pointer means, how it is drawn, and what letting go does.
//!
//! **A drag starts with [`Workbench::start_carry`]**: the pointer went down on a [`Held`] of a
//! chat. It is a click until the pointer travelled [`CARRY_SLOP`]. Something with nothing on
//! screen to lift (a tab of a stack, a message) is carried as a miniature ([`Mini`]).
//!
//! The places are `canvas::landing`'s, asked for only when the pointer is on another point of
//! the canvas, and laid out only when it means another place: at most one layout per pointer
//! move, none while it rests. The scene is not derived again until the drop.
//!
//! A release is one undo step. Esc, a lost release and a window that loses the focus send it
//! home and change nothing.

use std::collections::HashMap;

use clerse_protocol::{
    Call, NodeId, SectionLayout, SectionTile, TurnOptions, ViewId, ViewsWindowId,
};
use clerse_theme::motion;
use clerse_theme::tokens::{PULL_GRAB, TAB_GRAB};
use gpui::{AppContext as _, Context, Entity, Pixels, Point, Window};

use crate::app::workbench::{Source, Workbench, glide_ms};
use crate::canvas::carry::{Carry, Peek, Place, Pose, Pt};
use crate::canvas::drag::{arrange_live, moves};
use crate::canvas::landing::{self, Held, TabAt, Target};
use crate::canvas::motion::{Shown, lerp};
use crate::canvas::paint::nested_zoom;
use crate::canvas::relax::Mover;
use crate::canvas::scene::{Rect, Scene, Win, WinId};
use crate::canvas::section::{self, Drawn, Solved};
use crate::canvas::views_window::{self, ViewsWin};
use crate::chat::live::Live;
use crate::chat::window::ThreadWindow;
use crate::viewer::{self, place};
use crate::views::window::{TabPlaces, WinKey};

/// Screen px the pointer travels before a press is a drag (`winDrag`: 5).
pub const CARRY_SLOP: f32 = 5.;

/// What is drawn in the hand when there is no window to lift.
pub(crate) enum Mini {
    /// A chat window or a note.
    Window(Entity<ThreadWindow>),
    /// A Views window.
    Views(ViewsWin),
}

/// A miniature and what it grows out of.
pub(crate) struct Small {
    pub draw: Mini,
    pub size: (f32, f32),
    /// The tab or message it grows out of (canvas px).
    pub from: Rect,
    /// From its corner to the point it is held by.
    pub grab: Pt,
    /// It is the window itself, whose place is not drawn just now: back there, it is that again.
    pub lifted: bool,
}

/// A message, reply or version on its way out of its window (`app::workbench::versions`).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Pulled {
    /// The window and item it is pulled out of.
    pub win: WinId,
    pub item: usize,
    pub what: Pull,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Pull {
    /// A docked branch: it gets its window back.
    Undock { head: NodeId },
    /// A message of yours: a new branch at it, with its text in the box to change and send.
    Branch {
        message: NodeId,
        text: String,
        options: TurnOptions,
    },
    /// It cannot leave now; the reason is said when it is let go.
    Stays(&'static str),
    /// A reply becomes a note View.
    Reply { node: NodeId, text: String },
}

/// What the pointer holds, from the press to the end of the landing.
pub(crate) struct Carrying {
    held: Held,
    /// The chat whose section it is from.
    chat: NodeId,
    /// The pointer: where it was pressed, and now (window px).
    press: Point<Pixels>,
    to: Point<Pixels>,
    /// The press was a double-click's second.
    double: bool,
    small: Option<Small>,
    pulled: Option<Pulled>,
    /// Past [`CARRY_SLOP`].
    on: Option<Carry>,
    /// The canvas point last looked up; `None`: look again (the sections changed).
    looked: Option<Pt>,
    /// It is a card in a Views window, not a loose one.
    tiled: bool,
    /// The rects of the sections it was over, by chat, until the sections change.
    solved: HashMap<NodeId, Solved>,
    /// The last place asked for, in which chat's section, and what it gives.
    last: Option<((NodeId, Target), Landed)>,
    /// The hidden tab under a held card, as last looked up, and for how long it has been there.
    tab: Option<WinKey>,
    peek: Peek<WinKey>,
    /// What the stacks showed whose tabs it opened, the first one last.
    showed: Vec<WinKey>,
    /// Where the thing stood when it was let go.
    left: Rect,
    /// The scale it was drawn at last: its windows' scroll offsets are screen px. While it is a
    /// miniature its windows are not in the hand, and this is not theirs.
    drawn: f32,
    /// Esc comes here first while it is held.
    _keys: Option<gpui::Subscription>,
}

/// The section with the held thing at a place, and the box it takes there; `None`: no change.
type Landed = Option<(SectionLayout, Rect)>;

/// What a section says to something held over it.
enum Asked {
    Here(Target, Rect),
    /// Nothing to land on, and no other section is asked: it goes home.
    Home,
    /// The next section, then the open canvas.
    Next,
}

/// What is drawn in the hand this frame (`paint::World`).
pub struct InHand {
    pub pose: Pose,
    pub size: (f32, f32),
    /// Its windows, from its corner at full size. They are not drawn at their places.
    pub windows: Vec<(WinId, Rect)>,
    pub views: Option<ViewsWin>,
    /// A miniature window.
    pub mini: Option<Entity<ThreadWindow>>,
    /// It is a miniature: what it is of still stands at its place.
    pub small: bool,
}

/// Something pulled out and let go in a section: it takes its place there once the daemon has
/// made it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Arriving {
    chat: NodeId,
    what: Comes,
    to: Goes,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Goes {
    In(Target),
    /// On the open canvas, at this rect.
    Free(Rect),
}

#[derive(Clone, Debug, PartialEq)]
enum Comes {
    /// A folded branch, unfolded.
    Branch(NodeId),
    /// A branch made at `message` (its first attempt), newer than node `after`.
    NewBranch { message: NodeId, after: NodeId },
    /// The note View of a reply, newer than View `after`.
    Note { reply: NodeId, after: ViewId },
}

/// Where `held` of chat `chat` stands in `scene`, and the windows that go with it. `None`: it is
/// not drawn (closed, minimised, a kind without a window yet).
fn standing(scene: &Scene, chat: NodeId, held: Held) -> Option<(Rect, Vec<WinId>)> {
    let window = |id: WinId| {
        let w = scene.windows.iter().find(|w| w.id == id)?;
        Some((w.rect, vec![id]))
    };
    match held {
        Held::Tile(SectionTile::Branch(n)) => window(n as WinId),
        Held::Card(v) => window(viewer::view_win(v)),
        Held::Tile(SectionTile::Views(id)) | Held::Tab(id) => {
            let mut views = (scene.sections.iter())
                .filter_map(|s| s.tiled.as_ref())
                .flat_map(|t| &t.views);
            let v = views.find(|v| (v.chat, v.id) == (chat, id))?;
            // A card that fills the window hides its siblings: those are not in the scene.
            let drawn = |id: &WinId| scene.windows.iter().any(|w| w.id == *id);
            Some((v.tile(), v.cards.iter().copied().filter(drawn).collect()))
        }
        Held::Tile(t) => {
            let is = |w: &&Win| w.side.key().is_some_and(|k| k.tile() == t);
            window(scene.windows.iter().find(is)?.id)
        }
    }
}

/// Card `v` is a tile of its section, not loose.
fn tiled(scene: &Scene, v: ViewId) -> bool {
    let id = viewer::view_win(v);
    (scene.windows.iter()).any(|w| w.id == id && w.section.is_some())
}

/// The row of held tab `held` in section `d` as drawn; empty when a tab of it is not.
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
    /// Past the slop and not let go yet.
    fn in_hand(&self) -> bool {
        self.on.as_ref().is_some_and(Carry::held)
    }

    /// The sections changed: the place under the pointer is worked out again.
    pub(crate) fn stale(&mut self) {
        (self.looked, self.last) = (None, None);
        self.solved.clear();
    }

    /// The place at canvas point `p`, and its box; `None`: none, so it goes home.
    fn place(&mut self, l: &Live, scene: &Scene, tabs: &TabPlaces, p: Pt) -> Option<(Place, Rect)> {
        self.tab = None;
        if let Some(from) = &self.pulled {
            let own = scene.windows.iter().find(|w| w.id == from.win)?;
            if own.rect.contains(p) || matches!(from.what, Pull::Stays(_)) {
                return None;
            }
        }
        // Its own section, then the others a card may go to (`cardDrag.find`). "New chat" is none:
        // there is no chat to send it with.
        let crosses = matches!(self.held, Held::Card(_)) && self.pulled.is_none();
        let own = |d: &&Drawn| d.layout.root == self.chat;
        let others = (l.sections.iter())
            .filter(|d| crosses && !own(d) && d.layout.root != crate::derive::NO_CHAT);
        for d in l
            .sections
            .iter()
            .filter(own)
            .chain(others)
            .collect::<Vec<_>>()
        {
            match self.place_in(d, tabs, p) {
                Asked::Here(t, r) => return Some((Place::In(d.layout.root, t), r)),
                Asked::Home => return None,
                Asked::Next => {}
            }
        }
        let Held::Card(_) = self.held else {
            return None;
        };
        Some((Place::Free, self.floats(p)))
    }

    /// The place at `p` in section `d` (`cardPlace`). A section the pointer is not over is not laid
    /// out for it, except its own.
    fn place_in(&mut self, d: &Drawn, tabs: &TabPlaces, p: Pt) -> Asked {
        let chat = d.layout.root;
        if chat != self.chat && !landing::over(d, p) {
            return Asked::Next;
        }
        let now = (self.solved.entry(chat)).or_insert_with(|| section::solve(&d.layout));
        if matches!(self.held, Held::Card(_)) && d.frame().contains(p) {
            let places = tabs.borrow();
            let row = places.iter().filter(|(k, _)| k.0 == chat);
            if let Some(tab) = landing::hidden_tab(d, now, row.map(|(k, t)| (k.1, t.rect)), p) {
                self.tab = Some((chat, tab));
                return Asked::Home;
            }
            self.peek.off();
        }
        let row = own_row(d, self.held, tabs);
        if let Some(t) = landing::target(d, now, self.held, &row, p) {
            if self.last.as_ref().is_none_or(|(at, _)| *at != (chat, t)) {
                let got = landing::preview(d, self.held, t, &row);
                self.last = Some(((chat, t), got.and_then(|(s, r)| Some((s, r?)))));
            }
            let got = self.last.as_ref().and_then(|(_, got)| got.as_ref());
            return got.map_or(Asked::Home, |(_, r)| Asked::Here(t, *r));
        }
        if !matches!(self.held, Held::Card(_)) {
            return Asked::Home;
        }
        // Over the rest of a section only a loose card floats, and not over a window.
        let window =
            (now.tiles.iter()).any(|(t, r)| matches!(t, SectionTile::Views(_)) && r.contains(p));
        match d.frame().contains(p) && (self.tiled || window) {
            true => Asked::Home,
            false => Asked::Next,
        }
    }

    /// The rect a card held at `p` floats at.
    fn floats(&self, p: Pt) -> Rect {
        let (x, y) = (self.on.as_ref()).map_or((0., 0.), Carry::grab);
        let r = Rect {
            x: p.0 - x,
            y: p.1 - y,
            ..self.left
        };
        if self.pulled.is_some() {
            let (w, h) = place::LOOSE_MIN;
            Rect { w, h, ..r }
        } else {
            r
        }
    }

    /// What it is once it is out: what stands in for the miniature.
    fn real(&self) -> Held {
        match (self.held, self.pulled.as_ref().map(|p| &p.what)) {
            (Held::Tab(w), _) => Held::Tile(SectionTile::Views(w)),
            (_, Some(Pull::Undock { head: n })) => Held::Tile(SectionTile::Branch(*n)),
            (h, _) => h,
        }
    }
}

impl Workbench {
    /// A drag starts here: the pointer went down at `at` (window px) on `held` of chat `chat`.
    /// What has no window of its own on screen is carried as `small`.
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
        // Like a pan: the camera does not slide on under what is held.
        (self.glide, self.section_fit, self.camera_auto) = (None, None, false);
        self.carrying = Some(Carrying {
            held,
            chat,
            press: at,
            to: at,
            double: false,
            small,
            pulled: None,
            on: None,
            looked: None,
            tiled: match held {
                Held::Card(v) => tiled(&self.scene, v),
                _ => false,
            },
            solved: HashMap::new(),
            last: None,
            tab: None,
            peek: Peek::default(),
            showed: vec![],
            left: home,
            drawn: 1.,
            _keys: None,
        });
    }

    /// Tab `w` of a stack of chat `chat` is held: a miniature of its window grows out of the tab,
    /// which is at `tab` (canvas px).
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

    /// A press on card `view`'s header. `double`: a double-click's second, which fills the Views
    /// window with it if it is let go in place.
    pub(crate) fn grab_card(
        &mut self,
        view: ViewId,
        at: Point<Pixels>,
        double: bool,
        cx: &mut Context<Self>,
    ) {
        let chat = (self.live_ref()).and_then(|l| {
            // Tiled or loose: its section knows it, even when its message is gone.
            let win = viewer::view_win(view);
            let own = (l.sections.iter())
                .find(|d| d.open.views.contains(&view) || d.views.contains(&win));
            let v = l.model.views.iter().find(|v| v.id == view)?;
            let root = || v.node_id.and_then(|n| l.model.root_of(n));
            own.map(|d| d.layout.root).or_else(root).or(Some(0))
        });
        if let Some(chat) = chat {
            self.start_carry(Held::Card(view), chat, at, None, cx);
            if let Some(c) = &mut self.carrying {
                c.double = double;
            }
        }
    }

    /// Something pulled out of its window is held by its miniature.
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
            // Not made yet, or never asked for: no node is 0.
            Pull::Branch { .. } | Pull::Stays(_) => Held::Tile(SectionTile::Branch(0)),
            Pull::Reply { .. } => Held::Card(landing::NEW_CARD),
        };
        let small = Small {
            draw: Mini::Window(cx.new(|_| win)),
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

    /// Screenshots: `held` in the hand at canvas point `at`, the box at `mark`.
    pub fn show_carried(&mut self, held: Held, at: Pt, mark: Rect, cx: &mut Context<Self>) {
        let chat = self
            .scene
            .sections
            .first()
            .map_or(0, |s| (s.tiled.as_ref()).map_or(0, |t| t.chat as NodeId));
        self.start_carry(held, chat, Point::default(), None, cx);
        if let Some(c) = &mut self.carrying {
            let mut on = Carry::new(c.left, c.left.w, TAB_GRAB, false, true, 0.);
            on.over(at, Place::Free, mark, 0.);
            on.step(motion::BOX_SETTLE_MS as f64);
            c.on = Some(on);
        }
    }

    /// Something is in the hand (not a press that has not moved, nor what is landing).
    pub(crate) fn in_hand(&self) -> bool {
        self.carrying.as_ref().is_some_and(Carrying::in_hand)
    }

    /// The tab in the hand, or on its way back into its row.
    pub(crate) fn held_tab(&self) -> Option<WinKey> {
        let c = self.carrying.as_ref()?;
        match c.held {
            Held::Tab(w) if c.on.is_some() => Some((c.chat, w)),
            _ => None,
        }
    }

    /// The pointer is down on something that a move would pick up, or holds it.
    pub(crate) fn may_carry(&self) -> bool {
        (self.carrying.as_ref()).is_some_and(|c| c.on.as_ref().is_none_or(Carry::held))
    }

    /// What is held moves in time from here, as in the app (motion is off in tests).
    #[cfg(test)]
    pub(crate) fn play_held(&mut self) {
        let on = self.carrying.as_mut().and_then(|c| c.on.as_mut());
        on.expect("something is held").play();
    }

    /// Where what was pulled out, or a tab, grows out of (canvas px).
    #[cfg(test)]
    pub(crate) fn pulled_from(&self) -> Option<Rect> {
        self.carrying.as_ref()?.small.as_ref().map(|s| s.from)
    }

    /// The held pointer moved to `to`.
    pub(crate) fn carry_moved(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let now = self.now_ms();
        let world = |p| self.drawn_camera().world(p);
        let Some(c) = &self.carrying else {
            return;
        };
        let d = to - c.press;
        let start = c.on.is_none() && f32::from(d.x).hypot(f32::from(d.y)) >= CARRY_SLOP;
        let press = world(c.press);
        let Some(c) = &mut self.carrying else {
            return;
        };
        c.to = to;
        if start {
            let home = c.left;
            let (wide, grab) = match &c.small {
                Some(s) => (s.size.0, s.grab),
                None => (home.w, (press.0 - home.x, press.1 - home.y)),
            };
            let still = glide_ms(1) == 0.;
            c.on = Some(Carry::new(home, wide, grab, c.small.is_some(), still, now));
            // A tiled card floats at a comfortable size.
            if let Held::Card(v) = c.held
                && tiled(&self.scene, v)
            {
                c.left = place::pulled_out(home);
            }
            let this = cx.entity().downgrade();
            c._keys = Some(cx.intercept_keystrokes(move |e, _, cx| {
                if e.keystroke.key == "escape" {
                    let ended = this.update(cx, |t, cx| t.carry_home(cx)).unwrap_or(false);
                    if ended {
                        cx.stop_propagation();
                    }
                }
            }));
            self.box_fade = None;
            self.dim_pulled(true, cx);
        }
        if self.in_hand() {
            cx.notify();
        }
    }

    /// The message something is pulled out of is drawn faint meanwhile.
    fn dim_pulled(&mut self, on: bool, cx: &mut Context<Self>) {
        let Some(p) = (self.carrying.as_ref()).and_then(|c| c.pulled.as_ref()) else {
            return;
        };
        if let Some(w) = self.windows.get(&p.win) {
            let item = on.then_some(p.item);
            w.update(cx, |w, cx| {
                w.pulled = item;
                cx.notify();
            });
        }
    }

    /// Esc, a lost release, a window that lost the focus: what is held goes home. True: there
    /// was something.
    pub(crate) fn carry_home(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.in_hand() {
            self.carrying.take_if(|c| c.on.is_none());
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
        // The button is still down: its release must not click what is under it.
        self.suppress_head_click = true;
        cx.notify();
        true
    }

    /// The button came up at `at`: what is held lands. True: something was held.
    pub(crate) fn carry_released(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        if !self.in_hand() {
            return false;
        }
        if !self.on_canvas() {
            return self.carry_home(cx);
        }
        self.carry_moved(at, cx);
        let (p, now) = (self.drawn_camera().world(at), self.now_ms());
        let Source::Live(l) = &mut self.source else {
            return false;
        };
        let Some(c) = &mut self.carrying else {
            return false;
        };
        let place = c.place(l, &self.scene, &self.tab_places, p);
        // Over its own window a message just goes back: nothing to say.
        let over_own = (c.pulled.as_ref()).is_some_and(|f| {
            (self.scene.windows.iter()).any(|w| w.id == f.win && w.rect.contains(p))
        });
        match place {
            Some((to, rect)) => {
                let lifted = standing(&self.scene, c.chat, c.real()).map_or(rect, |(r, _)| r);
                c.left = lifted;
                if put_down(l, &self.scene, c, to, rect, &mut self.arriving) {
                    if let (Held::Card(v), Place::In(_, Target::Symbol(_))) = (c.held, to)
                        && c.small.is_none()
                    {
                        // It leaves the canvas with this: what goes into the symbol is its window
                        // as it was.
                        c.lift(self.windows.get(&viewer::view_win(v)), lifted);
                    }
                    if let Some(on) = &mut c.on {
                        on.over(p, to, rect, now);
                        on.let_go(to, rect, now);
                    }
                    c._keys = None;
                } else {
                    c.go_home(now);
                }
                l.dirty = true;
                // The camera stays when a card crossed: the user is looking at where it went.
                let crossed = c.landing_kept() && matches!(to, Place::In(at, _) if at != c.chat);
                let key = c.landed_in(to).filter(|_| crossed);
                self.keep_camera = crossed;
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

    /// The Views window a card crossed into has the colour, and its chat is selected
    /// (`cardLanded`).
    fn select_landed(&mut self, key: WinKey, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut()
            && l.selected_section() != Some(key.0)
            && let Some(n) = l.model.chat_newest(key.0)
        {
            l.model.select(Some(n));
        }
        self.light_views(key);
        cx.notify();
    }

    /// The tabs a held card opened on its way are as they were; what a drop kept is stored.
    fn tabs_back(&mut self) {
        if let Some(l) = self.live_mut()
            && !l.ui.peeked.is_empty()
        {
            l.ui.peeked.clear();
            l.dirty = true;
        }
    }

    /// The held card has been over a hidden tab for long enough: the tab opens, for as long as the
    /// card is held. It is no undo step and nothing is stored. True: another frame is wanted.
    fn peek_frame(&mut self, now: f64) -> bool {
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
        c.showed
            .insert(0, (chat, views_window::top(&d.layout, &d.open, tab)));
        // A card of the window that is covered now leaves the canvas with it, but not the hand.
        if let Held::Card(v) = c.held
            && c.small.is_none()
            && d.open.views.contains(&v)
            && let Some(own) = views_window::of_card(&d.layout, v)
            && views_window::tabs(&d.layout, &d.open, tab).contains(&own.id)
            && let Some((at, _)) = standing(&self.scene, chat, c.held)
        {
            c.lift(self.windows.get(&viewer::view_win(v)), at);
        }
        c.tab = None;
        l.ui.peeked.push((chat, tab));
        l.dirty = true;
        true
    }

    /// The release of a press that did not move: a double-click on a tiled card fills its Views
    /// window. (Its title's double-click opened the rename field, which took the press.)
    pub(crate) fn carry_clicked(&mut self) {
        let Some(c) = self.carrying.take_if(|c| c.on.is_none()) else {
            return;
        };
        if let Held::Card(v) = c.held
            && c.double
            && tiled(&self.scene, v)
            && let Some(l) = self.live_mut()
        {
            crate::views::drag::max_toggle(l, v);
        }
    }

    /// The drag is over: the box fades, the windows are drawn at their places again.
    pub(crate) fn drop_carry(&mut self, cx: &mut Context<Self>) {
        self.dim_pulled(false, cx);
        self.tabs_back();
        let now = self.now_ms();
        let Some(c) = self.carrying.take() else {
            return;
        };
        let Some(on) = &c.on else {
            return;
        };
        self.box_fade = Some((on.box_at(now), now));
        if c.small.is_none() {
            let wins = standing(&self.scene, c.chat, c.real()).map_or(vec![], |(_, w)| w);
            self.rescale_held(&wins, c.drawn, 1., cx);
        }
    }

    /// Windows `wins`, drawn at `from` of their size, are drawn at `to` from now on.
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

    /// This frame of the drag: the box follows the place under the pointer, what is held follows
    /// the pointer. Asks for another frame only while something still moves. Costs: the place is
    /// looked up only when the pointer is on another canvas point.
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
            if let Some(on) = self.carrying.as_ref().and_then(|c| c.on.as_ref()) {
                mark = Some((on.box_at(now), on.box_opacity(now)));
                if on.running(now) || waits {
                    window.request_animation_frame();
                }
            }
            return (Some(h), mark);
        }
        let fade = motion::BOX_FADE;
        let gone = |t: f64| glide_ms(1) == 0. || now - t >= fade.ms as f64;
        self.box_fade.take_if(|(_, t)| gone(*t));
        let mark = self
            .box_fade
            .map(|(r, t)| (r, 1. - fade.at((now - t) as f32)));
        if mark.is_some() {
            window.request_animation_frame();
        }
        (None, mark)
    }

    fn hand_frame(&mut self, shown: &Shown, now: f64, cx: &mut Context<Self>) -> Option<InHand> {
        let p = self.drawn_camera().world(self.carrying.as_ref()?.to);
        let c = self.carrying.as_mut()?;
        c.on.as_ref()?;
        // The real thing takes over from its miniature as soon as it stands there.
        let mut home = standing(&self.scene, c.chat, c.real());
        let landing = !c.in_hand();
        if landing
            && let Some(s) = &c.small
            && (c.on.as_ref()).is_some_and(|on| on.goes_in() || s.lifted && on.goes_home())
            && let Some((r, _)) = &home
        {
            c.on.as_mut()?.becomes(r.w);
            // What it was a miniature of stood at full size all along.
            (c.small, c.left, c.drawn) = (None, *r, 1.);
        }
        if c.small.is_none() && home.is_none() {
            // It is gone (closed, deleted elsewhere).
            self.drop_carry(cx);
            return None;
        }
        if let Source::Live(l) = &self.source
            && !landing
            && c.looked != Some(p)
        {
            let place = c.place(l, &self.scene, &self.tab_places, p);
            c.looked = Some(p);
            let on = c.on.as_mut()?;
            let at_home = c.small.as_ref().map(|s| s.from);
            let at_home = at_home.or(home.as_ref().map(|h| h.0))?;
            on.home_is(at_home);
            let (to, rect) = place.unwrap_or((Place::Home, at_home));
            on.over(p, to, rect, now);
        }
        let on = c.on.as_mut()?;
        on.step(now);
        // The place it lands in is its own as soon as it stands there.
        if landing
            && c.small.is_none()
            && let Some((r, _)) = &home
            && (*r != c.left || !on.goes_in())
        {
            on.lands_at(*r);
        }
        if on.landed(now) && !shown.moving {
            self.drop_carry(cx);
            return None;
        }
        let pose = on.pose(now);
        let was = std::mem::replace(&mut c.drawn, pose.scale);
        if let Some(s) = &c.small {
            return Some(InHand {
                pose,
                size: s.size,
                windows: vec![],
                views: match &s.draw {
                    Mini::Views(v) => Some(v.clone()),
                    Mini::Window(_) => None,
                },
                mini: match &s.draw {
                    Mini::Window(w) => Some(w.clone()),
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
        // While its section glides to the new layout, it grows from its old size to the new one.
        let section = (self.scene.windows.iter())
            .find(|w| wins.contains(&w.id))
            .and_then(|w| w.section);
        let glide = section
            .and_then(|s| shown.eased.get(&s))
            .filter(|_| landing);
        let tile = glide.map_or(rect, |&e| lerp(c.left, rect, e));
        let windows = (wins.iter())
            .filter_map(|id| {
                let shown = shown.rects.iter().find(|(w, _)| landing && w == id);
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

    /// What was pulled out and has arrived takes the place it was let go in, as a part of the undo
    /// step that made it. Before the derive that first shows it.
    pub(crate) fn place_arrived(&mut self) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(a) = &self.arriving else {
            return;
        };
        let (held, made_by) = match a.what {
            Comes::Branch(n) => {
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
            Comes::NewBranch { message, after } => {
                let made = (l.model.nodes.iter())
                    .filter(|n| n.id > after && n.is_branch())
                    .find(|n| n.content.branch_of == Some(message));
                let Some(n) = made.map(|n| n.id) else {
                    return;
                };
                let by = Call::NodeDelete { node_id: n };
                // Its event can come before the answer that makes the undo step to join.
                if !l.model.takes_back(&by) {
                    return;
                }
                (Held::Tile(SectionTile::Branch(n)), by)
            }
            Comes::Note { reply, after } => {
                let note = (l.model.views.iter())
                    .filter(|v| v.id > after && v.node_id == Some(reply))
                    .find(|v| v.item.kind == clerse_protocol::ViewKind::Note);
                let Some(v) = note else {
                    return;
                };
                (Held::Card(v.id), Call::ViewDelete { view_id: v.id })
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
                let (drawn, new) = moves(
                    &l.sections,
                    std::slice::from_ref(&d.layout),
                    vec![layout],
                    mover(d),
                );
                let calls = l.model.arrange_into(&drawn, &new, &made_by);
                l.send_all(calls);
            }
            (Goes::Free(rect), Held::Card(v)) => {
                // Shown there at once: the daemon's answer says the same.
                if let Some(v) = l.model.views.iter_mut().find(|o| o.id == v) {
                    v.place = Some(place::place_of(rect));
                }
                l.send_all(vec![place::loose_at(v, rect)]);
            }
            (Goes::Free(_), _) => {}
        }
        if let Some(c) = &mut self.carrying
            && let Some(Pull::Reply { .. } | Pull::Branch { .. }) =
                c.pulled.as_ref().map(|p| &p.what)
        {
            c.held = held;
        }
    }
}

impl Carrying {
    /// Its window `w`, which stood at `at`, is held without a place on the canvas from here.
    fn lift(&mut self, w: Option<&Entity<ThreadWindow>>, at: Rect) {
        self.small = w.map(|w| Small {
            draw: Mini::Window(w.clone()),
            size: (at.w, at.h),
            from: at,
            grab: (self.on.as_ref()).map_or((0., 0.), Carry::grab),
            lifted: true,
        });
    }

    /// The Views window the card let go at `to` is in, unless that one is minimised.
    fn landed_in(&self, to: Place) -> Option<WinKey> {
        let (Held::Card(v), Place::In(chat, target)) = (self.held, to) else {
            return None;
        };
        let (layout, _) = self.last.as_ref()?.1.as_ref()?;
        let w = views_window::of_card(layout, v)?;
        (!matches!(target, Target::Symbol(_))).then_some((chat, w.id))
    }

    /// It was let go into a place, not sent home.
    fn landing_kept(&self) -> bool {
        (self.on.as_ref()).is_some_and(|on| !on.held() && !on.goes_home())
    }

    /// Section `d` as it was before the card opened tabs in it.
    fn before(&self, d: &Drawn) -> SectionLayout {
        let own = self.showed.iter().filter(|k| k.0 == d.layout.root);
        own.fold(d.layout.clone(), |s, k| {
            landing::tab_back(&s, k.1, &d.home, &d.open)
        })
    }

    fn go_home(&mut self, now: f64) {
        self._keys = None;
        if let Some(on) = &mut self.on {
            let home = on.home();
            on.let_go(Place::Home, home, now);
        }
    }
}

/// Where a window of a tile stands in it while the tile, `whole` at the end, is drawn as `now`.
/// `shown`: where its section's glide has it, `end`: its place at the end. A window new to the
/// section has nothing to glide from and is at its end from the start: it moves with the tile.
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

/// The name of tile `t` of chat `chat` in a status line.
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

/// What letting go of `c` at `to` does, in one undo step. What was pulled out is made first, and
/// takes its place when it is there (`arriving`). False: nothing changed (the daemon is away, and
/// the status says so).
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
        *arriving = pull_out(l, &p.what).map(|what| Arriving { chat, what, to });
        return arriving.is_some();
    }
    let Place::In(chat, target) = to else {
        if let (Held::Card(v), Place::Free) = (c.held, to) {
            return float_card(l, v, c.chat, rect);
        }
        return false;
    };
    let layout = c.last.as_ref().and_then(|(_, got)| got.as_ref());
    let (Some((layout, _)), Some(d)) = (
        layout.cloned(),
        l.sections.iter().find(|d| d.layout.root == chat).cloned(),
    ) else {
        return false;
    };
    let (tile, tab) = match c.held {
        Held::Card(v) if chat != c.chat => return cross_card(l, v, c, &d, layout, target),
        Held::Card(v) => {
            let mut layout = layout;
            // The stack it was in, if it opened another tab there.
            let left = views_window::of_card(&d.layout, v).filter(|_| d.open.views.contains(&v));
            if let Some(w) = left.filter(|w| c.showed.contains(&(chat, w.id))) {
                layout = landing::left_stack(layout, w.id, v, &d.home, &d.open);
            }
            let was = c.before(&d);
            return tile_card(l, v, &d, &was, layout, target);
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

/// Make what is pulled out: what will come, `None` when it cannot.
fn pull_out(l: &mut Live, what: &Pull) -> Option<Comes> {
    let (calls, comes) = match what {
        // It stays picked: undo of this shows it in place again.
        Pull::Undock { head } => {
            let n = l.model.nodes.iter().find(|n| n.id == *head);
            let name = n.map(crate::derive::branch_name).unwrap_or_default();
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
        Pull::Stays(_) => return None,
    };
    let made = !calls.is_empty();
    l.send_all(calls);
    made.then_some(comes)
}

/// Card `view` lands in a Views window of section `d`, which was `was` and is `layout` then. False:
/// nothing changed.
fn tile_card(
    l: &mut Live,
    view: ViewId,
    d: &Drawn,
    was: &SectionLayout,
    layout: SectionLayout,
    target: Target,
) -> bool {
    let Some(v) = l.model.views.iter().find(|v| v.id == view) else {
        return false;
    };
    let (name, chat) = (v.item.title.clone(), d.layout.root);
    let into = match target {
        Target::Symbol(id) => views_window::find(&d.layout, id).map(views_window::name),
        _ => None,
    };
    let step = place::step(&l.model, view, None, chat);
    let (label, said) = match (into, &step) {
        (Some(w), _) => (
            format!("put View {name} into {w}"),
            format!("View {name} is in {w}, which stays minimised (u undoes)"),
        ),
        (None, Some(_)) => (
            format!("tile View {name}"),
            format!("View {name} tiled (u undoes)"),
        ),
        (None, None) => (
            format!("move View {name}"),
            format!("View {name} moved (u undoes)"),
        ),
    };
    let moved = match step {
        // It was loose: the section's change and the View's own are one step.
        Some((undo, redo)) => {
            let (drawn, new) = moves(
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
        l.ui.card_max.take_if(|v| *v == view);
        l.model.status = said;
    }
    moved
}

/// Card `view` goes from its section into section `d` of another chat, which is `layout` then, in
/// one undo step: both sections, and the chat it is linked to. Its owner stays (`View::node_id`).
/// False: nothing changed.
fn cross_card(
    l: &mut Live,
    view: ViewId,
    c: &Carrying,
    d: &Drawn,
    layout: SectionLayout,
    target: Target,
) -> bool {
    let chat = d.layout.root;
    let Some((undo, redo)) = place::cross(&l.model, view, chat) else {
        return false;
    };
    let name = (l.model.views.iter().find(|v| v.id == view))
        .map_or(String::new(), |v| v.item.title.clone());
    let into = match target {
        Target::Symbol(id) => views_window::find(&d.layout, id).map(views_window::name),
        _ => None,
    };
    let (label, said) = match into {
        Some(w) => (
            format!("put View {name} into {w}"),
            format!("View {name} is in {w}, which stays minimised (u undoes)"),
        ),
        None => {
            let to = viewer::chat_name(&l.model, chat);
            let verb = if c.tiled { "move" } else { "tile" };
            (
                format!("{verb} View {name}"),
                format!("View {name} moved to the section of {to} (u undoes)"),
            )
        }
    };
    let (mut was, mut changed) = (vec![c.before(d)], vec![layout]);
    if let Some(from) = l.sections.iter().find(|s| s.layout.root == c.chat) {
        let before = c.before(from);
        changed.push(landing::without(from, &before, view));
        was.push(before);
    }
    let (drawn, new) = moves(&l.sections, &was, changed, mover(d));
    let calls = l.model.arrange_with(&drawn, &new, &label, undo, redo);
    let moved = !calls.is_empty();
    l.send_all(calls);
    if moved {
        l.ui.card_max.take_if(|v| *v == view);
        l.model.status = said;
    }
    moved
}

/// Card `view` floats at `rect`. False: nothing changed.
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
    let calls = place::put(&mut l.model, view, Some(rect), chat, &label);
    let moved = !calls.is_empty();
    if moved {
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

    /// A card dropped into a section has no place there to glide from: it stays in its box, which
    /// grows from where it was let go. One that stood in the section glides by itself.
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
        // A card in a whole Views window keeps its share of it.
        let part = r(800., 200., 300., 100.);
        assert_eq!(
            in_tile(Some(part), part, end, held),
            r(150., 200., 150., 200.)
        );
    }
}
