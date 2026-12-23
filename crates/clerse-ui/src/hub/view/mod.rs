//! The menu screen (menu-1) and its sheets, settings (misc-7) and Waiting (docs/artifact/menu.js
//! `makeWaiting`), as one root view.
//!
//! Layout contract: `MenuView` draws the top bar, sidebar, the main card (rounded `MENU_CARD`
//! surface) and the status line. The main card's content gets 28 px side padding and 22 px top
//! padding from here. Each screen module returns only that content. A sheet draws over a scrim
//! at its own place.

use crate::canvas::fit::{self, MenuFit};
use crate::canvas::paint::size_f;
use crate::fixtures::menu as menu_fixtures;
use crate::hub::live::{Click, SheetAction, SheetUi};
use crate::hub::model::*;
use clerse_theme::components::*;
use clerse_theme::motion;
use clerse_theme::tokens::*;
use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, ParentElement, Pixels, Point, Render, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div,
};
use std::time::{Duration, Instant};

mod bulge;
pub mod home;
pub mod settings;
pub mod shell;
pub mod sidebar;
pub mod table;
pub mod waiting;

impl gpui::EventEmitter<Click> for MenuView {}

pub struct MenuView {
    scene: MenuScene,
    /// What the settings sheet keeps by itself (fixture controls, the slider while dragged).
    local: SheetUi,
    /// Icon sidebar: the row under the pointer (on its icon, on its bulge), and its list's scroll.
    side_on: (Option<SideItem>, Option<SideItem>),
    side_scroll: gpui::ScrollHandle,
    wait_scroll: gpui::ScrollHandle,
    /// The canvas list's scroll and the cursor row it last brought into view.
    follow: table::Follow,
    page: table::Follow,
    /// Counts collapse/expand toggles; `None` until the first, so a fresh menu does not animate.
    side_slide: Option<(u64, Instant)>,
    /// The sidebar the running slide started from: (collapsed, wide_anyway).
    slide_from: (bool, bool),
    /// When the Hub was last entered: its logo turns into place from then.
    entered: Option<Instant>,
    /// Collection rows whose count just grew, and when.
    bumped: Vec<(SideItem, Instant)>,
    /// The toast on screen: its serial and when it was first drawn (it shows for `TOAST_MS`).
    toast_at: Option<(u64, Instant)>,
    /// Waiting's say line and "Copied" on screen: like `toast_at`.
    say_at: Option<(u64, Instant)>,
    copied_at: Option<(u64, Instant)>,
    /// Where the pointer was at its last move.
    pointer: Option<Point<Pixels>>,
    /// The name field that last closed: what it held, a serial, and when it was first drawn
    /// closing (None: not yet). It slides up for [`motion::FIELD_OUT`] from that draw.
    field_closing: Option<(String, u64, Option<Instant>)>,
    /// A newly selected Waiting row opening in place over [`motion::WAIT_OPEN`] (only when
    /// switching rows while Waiting stays open, not on initial mount).
    wait_opening: Option<(String, u64, Instant)>,
    /// An answered Waiting row collapsing out of the list for [`motion::WAIT_LEAVE_FOLD`] (None:
    /// not yet drawn). Skipped when motion is disabled.
    wait_leaving: Option<(waiting::WaitLeaving, Option<Instant>)>,
    /// How Waiting's open rows are laid out, as they were last drawn.
    wait_laid: waiting::Kept,
    /// The collection row the pointer is on while a row is dragged, as its icon row and its
    /// bulge each report it (see [`MenuView::report_over`]); only read while a drag is on.
    drop_over: (Option<SideItem>, Option<SideItem>),
}

/// The sidebar's name field as the scene has it (None: closed).
fn name_field(s: &MenuScene) -> Option<&str> {
    s.screen.as_ref()?.shell.sidebar.name_field.as_deref()
}

/// A toggle's serial while its slide can still be playing: the animation's state is dropped when
/// its element is not drawn, so an old serial would replay on reopen or resize. Afterwards `None`.
fn playing(s: Option<(u64, Instant)>) -> Option<u64> {
    s.filter(|(_, at)| motion::since(*at) < Duration::from_millis(motion::SIDEBAR.ms + 50))
        .map(|(n, _)| n)
}

/// The sidebar's drawn state: collapsed, and opened in a narrow window anyway.
fn side_state(s: &MenuScene) -> Option<(bool, bool)> {
    let sb = &s.screen.as_ref()?.shell.sidebar;
    Some((sb.collapsed, sb.wide_anyway))
}

/// Something lies over the sidebar: a sheet or the keys.
fn covered(s: &MenuScene) -> bool {
    s.overlay.is_some() || s.keys.is_some()
}

/// The collections whose count is higher in `new` than in `old` (canvases were moved in).
fn grown(old: &MenuScene, new: &MenuScene) -> Vec<SideItem> {
    let rows = |s: &MenuScene| {
        s.screen
            .as_ref()
            .map(|s| s.shell.sidebar.collections.clone())
            .unwrap_or_default()
    };
    let before = rows(old);
    rows(new)
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            before
                .iter()
                .any(|b| b.label == r.label && b.count.unwrap_or(0) < r.count.unwrap_or(0))
        })
        .map(|(i, _)| SideItem::Collection(i))
        .collect()
}

/// `&str` to `SharedString`, for the screens.
fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}
/// How the screens report a mouse click. A click for the model (`Click`) is emitted as an event;
/// the workbench hands it to `Model::menu_click` -> `hub::live::click` -> `Action`, the same
/// actions the keys produce. A control the model knows nothing of (the slider while it moves)
/// is applied to this view's own [`SheetUi`].
#[derive(Clone)]
pub struct Tx {
    me: WeakEntity<MenuView>,
    /// The icon sidebar's row the pointer is on (its bulge shows), see `shell::icon_sidebar`.
    pub hot: Option<SideItem>,
    /// The collapsed sidebar list's scroll, so the bulge follows its row.
    pub scroll: gpui::ScrollHandle,
    /// The Waiting list's scroll, for its thumb.
    pub wait_scroll: gpui::ScrollHandle,
    /// The canvas list's scroll, which follows the cursor row.
    pub follow: table::Follow,
    /// The Usage page's, which follows the row or the form that has the keys.
    pub page: table::Follow,
    /// The sidebar was just collapsed or expanded: animate its width (the serial restarts it).
    pub slide: Option<u64>,
    /// The sidebar state the slide starts from: (collapsed, wide_anyway).
    pub slide_from: (bool, bool),
    /// The labelled sidebar's text opacity: below 1 while an expanding sidebar's labels wait and
    /// fade in.
    pub ink: f32,
    /// Collection counts that just grew, and how far into their swell each is.
    pub bumps: Vec<(SideItem, f32)>,
    /// How far (linear 0..1) the logo's turn into place is.
    pub turn: f32,
    /// The name field that just closed, sliding back up: what was typed and its serial.
    pub closing: Option<(String, u64)>,
    /// The collection row a dragged canvas is over: drawn in the accent, the drop's target.
    pub drop: Option<SideItem>,
    /// A sheet (Waiting, Settings, a `?` keys sheet) covers the sidebar (menu.css 369): no row
    /// opens its bulge, which is deferred and would paint and take clicks above the dim.
    pub covered: bool,
}

/// What a row drag carries: the ghost's label (the canvas's name, or how many canvases go). The
/// model holds what is dragged ([`Click::DragStart`]); a sidebar collection takes this type's
/// drop and nothing else.
pub struct RowDrag(pub SharedString);

/// Where the ghost sits from the pointer, down and right, so it never covers the row under it.
const GHOST_GAP: f32 = 14.;

/// The drag's ghost (menu.js has the browser's default one): the label on the pill fill, set
/// off from the pointer. gpui draws a drag view where the grab point of the row was, so `grab`
/// is added back to put its corner at the pointer.
pub struct DragGhost {
    label: SharedString,
    grab: Point<Pixels>,
}

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // Padding, not margin: a margin on the root view is not laid out.
        div()
            .pl(self.grab.x + gpui::px(GHOST_GAP))
            .pt(self.grab.y + gpui::px(GHOST_GAP))
            .child(
                div()
                    .debug_selector(|| "menu-ghost".into())
                    .h(u(30.))
                    .px(u(12.))
                    .flex()
                    .items_center()
                    .rounded(u(8.))
                    .bg(color(PILL))
                    .child(text(TYPE_BODY, TEXT).child(self.label.clone())),
            )
    }
}

impl Tx {
    /// Send `c` to the model (emitted; delivered after the event being handled finishes).
    pub fn send(&self, c: Click, _: &mut Window, cx: &mut App) {
        self.me.update(cx, |_, cx| cx.emit(c)).ok();
    }

    /// What motion does to row `item` of the labelled sidebar now.
    pub fn row_fx(&self, item: SideItem) -> RowFx {
        let bump = self.bumps.iter().find(|(i, _)| *i == item);
        RowFx {
            ink: self.ink,
            bump: bump.map_or(0., |(_, t)| motion::count_bump(*t)),
        }
    }

    /// A click handler that sends `c`. The second press of a double click answers no request: it is
    /// on the one after that by then.
    pub fn on(&self, c: Click) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let tx = self.clone();
        let once = matches!(&c, Click::Key(k) if k.answers());
        move |e, w, cx| {
            if !(once && e.click_count() > 1) {
                tx.send(c.clone(), w, cx)
            }
        }
    }

    /// The pointer entered or left sidebar row `i` (`on_bulge`: its bulge rather than its icon).
    /// The row is open while the pointer is on either, tracked apart so the order two hover events
    /// arrive in (leave the icon, enter the bulge) does not matter.
    pub fn hover(&self, i: SideItem, on: bool, on_bulge: bool, cx: &mut App) {
        self.me
            .update(cx, |v, cx| {
                let was = v.side_hot();
                let slot = if on_bulge {
                    &mut v.side_on.1
                } else {
                    &mut v.side_on.0
                };
                match (on, *slot) {
                    (true, _) => *slot = Some(i),
                    (false, Some(h)) if h == i => *slot = None,
                    _ => {}
                }
                if v.side_hot() != was {
                    cx.notify();
                }
            })
            .ok();
    }

    /// A drag started on list row `row`, grabbed `at` px from the row's corner: the model takes
    /// the dragged canvases; the ghost shows `drag`'s label.
    pub fn drag_started(
        &self,
        row: usize,
        drag: &RowDrag,
        at: Point<Pixels>,
        w: &mut Window,
        cx: &mut App,
    ) -> Entity<DragGhost> {
        self.send(Click::DragStart(row), w, cx);
        cx.new(|_| DragGhost {
            label: drag.0.clone(),
            grab: at,
        })
    }

    /// The dragged canvas is over (or left) a drop element of sidebar row `item`: its icon row,
    /// or `on_bulge` its bulge.
    pub fn drag_over(&self, item: SideItem, over: bool, on_bulge: bool, cx: &mut App) {
        self.me
            .update(cx, |v, cx| {
                if v.report_over(item, over, on_bulge) {
                    cx.notify();
                }
            })
            .ok();
    }

    /// The dragged canvases were dropped on collection `i` of the sidebar.
    pub fn dropped(&self, i: usize, w: &mut Window, cx: &mut App) {
        self.me.update(cx, |v, _| v.drop_over = (None, None)).ok();
        self.send(Click::Drop(i), w, cx);
    }

    /// Change the sheet's own state.
    pub fn sheet(&self, a: SheetAction, cx: &mut App) {
        self.me
            .update(cx, |v, cx| {
                v.local.apply(a);
                cx.notify();
            })
            .ok();
    }
}

impl MenuView {
    /// A menu drawing a fixture scene (`--fixture`, the view tests). Shots hover a row with
    /// `SHOT_POINTER` (dev/scripts/tools/shot.sh).
    pub fn new(scene: MenuScene) -> Self {
        Self::live(scene)
    }

    /// A menu drawing live data: the scene comes from `hub::live::scene(&live, &state)` and is
    /// replaced with [`MenuView::set_scene`] whenever either changes. Keys go to
    /// `hub::live::key` in the caller, which performs the returned `Action`; this view only draws.
    pub fn live(scene: MenuScene) -> Self {
        Self {
            slide_from: side_state(&scene).unwrap_or_default(),
            scene,
            local: SheetUi::default(),
            side_on: (None, None),
            side_scroll: Default::default(),
            wait_scroll: Default::default(),
            follow: Default::default(),
            page: Default::default(),
            side_slide: None,
            entered: None,
            bumped: Vec::new(),
            toast_at: None,
            say_at: None,
            copied_at: None,
            pointer: None,
            field_closing: None,
            wait_opening: None,
            wait_leaving: None,
            wait_laid: Default::default(),
            drop_over: (None, None),
        }
    }

    /// The row a dragged canvas is over, from either of its drop elements.
    pub(crate) fn dropping(&self) -> Option<SideItem> {
        self.drop_over.0.or(self.drop_over.1)
    }

    /// A drop element of `item` (its row, or its bulge) says the dragged canvas is over it or
    /// not. Each element's report is its own slot, like `side_on`: the order the icon row and
    /// its bulge report in does not matter. True when what is lit changed.
    fn report_over(&mut self, item: SideItem, over: bool, on_bulge: bool) -> bool {
        let was = self.dropping();
        let slot = if on_bulge {
            &mut self.drop_over.1
        } else {
            &mut self.drop_over.0
        };
        match (over, *slot) {
            (true, _) => *slot = Some(item),
            (false, Some(i)) if i == item => *slot = None,
            _ => {}
        }
        self.dropping() != was
    }

    /// The name field sliding closed, while it still slides: what it held and its serial. Timed
    /// from its first draw, so a slow frame can not skip it.
    fn closing(&self) -> Option<(String, u64)> {
        let (text, n, at) = self.field_closing.as_ref()?;
        at.is_none_or(|at| motion::since(at) < Duration::from_millis(motion::FIELD_OUT.ms + 50))
            .then(|| (text.clone(), *n))
    }

    /// The newly selected Waiting row opening in place, while it still opens.
    fn wait_opening_row(&self) -> Option<(String, u64)> {
        let (id, n, at) = self.wait_opening.as_ref()?;
        (motion::since(*at) < Duration::from_millis(motion::WAIT_OPEN.ms + 50))
            .then(|| (id.clone(), *n))
    }

    /// The answered Waiting row collapsing, while it still collapses.
    fn wait_leaving_row(&self) -> Option<waiting::WaitLeaving> {
        let (row, at) = self.wait_leaving.as_ref()?;
        at.is_none_or(|at| {
            motion::since(at) < Duration::from_millis(motion::WAIT_LEAVE_FOLD.total_ms() + 50)
        })
        .then(|| row.clone())
    }

    /// The leaving Waiting row is being drawn: start its timer once and schedule cleanup redraw.
    fn wait_leaving_drawn(&mut self, cx: &mut Context<Self>) {
        if let Some((_, at @ None)) = self.wait_leaving.as_mut() {
            *at = Some(motion::now());
            let wait = Duration::from_millis(motion::WAIT_LEAVE_FOLD.total_ms() + 60);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
    }

    /// The closing field is being drawn: its time starts now (once), and the redraw that takes
    /// it away is asked for.
    fn closing_drawn(&mut self, cx: &mut Context<Self>) {
        if let Some((_, _, at @ None)) = self.field_closing.as_mut() {
            *at = Some(motion::now());
            Self::redraw_after_slide(cx);
        }
    }

    /// How far the logo's turn is since the Hub was entered; asks for frames while it turns.
    fn logo_turn(&mut self, window: &mut Window) -> f32 {
        let at = *self.entered.get_or_insert_with(motion::now);
        let dur = motion::HUB_TURN.dur();
        if motion::since(at) >= dur {
            return 1.;
        }
        window.request_animation_frame();
        motion::since(at).as_secs_f32() / dur.as_secs_f32()
    }

    /// The labelled sidebar's text opacity and count swells in a window `w` px wide; asks for
    /// frames while either moves.
    fn sidebar_motion(&mut self, w: f32, window: &mut Window) -> (f32, Vec<(SideItem, f32)>) {
        let dur = Duration::from_millis(motion::COUNT_BUMP.ms);
        self.bumped.retain(|(_, at)| motion::since(*at) < dur);
        let bumps: Vec<(SideItem, f32)> = self
            .bumped
            .iter()
            .map(|(i, at)| (*i, motion::since(*at).as_secs_f32() / dur.as_secs_f32()))
            .collect();
        let expanding = |s: &Screen| {
            let (collapsed, wide) = self.slide_from;
            fit::menu_with(w, collapsed, wide).icons && !fit_of(s, w).icons
        };
        let ink = match (self.side_slide, &self.scene.screen) {
            (Some((_, at)), Some(s)) if !motion::disabled() && expanding(s) => {
                motion::SIDEBAR_LABEL_IN.at(motion::since(at).as_secs_f32() * 1000.)
            }
            _ => 1.,
        };
        if ink < 1. || !bumps.is_empty() {
            window.request_animation_frame();
        }
        (ink, bumps)
    }

    /// The sidebar row whose bulge shows for the pointer.
    pub(crate) fn side_hot(&self) -> Option<SideItem> {
        self.side_on.0.or(self.side_on.1)
    }

    /// The toast to draw: the scene's, for `TOAST_MS` from when it was first drawn. A new one (a
    /// new serial) starts its time and asks for the redraw that takes it down.
    fn toast(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let t = self.scene.toast.clone()?;
        showing(&mut self.toast_at, t.serial, TOAST_MS, cx).then_some(t.text)
    }

    /// What Waiting shows for a while from when it is first drawn: its say line ([`SAY_MS`]),
    /// the open row's "Copied" ([`COPIED_MS`]), and an answered row collapsing ([`WAIT_LEAVE_MS`]).
    fn wait_ui(&mut self, cx: &mut Context<Self>) -> waiting::WaitUi {
        let Some(Overlay::Waiting(w)) = &self.scene.overlay else {
            return Default::default();
        };
        let say = w.say.clone();
        let copied = w.rows.iter().find_map(|r| r.open.as_ref()?.copied);
        let opening = self.wait_opening_row();
        let leaving = self.wait_leaving_row();
        if leaving.is_some() {
            self.wait_leaving_drawn(cx);
        }
        waiting::WaitUi {
            say: say
                .filter(|t| showing(&mut self.say_at, t.serial, SAY_MS, cx))
                .map(|t| t.text),
            copied: copied.is_some_and(|n| showing(&mut self.copied_at, n, COPIED_MS, cx)),
            opening,
            leaving,
        }
    }

    /// The pointer moved: a real move (3 px or more, menu.js) while the keyboard's focus mark
    /// shows hides it, through the model (`Click::Pointer`).
    fn pointer_moved(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let before = self.pointer.replace(at);
        let mark = self
            .scene
            .screen
            .as_ref()
            .is_some_and(|s| s.shell.sidebar.focus.is_some());
        if let Some(b) = before
            && mark
            && f32::from((at.x - b.x).abs() + (at.y - b.y).abs()) >= 3.
        {
            cx.emit(Click::Pointer);
        }
    }

    /// Redraw once the slide window ends: `playing` stops answering then, and the wrapper only
    /// leaves the tree (changing every id under it, which loses a pending press) on a render.
    /// An idle menu would not render until the next press.
    fn redraw_after_slide(cx: &mut Context<Self>) {
        let wait = std::time::Duration::from_millis(motion::SIDEBAR.ms + 60);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    /// The workbench left the menu: gpui sends no "left" to elements that stop being drawn, so
    /// the hovered row would still be open when the menu comes back.
    pub fn leave(&mut self) {
        self.side_on = (None, None);
        // The logo turns again on the way back in.
        self.entered = None;
        // Nor should a field that closed as the Hub went slide on its return.
        self.field_closing = None;
        self.wait_opening = None;
        self.wait_leaving = None;
    }

    /// A sheet alone over the canvas (no list behind it): it leaves the canvas showing.
    pub fn bare(&self) -> bool {
        self.scene.screen.is_none() && self.scene.backdrop == Backdrop::Live
    }

    pub fn set_scene(&mut self, scene: MenuScene, cx: &mut Context<Self>) {
        if self.scene != scene {
            let timeout = |s: &MenuScene| match &s.overlay {
                Some(Overlay::Settings(x)) => match &x.page {
                    Page::Permissions(p) => Some(p.timeout.value),
                    _ => None,
                },
                _ => None,
            };
            let cost_days = |s: &MenuScene| match &s.overlay {
                Some(Overlay::Settings(x)) => match &x.page {
                    Page::Cost(c) if !c.empty => Some(c.days.len()),
                    _ => None,
                },
                _ => None,
            };
            let keep_hover = (cost_days(&scene).is_some()
                && cost_days(&scene) == cost_days(&self.scene))
            .then_some(self.local.cost_hover)
            .flatten();
            let usage = |s: &MenuScene| match &s.overlay {
                Some(Overlay::Settings(x)) => matches!(x.page, Page::Usage(_)),
                _ => false,
            };
            if !usage(&scene) {
                self.page = Default::default();
            }
            match (timeout(&scene), timeout(&self.scene)) {
                (Some(now), Some(before)) => self.local.scene_changed(now, before),
                (None, _) => {
                    self.local = SheetUi {
                        cost_hover: keep_hover,
                        ..SheetUi::default()
                    };
                }
                _ => {}
            }
            if let (Some(now), Some(before)) = (side_state(&scene), side_state(&self.scene))
                && now != before
            {
                self.slide_from = before;
                self.side_slide = Some((self.side_slide.map_or(0, |(n, _)| n + 1), motion::now()));
                Self::redraw_after_slide(cx);
                // The row under the pointer is not the one it was.
                self.side_on = (None, None);
            }
            // The bulge is not drawn while covered, so gpui never says the pointer left it: the
            // row would still be open when the sheet closes. (The icon stays drawn and does.)
            if covered(&scene) {
                self.side_on.1 = None;
            }
            if !motion::disabled() {
                let now = motion::now();
                for item in grown(&self.scene, &scene) {
                    self.bumped.retain(|(i, _)| *i != item);
                    self.bumped.push((item, now));
                }
            }
            // The name field closed (Enter, Esc, a press elsewhere): it slides back up.
            if let (Some(typed), None) = (name_field(&self.scene), name_field(&scene)) {
                let n = self.field_closing.as_ref().map_or(0, |c| c.1 + 1);
                self.field_closing = Some((typed.to_string(), n, None));
            }
            // Waiting row transitions: opening a newly selected row (380 ms) and collapsing an
            // answered or timed-out row (520 ms).
            match (&self.scene.overlay, &scene.overlay) {
                (Some(Overlay::Waiting(old)), Some(Overlay::Waiting(new)))
                    if !motion::disabled() =>
                {
                    let open_id = |w: &Waiting| {
                        w.rows
                            .iter()
                            .find_map(|r| Some(r.open.as_ref()?.request.clone()))
                    };
                    if let (Some(was), Some(now)) = (open_id(old), open_id(new))
                        && was != now
                    {
                        let serial = self.wait_opening.as_ref().map_or(0, |(_, n, _)| n + 1);
                        self.wait_opening = Some((now, serial, motion::now()));
                        let wait = Duration::from_millis(motion::WAIT_OPEN.ms + 60);
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(wait).await;
                            this.update(cx, |_, cx| cx.notify()).ok();
                        })
                        .detach();
                    }
                    if new.rows.len() < old.rows.len() {
                        let gone = old
                            .rows
                            .iter()
                            .enumerate()
                            .find(|(_, r)| {
                                !new.rows
                                    .iter()
                                    .any(|x| x.text == r.text && x.place == r.place)
                            })
                            .or_else(|| {
                                old.rows.iter().enumerate().find(|(_, r)| r.open.is_some())
                            });
                        if let Some((index, row)) = gone {
                            let serial =
                                self.wait_leaving.as_ref().map_or(0, |(l, _)| l.serial + 1);
                            self.wait_leaving = Some((
                                waiting::WaitLeaving {
                                    index,
                                    row: row.clone(),
                                    serial,
                                },
                                None,
                            ));
                        }
                    }
                }
                (_, Some(Overlay::Waiting(_))) => {}
                _ => {
                    self.wait_opening = None;
                    self.wait_leaving = None;
                }
            }
            self.scene = scene;
            cx.notify();
        }
    }
}

/// Whether a notice with `serial` still shows, `ms` from when it was first drawn (`at` keeps
/// that). A new serial starts its time and asks for the redraw that takes it down.
fn showing(
    at: &mut Option<(u64, Instant)>,
    serial: u64,
    ms: u64,
    cx: &mut Context<MenuView>,
) -> bool {
    if at.map(|(n, _)| n) != Some(serial) {
        *at = Some((serial, motion::now()));
        let wait = Duration::from_millis(ms + 20);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }
    at.is_some_and(|(_, t)| motion::since(t) < Duration::from_millis(ms))
}

/// The sheet in a `w` x `h` window. Settings: 84 from the top, centred across (240 at 1600 wide),
/// at most the window minus the margins wide and `h - 108` high (`fit::overlay`). Waiting:
/// centred, 72 from the top (menu.css `.wt`).
fn overlay_at(
    o: &Overlay,
    (w, h): (f32, f32),
    tx: &Tx,
    local: &SheetUi,
    (wait, kept): (&waiting::WaitUi, &mut waiting::Kept),
    window: &Window,
) -> AnyElement {
    let s = match o {
        Overlay::Settings(s) => s,
        Overlay::Waiting(x) => return waiting::sheet(x, (w, h), tx, wait, kept, window),
    };
    let r = fit::overlay(w, h, settings::SIZE, 84.);
    let mut s = (**s).clone();
    local.apply_to(&mut s);
    let el = settings::overlay(&s, (r.w, r.h), tx, local);
    // `occlude`: a click on the panel is the panel's, not the scrim's behind it. Motion: the
    // sheet fades in over 170 ms (`ux-menu.js`). Keys and clicks act on the final state at once;
    // only the drawing eases.
    let panel = div().absolute().left(u(r.x)).occlude().child(el);
    motion::play(panel, "menu-overlay", motion::HUB_IN, move |p, t| {
        p.top(u(r.y)).opacity(t)
    })
}

fn card() -> gpui::Div {
    div()
        .mb(u(17.))
        .flex()
        .flex_col()
        .rounded(u(20.))
        .bg(color_a(MENU_CARD_OVER_APP_A))
        .overflow_hidden()
}

fn fit_of(s: &Screen, w: f32) -> MenuFit {
    let sb = &s.shell.sidebar;
    fit::menu_with(w, sb.collapsed, sb.wide_anyway)
}

/// `s` in a window `w` px wide. Its ground is the view's: one only, or the Hub would hide the canvas
/// twice while the two cross-fade.
fn screen(s: &Screen, w: f32, tx: &Tx) -> AnyElement {
    let m: MenuFit = fit_of(s, w);
    let inner = m.main_w - fit::MAIN_PAD;
    let main = home::main(&s.main, inner, tx);
    // The sidebar's width before the running slide (its old state in this window).
    let (was_collapsed, was_wide) = tx.slide_from;
    let from = fit::menu_with(w, was_collapsed, was_wide).sidebar_w;
    let list = tx.clone();
    div()
        .size_full()
        .flex()
        .flex_col()
        .child(shell::top_bar(&s.shell.top, &m, tx.slide.map(|_| from), tx))
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(sidebar_slid(
                    shell::sidebar(&s.shell.sidebar, m.icons, tx)
                        .debug_selector(|| "menu-sidebar".into()),
                    from,
                    m.sidebar_w,
                    tx,
                ))
                .child(
                    card()
                        .debug_selector(|| "menu-main-card".into())
                        // A press on the list's card gives the list the keys (menu.js `onClick`).
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            list.send(Click::List, w, cx)
                        })
                        .flex_1()
                        .min_w_0()
                        .child({
                            let pad = div().flex_1().min_h_0().px(u(28.)).pt(u(22.)).pb(u(21.));
                            // Padding does not clip: the inner box ends where rows must cut, and
                            // scrolls when the list is taller (`.cm-inner`).
                            pad.child(
                                div()
                                    .id("menu-main-scroll")
                                    .debug_selector(|| "menu-main-scroll".into())
                                    .track_scroll(&tx.follow.scroll)
                                    .size_full()
                                    .overflow_y_scroll()
                                    .child(main),
                            )
                        })
                        .child(shell::status(&s.shell.status, tx)),
                )
                .pr(u(16.)),
        )
        .into_any_element()
}

/// While the sidebar collapses or expands, a clipping box whose width tweens from the old width
/// to the new one; the sidebar inside keeps its final layout and width (labels are clipped away or
/// revealed, never reflowed mid-slide).
fn sidebar_slid(side: gpui::Div, from: f32, to: f32, tx: &Tx) -> AnyElement {
    match tx.slide {
        Some(n) if from != to => motion::play(
            div().h_full().flex_none().overflow_hidden().child(side),
            ("menu-sidebar-slide", n as usize),
            motion::SIDEBAR,
            move |d, t| d.w(u(from + (to - from) * t)),
        ),
        _ => side.into_any_element(),
    }
}

/// Play `f(el, k)` over the sidebar's time on its curve (`k` is the eased progress).
pub(super) fn tween_eased(
    el: gpui::Div,
    id: (&'static str, usize),
    f: impl Fn(gpui::Div, f32) -> gpui::Div + 'static,
) -> AnyElement {
    motion::play(el, id, motion::SIDEBAR, f)
}

/// The `?` keys sheet over the window, the list's, Waiting's or the settings sheet's (menu.js
/// `keysSheet`: one look, each with its own keys). Only a press on its dim closes it (menu.js
/// 531 `e.target === el`): the panel's hitbox blocks the mouse, so the dim's below it is not
/// hovered and its mouse-down does not fire.
fn keys_sheet_over(k: &KeysSheet, tx: &Tx) -> AnyElement {
    let close = tx.clone();
    keys_sheet_element(k, KeysGrid::HUB, move |w, cx| {
        close.send(Click::SheetKeys, w, cx)
    })
}

/// The sheet itself, for any host: `on_close` runs on a press on the dim (the canvas's `?` uses
/// this with its own close).
pub(crate) fn keys_sheet_element(
    k: &KeysSheet,
    grid: KeysGrid,
    on_close: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let groups: Vec<(&str, Vec<(String, String)>)> = k
        .groups
        .iter()
        .map(|g| (g.title.as_str(), g.rows.clone()))
        .collect();
    let panel = keys_panel_in(grid, &k.title, "? or esc closes", &groups)
        .occlude()
        .debug_selector(|| "keys-panel".into());
    // The panel rises while the dim fades in behind it (`cmKeysUp`, `cmKeysFade`).
    let panel = motion::play(panel, "keys-panel-up", motion::KEYS_PANEL, |p, t| {
        p.relative().top(u(motion::KEYS_RISE * (1. - t))).opacity(t)
    });
    let wrap = keys_sheet(panel)
        .id("keys-sheet")
        .debug_selector(|| "keys-sheet".into())
        .occlude()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| on_close(w, cx));
    motion::play(wrap, "keys-sheet", motion::KEYS_DIM, |w, t| {
        w.bg(color_a(KEYS_SCRIM_A).opacity(t))
    })
}

impl Render for MenuView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = size_f(window.viewport_size());
        let (ink, bumps) = self.sidebar_motion(size.0, window);
        let turn = self.logo_turn(window);
        // The drag ended, dropped or released anywhere: nothing is over a target any more.
        if !cx.has_active_drag() {
            self.drop_over = (None, None);
        }
        let tx = Tx {
            me: cx.entity().downgrade(),
            hot: self.side_hot(),
            scroll: self.side_scroll.clone(),
            wait_scroll: self.wait_scroll.clone(),
            follow: self.follow.clone(),
            page: self.page.clone(),
            slide: playing(self.side_slide),
            slide_from: self.slide_from,
            ink,
            bumps,
            turn,
            closing: self.closing(),
            drop: self.dropping(),
            covered: covered(&self.scene),
        };
        if tx.closing.is_some() {
            self.closing_drawn(cx);
        }
        let toast = self.toast(cx).map(|t| {
            // Over everything, centred, `TOAST_BOTTOM` up (menu.css `.cm-toast`); clicks go
            // through it.
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(u(TOAST_BOTTOM))
                .flex()
                .justify_center()
                .child(menu_toast(&t).debug_selector(|| "menu-toast".into()))
        });
        let local = self.local.clone();
        let wait = self.wait_ui(cx);
        // The screen: the live one, or the fixture's backdrop (misc-7 dims menu-1).
        let back = match (&self.scene.screen, self.scene.backdrop) {
            (Some(s), _) => Some(screen(s, size.0, &tx)),
            (None, Backdrop::Menu1) => menu_fixtures::load("menu-1")
                .and_then(|m| m.screen)
                .map(|s| screen(&s, size.0, &tx)),
            _ => None,
        };
        let overlay = self.scene.overlay.as_ref();
        let bare = self.bare();
        // Over a live screen the scrim takes the clicks aimed at the screen behind it; a click on
        // it closes the sheet.
        let scrim = overlay.map(|_| {
            if self.scene.backdrop == Backdrop::Live {
                let dismiss = tx.clone();
                let scrim = menu_scrim(bare)
                    .occlude()
                    .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                        dismiss.send(Click::Dismiss, w, cx)
                    });
                motion::play(scrim, "menu-scrim", motion::HUB_IN, |s, t| s.opacity(t))
            } else {
                menu_scrim(bare).into_any_element()
            }
        });
        let root = div().size_full().relative();
        let root = if bare { root } else { root.bg(color(MENU_APP)) };
        root.on_mouse_move(
            cx.listener(|v, e: &MouseMoveEvent, _, cx| v.pointer_moved(e.position, cx)),
        )
        .children(back)
        .children(scrim)
        .children(overlay.map(|o| {
            let wait = (&wait, &mut self.wait_laid);
            overlay_at(o, size, &tx, &local, wait, window)
        }))
        .children(self.scene.keys.as_ref().map(|k| keys_sheet_over(k, &tx)))
        .children(toast)
    }
}

#[cfg(test)]
mod tests;
