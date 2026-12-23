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
    local: SheetUi,
    side_on: (Option<SideItem>, Option<SideItem>),
    side_scroll: gpui::ScrollHandle,
    wait_scroll: gpui::ScrollHandle,
    follow: table::Follow,
    page: table::Follow,
    side_slide: Option<(u64, Instant)>,
    slide_from: (bool, bool),
    entered: Option<Instant>,
    bumped: Vec<(SideItem, Instant)>,
    toast_at: Option<(u64, Instant)>,
    say_at: Option<(u64, Instant)>,
    copied_at: Option<(u64, Instant)>,
    pointer: Option<Point<Pixels>>,
    field_closing: Option<(String, u64, Option<Instant>)>,
    wait_opening: Option<(String, u64, Instant)>,
    wait_leaving: Option<(waiting::WaitLeaving, Option<Instant>)>,
    /// How Waiting's open rows are laid out, as they were last drawn.
    wait_laid: waiting::Kept,
    drop_over: (Option<SideItem>, Option<SideItem>),
}

fn name_field(s: &MenuScene) -> Option<&str> {
    s.screen.as_ref()?.shell.sidebar.name_field.as_deref()
}

/// gpui drops an animation's state when its element is not drawn (`with_element_state`), so an old
/// serial would play again.
fn playing(s: Option<(u64, Instant)>) -> Option<u64> {
    s.filter(|(_, at)| motion::since(*at) < Duration::from_millis(motion::SIDEBAR.ms + 50))
        .map(|(n, _)| n)
}

fn side_state(s: &MenuScene) -> Option<(bool, bool)> {
    let sb = &s.screen.as_ref()?.shell.sidebar;
    Some((sb.collapsed, sb.wide_anyway))
}

fn covered(s: &MenuScene) -> bool {
    s.overlay.is_some() || s.keys.is_some()
}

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

fn sh(s: &str) -> SharedString {
    SharedString::from(s.to_string())
}
#[derive(Clone)]
pub struct Tx {
    me: WeakEntity<MenuView>,
    pub hot: Option<SideItem>,
    pub scroll: gpui::ScrollHandle,
    pub wait_scroll: gpui::ScrollHandle,
    pub follow: table::Follow,
    pub page: table::Follow,
    pub slide: Option<u64>,
    pub slide_from: (bool, bool),
    pub ink: f32,
    pub bumps: Vec<(SideItem, f32)>,
    pub turn: f32,
    pub closing: Option<(String, u64)>,
    pub drop: Option<SideItem>,
    pub covered: bool,
}

pub struct RowDrag(pub SharedString);

const GHOST_GAP: f32 = 14.;

/// gpui draws a drag's view at the pointer less where the row was grabbed (`cursor_offset`): `grab`
/// is added back.
pub struct DragGhost {
    label: SharedString,
    grab: Point<Pixels>,
}

impl Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // gpui does not lay out a margin on a root view.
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
    pub fn send(&self, c: Click, _: &mut Window, cx: &mut App) {
        self.me.update(cx, |_, cx| cx.emit(c)).ok();
    }

    pub fn row_fx(&self, item: SideItem) -> RowFx {
        let bump = self.bumps.iter().find(|(i, _)| *i == item);
        RowFx {
            ink: self.ink,
            bump: bump.map_or(0., |(_, t)| motion::count_bump(*t)),
        }
    }

    pub fn on(&self, c: Click) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let tx = self.clone();
        let once = matches!(&c, Click::Key(k) if k.answers());
        move |e, w, cx| {
            if !(once && e.click_count() > 1) {
                tx.send(c.clone(), w, cx)
            }
        }
    }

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

    pub fn drag_over(&self, item: SideItem, over: bool, on_bulge: bool, cx: &mut App) {
        self.me
            .update(cx, |v, cx| {
                if v.report_over(item, over, on_bulge) {
                    cx.notify();
                }
            })
            .ok();
    }

    pub fn dropped(&self, i: usize, w: &mut Window, cx: &mut App) {
        self.me.update(cx, |v, _| v.drop_over = (None, None)).ok();
        self.send(Click::Drop(i), w, cx);
    }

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
    pub fn new(scene: MenuScene) -> Self {
        Self::live(scene)
    }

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

    pub(crate) fn dropping(&self) -> Option<SideItem> {
        self.drop_over.0.or(self.drop_over.1)
    }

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

    fn closing(&self) -> Option<(String, u64)> {
        let (text, n, at) = self.field_closing.as_ref()?;
        at.is_none_or(|at| motion::since(at) < Duration::from_millis(motion::FIELD_OUT.ms + 50))
            .then(|| (text.clone(), *n))
    }

    fn wait_opening_row(&self) -> Option<(String, u64)> {
        let (id, n, at) = self.wait_opening.as_ref()?;
        (motion::since(*at) < Duration::from_millis(motion::WAIT_OPEN.ms + 50))
            .then(|| (id.clone(), *n))
    }

    fn wait_leaving_row(&self) -> Option<waiting::WaitLeaving> {
        let (row, at) = self.wait_leaving.as_ref()?;
        at.is_none_or(|at| {
            motion::since(at) < Duration::from_millis(motion::WAIT_LEAVE_FOLD.total_ms() + 50)
        })
        .then(|| row.clone())
    }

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

    fn closing_drawn(&mut self, cx: &mut Context<Self>) {
        if let Some((_, _, at @ None)) = self.field_closing.as_mut() {
            *at = Some(motion::now());
            Self::redraw_after_slide(cx);
        }
    }

    fn logo_turn(&mut self, window: &mut Window) -> f32 {
        let at = *self.entered.get_or_insert_with(motion::now);
        let dur = motion::HUB_TURN.dur();
        if motion::since(at) >= dur {
            return 1.;
        }
        window.request_animation_frame();
        motion::since(at).as_secs_f32() / dur.as_secs_f32()
    }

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

    pub(crate) fn side_hot(&self) -> Option<SideItem> {
        self.side_on.0.or(self.side_on.1)
    }

    fn toast(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let t = self.scene.toast.clone()?;
        showing(&mut self.toast_at, t.serial, TOAST_MS, cx).then_some(t.text)
    }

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

    fn redraw_after_slide(cx: &mut Context<Self>) {
        let wait = std::time::Duration::from_millis(motion::SIDEBAR.ms + 60);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            this.update(cx, |_, cx| cx.notify()).ok();
        })
        .detach();
    }

    /// gpui tells an element that the pointer left only on a move while it is drawn (`on_hover`).
    pub fn leave(&mut self) {
        self.side_on = (None, None);
        self.entered = None;
        self.field_closing = None;
        self.wait_opening = None;
        self.wait_leaving = None;
    }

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
                self.side_on = (None, None);
            }
            // Not drawn while covered, the bulge never hears from gpui that the pointer left it.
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
            if let (Some(typed), None) = (name_field(&self.scene), name_field(&scene)) {
                let n = self.field_closing.as_ref().map_or(0, |c| c.1 + 1);
                self.field_closing = Some((typed.to_string(), n, None));
            }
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

fn screen(s: &Screen, w: f32, tx: &Tx) -> AnyElement {
    let m: MenuFit = fit_of(s, w);
    let inner = m.main_w - fit::MAIN_PAD;
    let main = home::main(&s.main, inner, tx);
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
                        .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                            list.send(Click::List, w, cx)
                        })
                        .flex_1()
                        .min_w_0()
                        .child({
                            let pad = div().flex_1().min_h_0().px(u(28.)).pt(u(22.)).pb(u(21.));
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

pub(super) fn tween_eased(
    el: gpui::Div,
    id: (&'static str, usize),
    f: impl Fn(gpui::Div, f32) -> gpui::Div + 'static,
) -> AnyElement {
    motion::play(el, id, motion::SIDEBAR, f)
}

fn keys_sheet_over(k: &KeysSheet, tx: &Tx) -> AnyElement {
    let close = tx.clone();
    keys_sheet_element(k, KeysGrid::HUB, move |w, cx| {
        close.send(Click::SheetKeys, w, cx)
    })
}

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
        let back = match (&self.scene.screen, self.scene.backdrop) {
            (Some(s), _) => Some(screen(s, size.0, &tx)),
            (None, Backdrop::Menu1) => menu_fixtures::load("menu-1")
                .and_then(|m| m.screen)
                .map(|s| screen(&s, size.0, &tx)),
            _ => None,
        };
        let overlay = self.scene.overlay.as_ref();
        let bare = self.bare();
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
