//! The canvas workbench view: owns the scene, the camera, one `ThreadWindow` entity per scene
//! window (keyed by `WinId`), the message cursor and the composer's text input. Translates keys,
//! wheel and drag into camera moves and selection changes.
//!
//! Two sources: a fixture `Scene` (mockup data; selection edits the scene) or live mode, where
//! the scene is re-derived from the `Model` at most once per frame (`derive`) and every key that
//! means something to the model goes through `Model::key` (ADR 0004 "Who owns input").

use std::{cell::RefCell, collections::HashMap, collections::HashSet, rc::Rc};

use clerse_protocol::NodeId;
use clerse_theme::{
    Icon,
    components::{self as ui, BarAction},
    tokens::u,
};
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render, ScrollWheelEvent, Task,
    Window, div, point, prelude::*, px,
};

use super::camera::Target;
use super::canvas::{Camera, LastOffsets, RouteCache, World, canvas, size_f};
use super::chrome;
use super::fit;
use super::input::{Submitted, TextInput};
use super::live::{self, Live, unix_ms};
use super::reader::ReaderView;
use super::window::{Anchor, Anchors, SelectWindow, ThreadWindow};
use super::*;
use crate::derive::{EMPTY_WIN, derive};
use crate::scene::{Body, Composer, Item, Rect, Scene, WinId};
use crate::select::{drawn_rects, message_order, select_window, window_views};
use crate::state::{Mode, Model, View};

/// Where the scene comes from.
pub enum Source {
    /// Mockup data. `saved` keeps each window's full-composer values while another window has
    /// the composer, so selection never moves one thread's mode or model to another.
    Fixture { saved: HashMap<WinId, Composer> },
    /// The daemon, through the model.
    Live(Box<Live>),
}

pub struct Workbench {
    pub scene: Scene,
    focus: FocusHandle,
    pub camera: Camera,
    pub windows: HashMap<WinId, Entity<ThreadWindow>>,
    /// The composer's text input (one live input; it is drawn in the full composer's window).
    pub input: Entity<TextInput>,
    /// The add-project field (ctrl-n).
    pub path_input: Entity<TextInput>,
    anchors: Anchors,
    last: LastOffsets,
    routes: RouteCache,
    /// Unsent composer text per window. The input follows the composer from window to window;
    /// its text stays with the window it was typed in, whatever changed the scene.
    drafts: HashMap<WinId, String>,
    /// The window whose draft is in the input now.
    composer_win: Option<WinId>,
    /// Attachment windows closed with `o` (fixture mode).
    pub hidden: HashSet<WinId>,
    /// Message cursor (window, item).
    pub cursor: Option<(WinId, usize)>,
    /// The marker shows after the first j/k, so a resting fixture matches its mockup.
    cursor_shown: bool,
    drag: Option<Point<Pixels>>,
    /// The canvas rect of the last frame: a resize keeps the world point at its centre.
    last_canvas: Option<Rect>,
    /// The camera still shows the fitted composition (`fit::initial_camera`): nobody panned or
    /// zoomed since, so a resize fits it again instead of only keeping the centre.
    camera_auto: bool,
    /// Live Reader view (created the first time `r` is pressed); shares `input`.
    pub reader: Option<Entity<ReaderView>>,
    /// Live menu (created the first time `tab` is pressed); draws `menu_live::scene`.
    pub menu_view: Option<Entity<super::menu::MenuView>>,
    pub source: Source,
    _tasks: Vec<Task<()>>,
}

impl Workbench {
    /// Fixture mode.
    pub fn new(scene: Scene, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cursor = scene.selected.and_then(|s| {
            message_order(&scene, &HashSet::new())
                .into_iter()
                .rfind(|(w, _)| *w == s)
        });
        let mut this = Self::build(
            scene,
            Source::Fixture {
                saved: HashMap::new(),
            },
            window,
            cx,
        );
        this.cursor = cursor;
        this.sync(cx);
        this
    }

    /// Live mode against the daemon on `socket_path()` (spawned if nobody answers).
    pub fn live(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cwd = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mut this = Self::with_model(Model::new(&cwd), window, cx);
        this._tasks = vec![
            live::run_connection(window, cx),
            live::run_ticker(window, cx),
        ];
        this
    }

    /// Live mode without a connection (tests drive the model directly).
    pub fn with_model(model: Model, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut l = Live::new("");
        l.model = model;
        let empty = Scene {
            crumb: vec![],
            sections: vec![],
            windows: vec![],
            links: vec![],
            selected: None,
            zoom_percent: 100,
            inbox: 0,
            minimap: true,
            sample_data: false,
            focus: false,
        };
        let mut this = Self::build(empty, Source::Live(Box::new(l)), window, cx);
        this.refresh(cx);
        this
    }

    fn build(scene: Scene, source: Source, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| TextInput::new("", cx));
        let path_input = cx.new(|cx| TextInput::new("", cx));
        cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
            t.on_submit(e.0.clone(), w, cx)
        })
        .detach();
        cx.subscribe_in(&path_input, window, |t, _, e: &Submitted, w, cx| {
            if let Some(l) = t.live_mut() {
                l.model.path_input.set(&e.0);
            }
            t.model_key("enter", false, w, cx);
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus);
        Workbench {
            scene,
            focus,
            camera: Camera {
                pan: point(0., 0.),
                zoom: 1.,
            },
            windows: HashMap::new(),
            input,
            path_input,
            anchors: Rc::default(),
            last: Rc::new(RefCell::new(HashMap::new())),
            routes: Rc::default(),
            drafts: HashMap::new(),
            composer_win: None,
            hidden: HashSet::new(),
            cursor: None,
            cursor_shown: false,
            drag: None,
            last_canvas: None,
            camera_auto: false,
            reader: None,
            menu_view: None,
            source,
            _tasks: vec![],
        }
    }

    pub fn live_mut(&mut self) -> Option<&mut Live> {
        match &mut self.source {
            Source::Live(l) => Some(l),
            Source::Fixture { .. } => None,
        }
    }

    pub fn live_ref(&self) -> Option<&Live> {
        match &self.source {
            Source::Live(l) => Some(l),
            Source::Fixture { .. } => None,
        }
    }

    // ---------------------------------------------------------------- live plumbing

    /// Run `f` on the live state, then let the view follow the model (focus, scene, prompt).
    pub fn with_live(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Live),
    ) {
        if let Some(l) = self.live_mut() {
            f(l);
            self.after_model(window, cx);
        }
    }

    /// One key for the model. While a request card has the keys, keys right after it appeared
    /// (the `ModalGuard` grace period) and held keys are dropped.
    /// Returns false when the key was dropped.
    fn model_key(
        &mut self,
        key: &str,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(l) = self.live_mut() else {
            return true;
        };
        l.sync_guard();
        let menu = l.model.view == View::Menu;
        // The guard protects the card on screen; the menu has none. A held decision key in the
        // inbox would answer one request after another: dropped.
        let blocked = if menu {
            held && matches!(key, "y" | "a" | "n" | "N")
        } else {
            l.model.mode == Mode::Modal && (held || l.guard.blocks(l.now_ms()))
        };
        if blocked {
            return false;
        }
        let calls = l.model.key(key);
        l.send_all(calls);
        if !menu && l.model.view == View::Menu {
            // The menu opened: refresh projects and every project's nodes (ADR 0004 "Known limits").
            let refresh = l.model.menu_refresh();
            l.send_all(refresh);
        }
        l.sync_guard();
        let replay = std::mem::take(&mut l.model.replay);
        self.after_model(window, cx);
        // Palette commands that are view actions: run them as their keys would on the canvas.
        for k in replay {
            self.view_key(k, window, cx);
        }
        true
    }

    /// The canvas keys bound to view actions (`views::bind_keys`), by key name.
    fn view_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            "m" => self.toggle(Toggle::Minimap, cx),
            "z" => self.toggle(Toggle::Focus, cx),
            "p" => self.toggle(Toggle::Park, cx),
            "o" => self.toggle_attachment(cx),
            "+" => self.zoom_step(1.2, window, cx),
            "-" => self.zoom_step(1. / 1.2, window, cx),
            "0" => self.zoom_step(0., window, cx),
            _ => {}
        }
    }

    /// The view follows the model: focus goes where the mode says, a refused prompt goes back
    /// into the input, and the scene is re-derived on the next frame.
    fn after_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (input, path_input, canvas) = (
            self.input.clone(),
            self.path_input.clone(),
            self.focus.clone(),
        );
        let Some(l) = self.live_mut() else { return };
        l.dirty = true;
        if !l.model.prompt.text.is_empty() && input.read(cx).content.is_empty() {
            let text = l.model.prompt.take();
            input.update(cx, |i, cx| {
                i.set_text(text);
                cx.notify();
            });
        }
        let in_input = input.read(cx).focus.is_focused(window);
        let in_path = path_input.read(cx).focus.is_focused(window);
        match l.model.mode {
            Mode::Insert if !in_input => window.focus(&input.read(cx).focus.clone()),
            Mode::AddProject if !in_path => {
                let text = l.model.path_input.text.clone();
                path_input.update(cx, |i, cx| {
                    i.set_text(text);
                    cx.notify();
                });
                window.focus(&path_input.read(cx).focus.clone());
            }
            Mode::Normal if in_input || in_path => window.focus(&canvas),
            _ => {}
        }
        cx.notify();
    }

    /// Enter in the composer.
    fn on_submit(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.with_live(window, cx, |l| {
            let calls = l.model.submit(&text);
            l.send_all(calls);
        });
    }

    /// Live top-level view (fixtures are always the canvas).
    pub fn view(&self) -> View {
        self.live_ref().map_or(View::Canvas, |l| l.model.view)
    }

    /// Camera, wheel, drag and the canvas toggles act only while the canvas is shown, so its
    /// pan, zoom and parked windows are as they were after a round trip through the Reader.
    fn on_canvas(&self) -> bool {
        self.view() == View::Canvas
    }

    /// Re-derive what the current view shows from the model if anything changed (at most once
    /// per frame). Reader: returns whether there is a thread to show.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.view() == View::Reader && self.refresh_reader(cx) {
            return;
        }
        self.refresh_canvas(cx);
    }

    fn refresh_reader(&mut self, cx: &mut Context<Self>) -> bool {
        let input = self.input.clone();
        let Source::Live(l) = &mut self.source else {
            return false;
        };
        if !l.dirty {
            return self.reader.is_some();
        }
        l.dirty = false;
        let t = std::time::Instant::now();
        l.ui.fork_heads = l.model.fork_heads.clone();
        let wide = self.reader.as_ref().is_some_and(|r| r.read(cx).wide);
        let Some(lr) = crate::reader::reader_scene(&l.model, &l.ui, unix_ms(), wide) else {
            // Nothing to read (no project, parked thread): back to the canvas, which works.
            l.model.view = View::Canvas;
            l.model.status = "nothing to read: no thread selected".into();
            l.dirty = true;
            self.reader = None;
            return false;
        };
        l.derives += 1;
        l.derive_ms = Some(t.elapsed().as_secs_f64() * 1e3);
        l.node_of_item = lr.node_of_item;
        l.win_of_node = lr.win_of_node;
        let offline = !l.model.connected;
        let this = cx.entity().downgrade();
        let reader = self
            .reader
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    let mut r = ReaderView::live(lr.scene.clone(), input, cx);
                    r.on_rail = Some(std::rc::Rc::new(move |a, w, cx| {
                        this.update(cx, |t, cx| t.rail(a, w, cx)).ok();
                    }));
                    r
                })
            })
            .clone();
        reader.update(cx, |r, cx| {
            r.set_live(lr.scene, lr.win, lr.cursor, lr.card, offline);
            cx.notify();
        });
        // The composer follows the selected thread here too; drafts stay per thread.
        self.move_draft(Some(lr.win), cx);
        true
    }

    /// Rail Canvas / Reader: the same as `c` / `r` (same rules: never while typing).
    fn rail(&mut self, a: ui::RailAction, window: &mut Window, cx: &mut Context<Self>) {
        let key = match a {
            ui::RailAction::Canvas => "c",
            ui::RailAction::Reader => "r",
            _ => return,
        };
        // A click must not switch views (and move the composer) under the user's cursor.
        if self.input.read(cx).focus.is_focused(window) {
            return;
        }
        self.model_key(key, false, window, cx);
    }

    fn refresh_canvas(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        if !l.dirty {
            return;
        }
        l.dirty = false;
        let t = std::time::Instant::now();
        // Fork heads live in the Model (persisted per project); UiState gets a copy per derive.
        l.ui.fork_heads = l.model.fork_heads.clone();
        let d = derive(&l.model, &l.ui, unix_ms());
        l.derives += 1;
        l.derive_ms = Some(t.elapsed().as_secs_f64() * 1e3);
        let mut scene = d.scene;
        scene.inbox = l.model.permissions.len() as u32;
        l.node_of_item = d.node_of_item;
        l.win_of_node = d.win_of_node;
        let moved = d.cursor != self.cursor;
        self.cursor = d.cursor;
        self.cursor_shown = true;
        self.scene = scene;
        self.sync(cx);
        if moved && let Some((w, i)) = self.cursor {
            self.scroll_to(w, i, cx);
        }
    }

    /// Live: keep the selected window in view and centre a fresh project (`camera::Follow`).
    fn follow(&mut self, c: Rect) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(sel) = self.scene.selected else {
            return;
        };
        let Some(r) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == sel)
            .map(|w| w.rect)
        else {
            return;
        };
        let t = Target {
            project: l.model.project,
            node: l.model.selected,
            win: sel,
            fresh: sel == EMPTY_WIN,
            rect: r,
            requests: l.model.permissions.len(),
        };
        let cam = &mut self.camera;
        let (minimap, focus) = (self.scene.minimap, self.scene.focus);
        if let Some((pan, zoom)) =
            l.follow
                .step(t, (cam.pan.x, cam.pan.y), cam.zoom, c, minimap, focus)
        {
            // Zoom changes only when a project opens, before its windows were measured.
            cam.zoom = zoom;
            cam.pan = point(pan.0, pan.1);
            // Fitted on opening: resizes keep fitting until the camera moves for another reason.
            self.camera_auto = l.follow.fitted;
        }
    }

    // ---------------------------------------------------------------- scene → entities

    /// Push scene state into the window entities (creating missing ones, dropping stale ones);
    /// only windows whose view changed are notified. Then move the drafts with the composer.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let ids: HashSet<WinId> = self.scene.windows.iter().map(|w| w.id).collect();
        self.windows.retain(|id, _| ids.contains(id));
        self.hidden.retain(|id| ids.contains(id));
        self.last.borrow_mut().retain(|a, _| match a {
            Anchor::Msg(w, _) | Anchor::Icon(w, _, _) | Anchor::Body(w) => ids.contains(w),
        });
        let mut composer_win = None;
        let mut placeholder = None;
        for w in &self.scene.windows {
            if let Body::Thread {
                composer: Composer::Full { placeholder: p, .. },
                ..
            } = &w.body
            {
                composer_win = Some(w.id);
                placeholder = Some(p.clone());
            }
        }
        if let Some(p) = placeholder {
            self.input.update(cx, |i, _| i.placeholder = p.into());
        }
        let status = match &self.source {
            Source::Live(l) => Some((l.model.status.clone(), l.model.status_is_error())),
            Source::Fixture { .. } => None,
        };
        let shown = self.cursor_shown;
        for v in window_views(&self.scene, &self.hidden) {
            let id = v.win.id;
            let selected = self.scene.selected == Some(id);
            let full = composer_win == Some(id);
            let cursor = self
                .cursor
                .filter(|(cw, _)| shown && *cw == id)
                .map(|(_, i)| i);
            let input = full.then(|| self.input.clone());
            let status = if full { status.clone() } else { None };
            let anchors = self.anchors.clone();
            let entity = self
                .windows
                .entry(id)
                .or_insert_with(|| {
                    let e = cx.new(|_| ThreadWindow::new(v.win.clone(), anchors));
                    cx.subscribe(&e, |t: &mut Self, _, ev: &SelectWindow, cx| {
                        t.click_window(ev.0, cx)
                    })
                    .detach();
                    e
                })
                .clone();
            entity.update(cx, |t, cx| {
                let mut changed = t.apply(v, selected, cursor);
                if t.input.as_ref().map(Entity::entity_id) != input.as_ref().map(Entity::entity_id)
                {
                    t.input = input;
                    changed = true;
                }
                if t.status != status {
                    t.status = status;
                    changed = true;
                }
                if changed {
                    cx.notify();
                }
            });
        }
        self.move_draft(composer_win, cx);
        cx.notify();
    }

    /// The composer moved to `to` (or left): stash the input's text under the window it was
    /// typed in and bring back `to`'s own draft (or nothing). The scene is re-derived lazily (at
    /// render), so keys can land in the input before the move is seen: text typed while there was
    /// no composer window, or in a window that no longer exists (the "New thread" stand-in became
    /// the real thread), stays in the input instead of being dropped.
    fn move_draft(&mut self, to: Option<WinId>, cx: &mut Context<Self>) {
        if to == self.composer_win {
            return;
        }
        let text = self.input.read(cx).content.to_string();
        // Live: the model's threads (the canvas scene is stale while the Reader shows).
        let exists = |w: &WinId| match &self.source {
            Source::Live(l) => l.win_of_node.values().any(|x| x == w),
            Source::Fixture { .. } => self.scene.windows.iter().any(|x| x.id == *w),
        };
        let from = self.composer_win.filter(exists);
        self.composer_win = to;
        let Some(from) = from else {
            if text.is_empty()
                && let Some(d) = to.and_then(|w| self.drafts.remove(&w))
            {
                self.input.update(cx, |i, cx| {
                    i.set_text(d);
                    cx.notify();
                });
            }
            return;
        };
        if text.is_empty() {
            self.drafts.remove(&from);
        } else {
            self.drafts.insert(from, text);
        }
        let restored = to.and_then(|w| self.drafts.remove(&w)).unwrap_or_default();
        self.input.update(cx, |i, cx| {
            i.set_text(restored);
            cx.notify();
        });
    }

    // ---------------------------------------------------------------- selection

    fn click_window(&mut self, id: WinId, cx: &mut Context<Self>) {
        let last = match self.scene.windows.iter().find(|w| w.id == id) {
            Some(Win {
                body: Body::Thread { items, .. },
                folded: false,
                ..
            }) if !items.is_empty() => Some((id, items.len() - 1)),
            _ => None,
        };
        match &mut self.source {
            Source::Fixture { saved } => {
                if let Some(c) = last {
                    self.cursor = Some(c);
                }
                select_window(&mut self.scene, id, saved);
                self.sync(cx);
            }
            Source::Live(l) => {
                // The model's selection moves to the window's last message; derive follows.
                if let Some(n) = last.and_then(|c| l.node_of_item.get(&c).copied()) {
                    l.model.select(Some(n));
                    l.dirty = true;
                    cx.notify();
                }
            }
        }
    }

    /// Scroll window `w` so item `i` is visible (not in LOD, where items are one element).
    fn scroll_to(&mut self, w: WinId, i: usize, cx: &mut Context<Self>) {
        let zoom = self.camera.zoom;
        if let Some(e) = self.windows.get(&w) {
            e.update(cx, |t, _| {
                if !t.lod(zoom) {
                    t.follow_tail = false;
                    t.scroll.scroll_to_item(i);
                }
            });
        }
    }

    /// j / k: next / previous message across windows; its window becomes the selected one.
    pub fn move_cursor(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_ref().is_some() {
            self.model_key(if delta > 0 { "j" } else { "k" }, false, window, cx);
            return;
        }
        let order = message_order(&self.scene, &self.hidden);
        if order.is_empty() {
            return;
        }
        let next = match self.cursor.and_then(|c| order.iter().position(|o| *o == c)) {
            Some(i) => (i as i32 + delta).clamp(0, order.len() as i32 - 1) as usize,
            None => 0,
        };
        let (w, i) = order[next];
        self.cursor = Some((w, i));
        self.cursor_shown = true;
        if let Source::Fixture { saved } = &mut self.source {
            select_window(&mut self.scene, w, saved);
        }
        self.sync(cx);
        self.scroll_to(w, i, cx);
    }

    /// o: show / hide the attachment windows of the cursor's message.
    pub fn toggle_attachment(&mut self, cx: &mut Context<Self>) {
        if self.view() == View::Reader {
            if let Some(r) = &self.reader {
                r.update(cx, |r, cx| r.toggle_side(cx));
            }
            return;
        }
        if !self.on_canvas() {
            return;
        }
        let Some((wid, i)) = self.cursor else { return };
        if let Source::Live(l) = &mut self.source {
            let Some(node) = l.node_of_item.get(&(wid, i)).copied() else {
                return;
            };
            let tools = l
                .model
                .nodes
                .iter()
                .find(|n| n.id == node)
                .map_or(0, |n| n.content.tools.len());
            let keys: Vec<(NodeId, usize)> = (0..tools).map(|t| (node, t)).collect();
            let open = keys.iter().any(|k| l.ui.open_attachments.contains(k));
            for k in keys {
                if open {
                    l.ui.open_attachments.remove(&k);
                } else {
                    l.ui.open_attachments.insert(k);
                }
            }
            l.dirty = true;
            return cx.notify();
        }
        let Some(w) = self.scene.windows.iter().find(|w| w.id == wid) else {
            return;
        };
        let Body::Thread { items, .. } = &w.body else {
            return;
        };
        let Some(Item::Assistant { attachments, .. }) = items.get(i) else {
            return;
        };
        let targets: Vec<WinId> = attachments.iter().filter_map(|a| a.opens).collect();
        if targets.is_empty() {
            return;
        }
        let any_shown = targets.iter().any(|t| !self.hidden.contains(t));
        for t in targets {
            if any_shown {
                self.hidden.insert(t);
            } else {
                self.hidden.remove(&t);
            }
        }
        self.sync(cx);
    }

    /// m / z / p: UI-only toggles (live: `UiState`; fixture: the scene's own flags).
    fn toggle(&mut self, what: Toggle, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        let selected = self.scene.selected;
        match &mut self.source {
            Source::Live(l) => {
                match what {
                    Toggle::Minimap => l.ui.minimap = !l.ui.minimap,
                    Toggle::Focus => l.ui.focus = !l.ui.focus,
                    Toggle::Park => {
                        // WinId is the thread's head node (ADR 0004 "Streaming").
                        if let Some(head) = selected.map(|w| w as NodeId)
                            && !l.ui.parked.remove(&head)
                        {
                            l.ui.parked.insert(head);
                        }
                    }
                }
                l.dirty = true;
            }
            Source::Fixture { .. } => match what {
                Toggle::Minimap => self.scene.minimap = !self.scene.minimap,
                Toggle::Focus => self.scene.focus = !self.scene.focus,
                // ponytail: fixtures have no park state; their folded windows are data.
                Toggle::Park => {}
            },
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- camera

    /// Zoom keeping the screen point `at` fixed. Scroll offsets are px, so rescale them too.
    pub fn set_zoom(&mut self, zoom: f32, at: Point<f32>, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        self.camera_auto = false;
        let ratio = self.camera.zoom_about(zoom, at);
        self.rescale_scrolls(ratio, cx);
        cx.notify();
    }

    fn zoom_step(&mut self, factor: f32, window: &Window, cx: &mut Context<Self>) {
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let target = if factor == 0. {
            1.
        } else {
            self.camera.zoom * factor
        };
        self.set_zoom(target, point(c.x + c.w / 2., c.y + c.h / 2.), cx);
    }

    fn pan_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        self.camera_auto = false;
        self.camera.pan.x += dx;
        self.camera.pan.y += dy;
        cx.notify();
    }

    /// Enter / i on the canvas: live mode asks the model (it may answer a question card instead).
    fn focus_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_ref().is_some() {
            self.model_key("enter", false, window, cx);
            return;
        }
        let f = self.input.read(cx).focus.clone();
        window.focus(&f);
    }

    /// Esc: back to normal mode; the canvas takes the keys.
    fn focus_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A dropped Esc (the request card's grace period) leaves the focus in the composer too.
        if self.model_key("escape", false, window, cx) {
            window.focus(&self.focus);
        }
    }

    /// Keys with no canvas binding (g, G, f, ctrl-n, [ ], ctrl-c, ?, :, y a n d …) go to the
    /// model in live mode. Keys typed into an input belong to that input.
    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.live_ref().is_none()
            || self.input.read(cx).focus.is_focused(window)
            || self.path_input.read(cx).focus.is_focused(window)
        {
            return;
        }
        let Some(key) = live::key_name(&e.keystroke) else {
            return;
        };
        // Reader `e`: widen / narrow the right column (view-only state).
        if key == "e"
            && self.view() == View::Reader
            && self
                .live_ref()
                .is_some_and(|l| l.model.mode == Mode::Normal)
            && let Some(r) = &self.reader
        {
            r.update(cx, |r, cx| {
                r.wide = !r.wide;
                cx.notify();
            });
            return self.after_model(window, cx);
        }
        self.model_key(&key, e.is_held, window, cx);
    }

    fn on_wheel(&mut self, e: &ScrollWheelEvent, _: &mut Window, cx: &mut Context<Self>) {
        let d = e.delta.pixel_delta(px(20.));
        if e.modifiers.control {
            let at = point(f32::from(e.position.x), f32::from(e.position.y));
            self.set_zoom(self.camera.zoom * (1. + f32::from(d.y) * 0.002), at, cx);
        } else {
            self.pan_by(d.x.into(), d.y.into(), cx);
        }
    }

    /// A fixture's first frame, or a resize while nobody has moved the camera since it was fitted
    /// (a fixture, or a project `Follow` just opened): fit the composition to the canvas. Any other
    /// resize keeps the world point at the canvas centre. Never zooms once the user has.
    fn fit_camera(&mut self, c: Rect, cx: &mut Context<Self>) {
        if self.last_canvas.is_none() && self.live_ref().is_none() {
            self.camera_auto = true;
        }
        match self.last_canvas {
            Some(old) if old == c => {}
            _ if self.camera_auto => {
                let (pan, zoom) = fit::initial_camera(c);
                self.rescale_scrolls(zoom / self.camera.zoom, cx);
                self.camera = Camera {
                    pan: point(pan.0, pan.1),
                    zoom,
                };
            }
            Some(old) => {
                let pan = fit::recentre((self.camera.pan.x, self.camera.pan.y), old, c);
                self.camera.pan = point(pan.0, pan.1);
            }
            None => {}
        }
        self.last_canvas = Some(c);
    }

    /// Window scroll offsets are px: a zoom by `ratio` scales them too.
    fn rescale_scrolls(&self, ratio: f32, cx: &mut Context<Self>) {
        if ratio == 1. {
            return;
        }
        for e in self.windows.values() {
            let s = &e.read(cx).scroll;
            s.set_offset(s.offset() * ratio);
        }
    }

    /// The canvas inside the clay frame, with its chrome.
    fn canvas_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.anchors.borrow_mut().clear();
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        self.fit_camera(c, cx);
        if self.on_canvas() {
            self.follow(c);
        }
        let rects = drawn_rects(&self.scene, &self.hidden);
        let world = canvas(
            World {
                scene: &self.scene,
                windows: &self.windows,
                anchors: &self.anchors,
                last: &self.last,
                routes: &self.routes,
                rects: &rects,
                screen: c,
            },
            self.camera,
        );
        let this = cx.entity().downgrade();
        let on_bar = move |a: BarAction, window: &mut Window, cx: &mut App| {
            this.update(cx, |t, cx| match a {
                BarAction::ZoomIn => t.zoom_step(1.2, window, cx),
                BarAction::ZoomOut => t.zoom_step(1. / 1.2, window, cx),
                // ponytail: Section and Tidy have no behaviour yet (SPEC §7.7: Tidy re-runs the
                // auto layout, which arrives with layout.rs).
                BarAction::Section | BarAction::Tidy => {}
            })
            .ok();
        };
        let focus = self.scene.focus;
        let pop = fit::popouts(c, focus, self.scene.minimap);
        let offline = self.live_ref().is_some_and(|l| !l.model.connected);
        let mut frame = ui::frame((c.x, c.y, c.w, c.h), chrome::notches(c, pop))
            .own_grid()
            .on_canvas(world)
            .overlay({
                let rail = ui::rail(false, (self.scene.inbox > 0).then_some(self.scene.inbox))
                    .disconnected(offline);
                if self.live_ref().is_some() {
                    let this = cx.entity().downgrade();
                    rail.on_action(move |a, w, cx| {
                        this.update(cx, |t, cx| t.rail(a, w, cx)).ok();
                    })
                } else {
                    rail
                }
            })
            .overlay(chrome::crumb(&self.scene, c, pop.crumb_len))
            .overlay(chrome::bottom_bar(
                chrome::zoom_label(&self.scene, self.camera),
                focus,
                c,
                pop,
                on_bar,
            ));
        if pop.minimap {
            for e in chrome::minimap(&self.scene, &rects, self.camera, c) {
                frame = frame.overlay(e);
            }
        }
        if self.scene.sample_data {
            frame = frame.overlay(chrome::sample_tag());
        }
        frame.into_any_element()
    }

    // ---------------------------------------------------------------- overlays

    /// The menu (SPEC §7.3 `tab`), drawn over the canvas, which stays as it was. The scene is
    /// rebuilt from the model on every frame the workbench renders (keys, events, the ticker's
    /// countdown); `set_scene` only notifies when it changed.
    fn menu(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(l) = self.live_ref() else {
            return div().into_any_element();
        };
        let scene = crate::menu_live::scene(&l.model.menu_live(unix_ms()), &l.model.menu);
        let view = match &self.menu_view {
            Some(v) => {
                v.update(cx, |m, cx| m.set_scene(scene, cx));
                v.clone()
            }
            None => {
                let v = cx.new(|_| super::menu::MenuView::live(scene));
                self.menu_view = Some(v.clone());
                v
            }
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            // Clicks and the wheel stop here, not on the canvas windows underneath.
            .occlude()
            .child(view)
            .into_any_element()
    }

    /// ctrl-n: one field over the dimmed canvas (misc-5's palette input).
    fn add_project_overlay(&self, h: f32) -> AnyElement {
        centred(
            h,
            ui::palette_panel(620.)
                .child(ui::palette_input_row(
                    Icon::FolderOpen,
                    "Add a workspace",
                    self.path_input.clone(),
                ))
                .child(ui::palette_footer(&[("↵", "add"), ("esc", "cancel")])),
            140.,
        )
    }

    /// ?: the keys (SPEC §7.3) on a plain sheet.
    fn help_overlay(h: f32) -> AnyElement {
        let rows: &[(&str, &[(&str, &str)])] = &[
            (
                "Thread",
                &[
                    ("j k", "next / previous message"),
                    ("g g", "first message"),
                    ("G", "last message"),
                    ("↵ i", "write in the composer"),
                    ("esc", "back to the canvas"),
                    ("f", "fork from the selected message"),
                    ("ctrl c", "cancel the running turn"),
                ],
            ),
            (
                "Request card",
                &[
                    ("y", "allow once"),
                    ("a", "always allow this tool"),
                    ("n", "deny"),
                    ("d", "defer"),
                ],
            ),
            (
                "Canvas",
                &[
                    ("h l", "pan (arrows too)"),
                    ("+ - 0", "zoom in / out / reset"),
                    ("o", "open / close attachments"),
                    ("p", "park the window"),
                    ("m", "minimap"),
                    ("z", "focus stage"),
                ],
            ),
            (
                "Workspaces",
                &[
                    ("ctrl n", "add a workspace"),
                    ("[ ]", "previous / next workspace"),
                    ("?", "this sheet (any key closes)"),
                ],
            ),
        ];
        let mut panel = ui::palette_panel(460.).pb(u(12.));
        for (label, keys) in rows {
            panel = panel.child(ui::sheet_label(label));
            for (k, what) in keys.iter() {
                panel = panel.child(ui::help_row(k, what));
            }
        }
        centred(h, panel, 90.)
    }
}

#[derive(Clone, Copy)]
enum Toggle {
    Minimap,
    Focus,
    Park,
}

use crate::scene::Win;

/// Scrim plus `panel` centred horizontally, `top` design px from the top of a 1000 px window
/// (less in a shorter one); a panel taller than the rest of the window scrolls (`fit::sheet_top`).
fn centred(h: f32, panel: gpui::Div, top: f32) -> AnyElement {
    let (top, max_h) = fit::sheet_top(h, top);
    ui::scrim()
        .flex()
        .flex_col()
        .items_center()
        .pt(u(top))
        .child(panel.id("modal-sheet").max_h(u(max_h)).overflow_y_scroll())
        .into_any_element()
}

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = self
            .live_ref()
            .and_then(|l| l.stats.as_ref())
            .map(|_| std::time::Instant::now());
        self.refresh(cx);
        let reading = self.view() == View::Reader;
        let (adding, help) = match self.live_ref() {
            Some(l) => (l.model.mode == Mode::AddProject, l.model.help),
            None => (false, false),
        };
        // The Reader replaces the canvas; keys still arrive here (one focus, one keymap).
        let content = match self.reader.clone() {
            Some(r) if reading => r.into_any_element(),
            _ => self.canvas_frame(window, cx),
        };
        let menu = (self.view() == View::Menu).then(|| self.menu(window, cx));
        let win_h = size_f(window.viewport_size()).1;

        let root = div()
            .id("workbench")
            // In the menu no canvas binding fires: every key reaches `on_key` and the model.
            .key_context(if menu.is_some() { "Menu" } else { CONTEXT })
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .on_action(cx.listener(|t, _: &SelectNext, w, cx| t.move_cursor(1, w, cx)))
            .on_action(cx.listener(|t, _: &SelectPrev, w, cx| t.move_cursor(-1, w, cx)))
            .on_action(cx.listener(|t, _: &FocusComposer, w, cx| t.focus_composer(w, cx)))
            .on_action(cx.listener(|t, _: &FocusCanvas, w, cx| t.focus_canvas(w, cx)))
            .on_action(cx.listener(|t, _: &PanLeft, _, cx| t.pan_by(80., 0., cx)))
            .on_action(cx.listener(|t, _: &PanRight, _, cx| t.pan_by(-80., 0., cx)))
            .on_action(cx.listener(|t, _: &PanUp, _, cx| t.pan_by(0., 80., cx)))
            .on_action(cx.listener(|t, _: &PanDown, _, cx| t.pan_by(0., -80., cx)))
            .on_action(cx.listener(|t, _: &ZoomIn, w, cx| t.zoom_step(1.2, w, cx)))
            .on_action(cx.listener(|t, _: &ZoomOut, w, cx| t.zoom_step(1. / 1.2, w, cx)))
            .on_action(cx.listener(|t, _: &ZoomReset, w, cx| t.zoom_step(0., w, cx)))
            .on_action(cx.listener(|t, _: &ToggleMinimap, _, cx| t.toggle(Toggle::Minimap, cx)))
            .on_action(cx.listener(|t, _: &ToggleFocus, _, cx| t.toggle(Toggle::Focus, cx)))
            .on_action(cx.listener(|t, _: &Park, _, cx| t.toggle(Toggle::Park, cx)))
            .on_action(cx.listener(|t, _: &ToggleAttachment, _, cx| t.toggle_attachment(cx)))
            .on_key_down(cx.listener(Self::on_key))
            .on_scroll_wheel(cx.listener(Self::on_wheel))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|t, e: &MouseDownEvent, w, _| {
                    t.drag = Some(e.position);
                    w.focus(&t.focus);
                }),
            )
            .on_mouse_up(MouseButton::Left, cx.listener(|t, _, _, _| t.drag = None))
            .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, _, cx| {
                if let (Some(last), true) = (t.drag, e.dragging()) {
                    let d = e.position - last;
                    t.drag = Some(e.position);
                    t.pan_by(d.x.into(), d.y.into(), cx);
                }
            }))
            .child(content)
            .children(menu)
            .children(adding.then(|| self.add_project_overlay(win_h)))
            .children(help.then(|| Self::help_overlay(win_h)));
        if let (Some(t), Some(l)) = (started, self.live_mut()) {
            let derive_ms = l.derive_ms.take();
            if let Some(s) = &mut l.stats {
                s.frame(t, derive_ms);
            }
        }
        root
    }
}

#[cfg(test)]
mod tests {
    //! Pointer and keyboard routing through gpui's real hit-testing and key dispatch (test
    //! platform; headless sway has no pointer device).
    use super::*;
    use crate::fixtures;
    use crate::scene::{Composer, Span};
    use gpui::{Modifiers, ScrollDelta, TestAppContext, TouchPhase, VisualTestContext};

    fn open(scene: Scene, cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
        cx.update(crate::views::bind_keys);
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::new(scene, w, cx));
        cx.run_until_parked();
        (wb, cx)
    }

    /// Windows whose entity carries the full composer (and with it the live input).
    fn full_windows(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<WinId> {
        wb.read_with(cx, |t, cx| {
            let mut v: Vec<WinId> = t
                .windows
                .iter()
                .filter(|(_, e)| {
                    let w = e.read(cx);
                    let full = matches!(
                        w.win.body,
                        Body::Thread {
                            composer: Composer::Full { .. },
                            ..
                        }
                    );
                    assert_eq!(full, w.input.is_some(), "input lives in the full composer");
                    full
                })
                .map(|(id, _)| *id)
                .collect();
            v.sort();
            v
        })
    }

    #[gpui::test]
    fn the_fixture_fits_the_window_until_the_user_moves_the_camera(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        let cam = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera);
        let resize = |cx: &mut VisualTestContext, w: f32, h: f32| {
            cx.simulate_resize(gpui::size(px(w), px(h)));
            cx.run_until_parked();
        };
        for (w, h) in [(2240., 1300.), (1000., 640.), (1280., 800.), (1600., 1000.)] {
            resize(cx, w, h);
            let ((x, y), z) = fit::initial_camera(chrome::canvas_rect(w, h));
            assert_eq!(
                cam(cx),
                Camera {
                    pan: point(x, y),
                    zoom: z
                },
                "{w}"
            );
        }
        assert_eq!(
            cam(cx),
            Camera {
                pan: point(0., 0.),
                zoom: 1.
            },
            "design: the mockup"
        );
        // The user pans: from now on a resize keeps the centre point and never zooms.
        cx.simulate_keystrokes("h");
        let before = cam(cx);
        resize(cx, 1000., 640.);
        let after = cam(cx);
        assert_eq!(after.zoom, before.zoom);
        let (a, b) = (
            chrome::canvas_rect(1600., 1000.),
            chrome::canvas_rect(1000., 640.),
        );
        let centre = |c: Rect, cam: Camera| {
            (
                (c.x + c.w / 2. - cam.pan.x) / cam.zoom,
                (c.y + c.h / 2. - cam.pan.y) / cam.zoom,
            )
        };
        assert_eq!(centre(a, before), centre(b, after));
    }

    #[gpui::test]
    fn only_the_selected_window_has_the_full_composer(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        assert_eq!(full_windows(&wb, cx), vec![1]);
        // The cursor rests on window 1's last message; j moves into window 2, which takes over.
        cx.simulate_keystrokes("j");
        wb.read_with(cx, |t, _| {
            assert_eq!(t.scene.selected, Some(2));
            assert_eq!(t.scene.validate(), Ok(()));
            assert_eq!(t.scene.crumb[2].text, "restart");
        });
        assert_eq!(full_windows(&wb, cx), vec![2]);
        cx.simulate_keystrokes("k");
        assert_eq!(full_windows(&wb, cx), vec![1]);
    }

    #[gpui::test]
    fn typing_in_the_composer_does_not_trigger_canvas_keys(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        let before = wb.read_with(cx, |t, _| {
            (t.cursor, t.camera, t.scene.minimap, t.hidden.len())
        });
        cx.simulate_keystrokes("enter");
        let input = wb.read_with(cx, |t, _| t.input.clone());
        assert!(
            cx.update(|w, cx| input.read(cx).focus.is_focused(w)),
            "enter focuses the input"
        );
        cx.simulate_input("jk-0mo hl");
        assert_eq!(
            input.read_with(cx, |i, _| i.content.to_string()),
            "jk-0mo hl"
        );
        let after = wb.read_with(cx, |t, _| {
            (t.cursor, t.camera, t.scene.minimap, t.hidden.len())
        });
        assert_eq!(before, after, "no canvas key fired while typing");
        // Enter in the input submits (fixture mode: clears); Esc returns to the canvas keys.
        cx.simulate_keystrokes("enter");
        assert_eq!(input.read_with(cx, |i, _| i.content.to_string()), "");
        cx.simulate_keystrokes("escape j");
        assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(2));
    }

    #[gpui::test]
    fn wheel_over_a_window_scrolls_it_not_the_canvas(cx: &mut TestAppContext) {
        let mut scene = fixtures::load("canvas-1").unwrap();
        // Make window 1 overflow whatever the test text metrics are.
        if let Body::Thread { items, .. } =
            &mut scene.windows.iter_mut().find(|w| w.id == 1).unwrap().body
        {
            for _ in 0..30 {
                items.push(Item::User(vec![Span {
                    text: "more text to scroll".into(),
                    code: false,
                }]));
            }
        }
        let (wb, cx) = open(scene, cx);
        let wheel = |at, dy: f32| gpui::ScrollWheelEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
        };
        let body = wb.read_with(cx, |t, _| {
            t.anchors.borrow()[&super::super::window::Anchor::Body(1)]
        });
        let pan0 = wb.read_with(cx, |t, _| t.camera.pan);
        cx.simulate_event(wheel(body.center(), -60.));
        let off = wb.read_with(cx, |t, cx| t.windows[&1].read(cx).scroll.offset());
        assert!(off.y < px(0.), "window body scrolled: {off:?}");
        assert_eq!(
            wb.read_with(cx, |t, _| t.camera.pan),
            pan0,
            "canvas did not pan"
        );
        // The same wheel over empty canvas (left of the main window) pans instead.
        cx.simulate_event(wheel(point(px(355.), px(700.)), -50.));
        assert_eq!(wb.read_with(cx, |t, _| t.camera.pan.y), pan0.y - 50.);
    }

    #[gpui::test]
    fn zoom_keys(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        cx.simulate_keystrokes("-");
        assert!(wb.read_with(cx, |t, _| t.camera.zoom) < 1.);
        cx.simulate_keystrokes("0");
        assert_eq!(wb.read_with(cx, |t, _| t.camera.zoom), 1.);
        cx.simulate_keystrokes("+");
        assert!(wb.read_with(cx, |t, _| t.camera.zoom) > 1.);
    }

    #[gpui::test]
    fn each_window_keeps_its_own_draft(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        let input = wb.read_with(cx, |t, _| t.input.clone());
        let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.content.to_string());
        // Type in window 1 (A), then select window 2 (B): B starts empty.
        cx.simulate_keystrokes("enter");
        cx.simulate_input("draft for A");
        cx.simulate_keystrokes("escape j");
        assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(2));
        assert_eq!(text(cx), "");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("for B");
        // Back to A: its text is restored; B's is kept for later.
        cx.simulate_keystrokes("escape k");
        assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1));
        assert_eq!(text(cx), "draft for A");
        cx.simulate_keystrokes("j");
        assert_eq!(text(cx), "for B");
    }

    // ------------------------------------------------------------ live mode

    use crate::client::Incoming;
    use crate::state::Model;
    use crate::views::camera::reveal;
    use clerse_protocol::{
        Call, Decision, Event, Node, NodeContent, NodeStatus, PermissionRequest, Project, Role,
        ServerMsg,
    };
    use serde_json::json;

    fn node(id: i64, parent: Option<i64>, role: Role) -> Node {
        Node {
            id,
            project_id: 1,
            parent_id: parent,
            role,
            status: NodeStatus::Done,
            content: NodeContent::default(),
            claude_session_id: None,
            x: 0.0,
            y: 0.0,
            created_at: 0,
        }
    }

    /// A connected model with project 1 open: user 1 → assistant 2.
    fn live_model() -> Model {
        let mut m = Model::new("/w");
        m.on_connected();
        let p = Project {
            id: 1,
            path: "/w".into(),
            name: "w".into(),
            created_at: 0,
        };
        m.on_response(&Call::ProjectList {}, Ok(json!([p])));
        let nodes = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        m
    }

    fn open_live(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
        cx.update(crate::views::bind_keys);
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(live_model(), w, cx));
        cx.run_until_parked();
        (wb, cx)
    }

    fn request(id: &str, project: i64) -> Incoming {
        Incoming::Msg(ServerMsg::Event(Event::ControlRequest(PermissionRequest {
            request_id: id.into(),
            project_id: project,
            node_id: 2,
            tool_name: "Bash".into(),
            input: json!({"command": "ls"}),
            description: None,
            decision_reason: None,
            deadline_ms: 0,
        })))
    }

    fn incoming(wb: &Entity<Workbench>, cx: &mut VisualTestContext, msg: Incoming) {
        wb.update_in(cx, |t, w, cx| t.with_live(w, cx, |l| l.on_incoming(msg)));
        cx.run_until_parked();
    }

    fn sent(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<Call> {
        wb.update(cx, |t, _| std::mem::take(&mut t.live_mut().unwrap().outbox))
    }

    fn responses(calls: &[Call]) -> Vec<(String, Decision)> {
        calls
            .iter()
            .filter_map(|c| match c {
                Call::PermissionRespond {
                    request_id,
                    decision,
                    ..
                } => Some((request_id.clone(), *decision)),
                _ => None,
            })
            .collect()
    }

    #[gpui::test]
    fn enter_focuses_the_composer_and_its_text_reaches_submit(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        sent(&wb, cx);
        cx.simulate_keystrokes("enter");
        let input = wb.read_with(cx, |t, _| t.input.clone());
        assert!(cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode),
            Mode::Insert
        );
        cx.simulate_input("hello");
        cx.simulate_keystrokes("enter");
        assert_eq!(
            sent(&wb, cx),
            vec![Call::TurnSend {
                node_id: 2,
                prompt: "hello".into()
            }]
        );
        assert_eq!(input.read_with(cx, |i, _| i.content.to_string()), "");
        // A refused prompt (busy) comes back into the input.
        let call = Call::TurnSend {
            node_id: 2,
            prompt: "hello".into(),
        };
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                l.model.on_response(
                    &call,
                    Err(clerse_protocol::RpcError {
                        code: "busy".into(),
                        message: "a turn is running".into(),
                    }),
                );
            })
        });
        assert_eq!(input.read_with(cx, |i, _| i.content.to_string()), "hello");
        // Esc: normal mode, the canvas has the keys again.
        cx.simulate_keystrokes("escape");
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode),
            Mode::Normal
        );
        assert!(!cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
    }

    #[gpui::test]
    fn request_keys_are_ignored_while_typing(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_keystrokes("enter");
        incoming(&wb, cx, request("r1", 1));
        std::thread::sleep(std::time::Duration::from_millis(
            crate::state::MODAL_GRACE_MS + 50,
        ));
        cx.simulate_input("y");
        let input = wb.read_with(cx, |t, _| t.input.clone());
        assert_eq!(input.read_with(cx, |i, _| i.content.to_string()), "y");
        assert!(
            responses(&sent(&wb, cx)).is_empty(),
            "y was text, not an answer"
        );
        // Leave the composer: now y answers the card on screen.
        cx.simulate_keystrokes("escape y");
        assert_eq!(
            responses(&sent(&wb, cx)),
            vec![("r1".to_string(), Decision::Allow)]
        );
        // The card leaves with permission_resolved.
        incoming(
            &wb,
            cx,
            Incoming::Msg(ServerMsg::Event(Event::PermissionResolved {
                request_id: "r1".into(),
                allowed: true,
                reason: String::new(),
            })),
        );
        wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            assert!(l.model.permissions.is_empty());
            assert_eq!(l.model.mode, Mode::Normal);
        });
    }

    #[gpui::test]
    fn request_keys_wait_for_the_grace_period(cx: &mut TestAppContext) {
        use std::time::{Duration, Instant};
        let (wb, cx) = open_live(cx);
        sent(&wb, cx);
        // Freeze the guard's clock at 0 (elapsed() of a future instant saturates to 0).
        let set_clock = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, at: Instant| {
            wb.update(cx, |t, _| t.live_mut().unwrap().started = at)
        };
        set_clock(&wb, cx, Instant::now() + Duration::from_secs(3600));
        incoming(&wb, cx, request("r1", 1));
        cx.simulate_keystrokes("y");
        assert!(
            responses(&sent(&wb, cx)).is_empty(),
            "too soon after it appeared"
        );
        // Ten seconds later.
        set_clock(&wb, cx, Instant::now() - Duration::from_secs(10));
        cx.simulate_keystrokes("y");
        assert_eq!(
            responses(&sent(&wb, cx)),
            vec![("r1".to_string(), Decision::Allow)]
        );
    }

    #[gpui::test]
    fn a_request_for_another_project_does_not_take_the_keys(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        sent(&wb, cx);
        incoming(&wb, cx, request("r9", 7));
        std::thread::sleep(std::time::Duration::from_millis(
            crate::state::MODAL_GRACE_MS + 50,
        ));
        cx.simulate_keystrokes("y n a");
        assert!(responses(&sent(&wb, cx)).is_empty());
        wb.read_with(cx, |t, _| {
            assert_eq!(t.live_ref().unwrap().model.mode, Mode::Normal);
            assert_eq!(t.scene.inbox, 1, "it only counts in the inbox badge");
        });
    }

    /// Feeds a recorded daemon session straight into the model (no socket).
    fn play_tape(wb: &Entity<Workbench>, cx: &mut VisualTestContext, name: &str) {
        play_tape_to(wb, cx, name, usize::MAX);
    }

    /// The first `lines` lines of a tape.
    fn play_tape_to(wb: &Entity<Workbench>, cx: &mut VisualTestContext, name: &str, lines: usize) {
        let path = format!("{}/../../fixtures/tapes/{name}", env!("CARGO_MANIFEST_DIR"));
        let mut calls = HashMap::new();
        for line in std::fs::read_to_string(path).unwrap().lines().take(lines) {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            if v["dir"] == "c2d" {
                let r: clerse_protocol::Request = serde_json::from_value(v["msg"].clone()).unwrap();
                calls.insert(r.id, r.call);
                continue;
            }
            let msg: ServerMsg = serde_json::from_value(v["msg"].clone()).unwrap();
            wb.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| match msg {
                    ServerMsg::Event(e) => l.model.apply(e),
                    ServerMsg::Response(r) => {
                        let res = match r.outcome {
                            clerse_protocol::Outcome::Result(v) => Ok(v),
                            clerse_protocol::Outcome::Error(e) => Err(e),
                        };
                        l.model.on_response(&calls[&r.id], res);
                    }
                })
            });
            cx.run_until_parked();
        }
    }

    #[gpui::test]
    fn a_replayed_turn_keeps_the_full_composer_on_its_window(cx: &mut TestAppContext) {
        cx.update(crate::views::bind_keys);
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(Model::new("/w"), w, cx));
        cx.run_until_parked();
        play_tape(&wb, cx, "stream-allow.ndjson");
        assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1));
        assert_eq!(full_windows(&wb, cx), vec![1]);
    }

    #[gpui::test]
    fn the_streaming_window_is_brought_into_view(cx: &mut TestAppContext) {
        cx.update(crate::views::bind_keys);
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(Model::new("/w"), w, cx));
        cx.run_until_parked();
        // Mid-stream: the turn runs in the last of nine branch windows, below the viewport.
        play_tape_to(&wb, cx, "long-stream.ndjson", 200);
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let (w, h) = cx.update(|w, _| size_f(w.viewport_size()));
        let c = chrome::canvas_rect(w, h);
        wb.read_with(cx, |t, _| {
            let sel = t.scene.selected.expect("a selected window");
            let win = t.scene.windows.iter().find(|w| w.id == sel).unwrap();
            assert_eq!(
                win.dot,
                crate::scene::Dot::Running,
                "the streaming window is selected"
            );
            let pan = (t.camera.pan.x, t.camera.pan.y);
            assert_eq!(
                reveal(
                    win.rect,
                    pan,
                    t.camera.zoom,
                    c,
                    t.scene.minimap,
                    t.scene.focus
                ),
                (0., 0.),
                "fully in view: {:?} at {:?}",
                win.rect,
                t.camera.pan
            );
            assert_ne!(t.camera.pan.y, 0., "it had to pan");
        });
    }

    #[gpui::test]
    fn text_typed_before_the_composer_window_appears_is_kept(cx: &mut TestAppContext) {
        // A connected model with no project yet: no window, no composer.
        let mut m = Model::new("/w");
        m.on_connected();
        m.on_response(&Call::ProjectList {}, Ok(json!([])));
        cx.update(crate::views::bind_keys);
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
        cx.run_until_parked();
        assert_eq!(wb.read_with(cx, |t, _| t.composer_win), None);
        // The project opens and the user types before the next frame re-derives the scene.
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let p = Project {
                    id: 1,
                    path: "/w".into(),
                    name: "w".into(),
                    created_at: 0,
                };
                l.model
                    .on_response(&Call::ProjectAdd { path: "/w".into() }, Ok(json!(p)));
                l.model
                    .on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
            });
            t.input.update(cx, |i, _| i.set_text("hello".into()));
        });
        cx.run_until_parked();
        wb.read_with(cx, |t, cx| {
            assert_eq!(t.composer_win, Some(crate::derive::EMPTY_WIN));
            assert_eq!(t.input.read(cx).content.to_string(), "hello");
        });
    }

    #[gpui::test]
    fn fifty_deltas_between_frames_cost_one_derive(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        let before = wb.read_with(cx, |t, _| t.live_ref().unwrap().derives);
        // 50 deltas arrive between two frames (one update, no frame in between).
        wb.update_in(cx, |t, w, cx| {
            for i in 0..50 {
                let msg = Incoming::Msg(ServerMsg::Event(Event::AssistantDelta {
                    node_id: 2,
                    text: format!("w{i} "),
                }));
                t.with_live(w, cx, |l| l.on_incoming(msg));
            }
        });
        cx.run_until_parked();
        let full: String = (0..50).map(|i| format!("w{i} ")).collect();
        wb.read_with(cx, |t, _| {
            assert_eq!(
                t.live_ref().unwrap().derives,
                before + 1,
                "one derive for the frame"
            );
            let shown = format!("{:?}", t.scene.windows);
            assert!(
                shown.contains(full.trim_end()),
                "the streamed text is complete"
            );
        });
    }

    fn view_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> View {
        wb.read_with(cx, |t, _| t.view())
    }

    #[gpui::test]
    fn reader_round_trip_keeps_selection_draft_and_camera(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        let input = wb.read_with(cx, |t, _| t.input.clone());
        let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.content.to_string());
        cx.simulate_keystrokes("enter");
        cx.simulate_input("draft rc");
        assert_eq!(view_of(&wb, cx), View::Canvas, "r and c were text");
        cx.simulate_keystrokes("escape h");
        let before = wb.read_with(cx, |t, _| (t.camera, t.live_ref().unwrap().model.selected));
        cx.simulate_keystrokes("r");
        assert_eq!(view_of(&wb, cx), View::Reader);
        assert!(wb.read_with(cx, |t, _| t.reader.is_some()));
        // Canvas keys do not move the hidden canvas; the draft is in the Reader's composer.
        cx.simulate_keystrokes("h h -");
        assert_eq!(text(cx), "draft rc");
        let shown = wb.read_with(cx, |t, cx| {
            let r = t.reader.as_ref().unwrap().read(cx);
            (r.scene.thread.items.len(), r.cursor)
        });
        // Node 1's prompt is empty in this model, so only the reply shows; the cursor is on it.
        assert_eq!(shown, (1, Some(0)));
        cx.simulate_keystrokes("c");
        assert_eq!(view_of(&wb, cx), View::Canvas);
        let after = wb.read_with(cx, |t, _| (t.camera, t.live_ref().unwrap().model.selected));
        assert_eq!(before, after);
        assert_eq!(text(cx), "draft rc");
        // tab: the menu, and back.
        cx.simulate_keystrokes("tab");
        assert_eq!(view_of(&wb, cx), View::Menu);
        cx.simulate_keystrokes("tab");
        assert_eq!(view_of(&wb, cx), View::Canvas);
    }

    #[gpui::test]
    fn the_reader_sends_and_answers_like_the_canvas(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        sent(&wb, cx);
        cx.simulate_keystrokes("r enter");
        cx.simulate_input("hello");
        cx.simulate_keystrokes("enter");
        assert_eq!(
            sent(&wb, cx),
            vec![Call::TurnSend {
                node_id: 2,
                prompt: "hello".into()
            }]
        );
        incoming(&wb, cx, request("r1", 1));
        std::thread::sleep(std::time::Duration::from_millis(
            crate::state::MODAL_GRACE_MS + 50,
        ));
        let card = wb.read_with(cx, |t, cx| {
            let r = t.reader.as_ref().unwrap().read(cx);
            r.scene
                .thread
                .items
                .iter()
                .any(|i| matches!(i.item, Item::Permission(_)))
        });
        assert!(card, "the card is in the Reader's thread");
        cx.simulate_keystrokes("y");
        assert_eq!(
            responses(&sent(&wb, cx)),
            vec![("r1".to_string(), Decision::Allow)]
        );
    }

    #[gpui::test]
    fn fifty_deltas_cost_one_reader_derive(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_keystrokes("r");
        let before = wb.read_with(cx, |t, _| t.live_ref().unwrap().derives);
        wb.update_in(cx, |t, w, cx| {
            for i in 0..50 {
                let msg = Incoming::Msg(ServerMsg::Event(Event::AssistantDelta {
                    node_id: 2,
                    text: format!("w{i} "),
                }));
                t.with_live(w, cx, |l| l.on_incoming(msg));
            }
        });
        cx.run_until_parked();
        wb.read_with(cx, |t, cx| {
            assert_eq!(t.live_ref().unwrap().derives, before + 1);
            let r = t.reader.as_ref().unwrap().read(cx);
            assert!(format!("{:?}", r.scene.thread.items[0]).contains("w49"));
        });
    }

    #[gpui::test]
    fn a_dropped_esc_leaves_the_focus_in_the_composer(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_keystrokes("enter");
        // Freeze the guard's clock inside the grace period.
        wb.update(cx, |t, _| {
            t.live_mut().unwrap().started =
                std::time::Instant::now() + std::time::Duration::from_secs(3600)
        });
        incoming(&wb, cx, request("r1", 1));
        cx.simulate_keystrokes("escape");
        let input = wb.read_with(cx, |t, _| t.input.clone());
        assert!(cx.update(|w, cx| input.read(cx).focus.is_focused(w)));
    }

    #[gpui::test]
    fn the_reader_falls_back_to_a_working_canvas(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_keystrokes("p r");
        cx.run_until_parked();
        wb.read_with(cx, |t, _| {
            assert_eq!(t.view(), View::Canvas, "parked: nothing to read");
            assert!(
                t.live_ref()
                    .unwrap()
                    .model
                    .status
                    .contains("nothing to read")
            );
        });
        let pan = wb.read_with(cx, |t, _| t.camera.pan);
        cx.simulate_keystrokes("h");
        assert_ne!(
            wb.read_with(cx, |t, _| t.camera.pan),
            pan,
            "canvas keys work"
        );
    }

    #[gpui::test]
    fn a_fork_draft_typed_in_the_reader_stays_with_its_thread(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_keystrokes("r f");
        let mut draft = node(3, Some(2), Role::User);
        draft.status = NodeStatus::Draft;
        let call = Call::BranchCreate {
            project_id: 1,
            parent_id: Some(2),
        };
        wb.update_in(cx, |t, w, cx| {
            t.with_live(w, cx, |l| {
                let next = l.model.on_response(&call, Ok(json!(draft)));
                l.send_all(next);
            })
        });
        cx.run_until_parked();
        cx.simulate_input("fork draft");
        cx.simulate_keystrokes("escape k");
        let input = wb.read_with(cx, |t, _| t.input.clone());
        let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.content.to_string());
        assert_eq!(text(cx), "", "thread 1 has no draft");
        cx.simulate_keystrokes("j");
        assert_eq!(text(cx), "fork draft");
    }

    #[gpui::test]
    fn palette_view_commands_act_on_the_canvas(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        let state = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| (t.live_ref().unwrap().ui.minimap, t.camera.zoom))
        };
        let (minimap, zoom) = state(&wb, cx);
        cx.simulate_keystrokes("tab ctrl-k m i n i m a p enter");
        assert_eq!(view_of(&wb, cx), View::Canvas);
        assert_eq!(state(&wb, cx).0, !minimap, "the minimap toggled");
        cx.simulate_keystrokes("tab ctrl-k z o o m space i n enter");
        assert!(state(&wb, cx).1 > zoom, "the camera zoomed in");
    }

    #[gpui::test]
    fn a_held_decision_key_in_the_inbox_answers_nothing(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        incoming(&wb, cx, request("r1", 1));
        wb.update(cx, |t, _| {
            let m = &mut t.live_mut().unwrap().model;
            // (tab itself would wait out the card's grace period.)
            m.view = View::Menu;
            m.menu.screen = crate::menu_live::MenuScreen::Inbox;
            m.menu.request = Some("r1".into());
        });
        sent(&wb, cx);
        wb.update_in(cx, |t, w, cx| t.model_key("y", true, w, cx));
        assert!(responses(&sent(&wb, cx)).is_empty(), "held: dropped");
        wb.update_in(cx, |t, w, cx| t.model_key("y", false, w, cx));
        assert_eq!(responses(&sent(&wb, cx)), [("r1".into(), Decision::Allow)]);
    }
}
