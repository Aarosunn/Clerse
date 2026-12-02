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
    components::{self as ui, BarAction, ComposerHit},
    mark::{self, mark},
    motion,
    tokens::{CANVAS, TEXT_HINT, TYPE_LABEL, color, u},
};
use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Focusable, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render,
    ScrollWheelEvent, Task, Window, div, point, prelude::*, px,
};

use super::camera::{Glide, Target, ZOOM_HOME, home_pan, home_size, reveal_pair, zoom_snap};
use super::canvas::{Camera, GRID_PHASE, LastOffsets, RouteCache, World, canvas, size_f};
use super::chrome;
use super::fit;
use super::input::{HistoryStep, Submitted, TextInput};
use super::live::{self, Live, Splash, SplashPhase, unix_ms};
use super::reader::ReaderView;
use super::stream::Stream;
use super::window::{Anchor, Anchors, EventHandler, ThreadWindow, WinEvent};
use super::*;
use crate::derive::{EMPTY_WIN, derive};
use crate::rename::Rename;
use crate::scene::{Body, Composer, Item, Rect, Scene, WinId, WinKind};
use crate::select::{drawn_rects, message_order, select_window, window_views};
use crate::state::{Mode, Model, View};
use crate::ui_state::{AttachRow, Controls, Menu, UiAction, popover_key};

/// Screen px a tab chip must travel before its release counts as a drag (else it is a click).
const TAB_DRAG_SLOP: f32 = 6.;

/// Camera glides run unless motion is off (`CLERSE_NO_MOTION=1`); unit tests check where the
/// camera goes, not how (the easing has its own test in `camera`).
fn glide_ms(ms: u64) -> f64 {
    if cfg!(test) || motion::disabled() {
        0.
    } else {
        ms as f64
    }
}

/// The dot stream (the canvas's cursor effect) plays unless motion is off (`CLERSE_NO_MOTION=1`:
/// shots stay still) or it is switched off with `CLERSE_CURSOR=off`. Read once.
fn stream_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        !motion::disabled() && !std::env::var("CLERSE_CURSOR").is_ok_and(|v| v == "off")
    })
}

/// Where the scene comes from.
pub enum Source {
    /// Mockup data. `saved` keeps each window's full-composer values while another window has
    /// the composer, so selection never moves one thread's mode or model to another.
    Fixture { saved: HashMap<WinId, Composer> },
    /// The daemon, through the model.
    Live(Box<Live>),
}

/// The rail Add drawer's rows. Note waits for a note editor (docs/HUMAN.md).
const ADD_ROWS: [ui::DrawerRow; 5] = [
    ui::DrawerRow::new("Chat", Icon::MessageSquare, false),
    ui::DrawerRow::new("Note", Icon::Note, true),
    ui::DrawerRow::new("Image", Icon::Image, false),
    ui::DrawerRow::new("File", Icon::File, false),
    ui::DrawerRow::new("Progress", Icon::Check, false),
];

/// An open rename field: the rules (`Rename`), the text input, and the blur watch that saves it.
struct RenameField {
    r: Rename,
    key: crate::derive::TitleKey,
    input: Entity<TextInput>,
    _subs: [gpui::Subscription; 2],
}

pub struct Workbench {
    pub scene: Scene,
    focus: FocusHandle,
    pub camera: Camera,
    pub windows: HashMap<WinId, Entity<ThreadWindow>>,
    /// The composer's text input (one live input; it is drawn in the full composer's window).
    pub input: Entity<TextInput>,
    /// The rail's Add drawer is open (rail `+`).
    add_open: bool,
    /// The rename field of a branch or Viewer tab, while one is open.
    renaming: Option<RenameField>,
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
    /// Prompts sent in this session, oldest first, per chat (V010-SPEC 2: a chat and its
    /// branches share one list; key: `history_key`). View state only: not persisted.
    history: HashMap<WinId, Vec<String>>,
    /// Messages sent while their window's turn runs: held until it ends (see `queue`).
    queue: super::queue::Queue,
    /// While Up / Down steps through `history`: the entry shown, and the draft that was in the
    /// input when the stepping began (Down past the newest entry brings it back).
    recall: Option<(usize, String)>,
    /// Attachment windows closed with `o` (fixture mode).
    pub hidden: HashSet<WinId>,
    /// Message cursor (window, item).
    pub cursor: Option<(WinId, usize)>,
    /// The marker shows after the first j/k, so a resting fixture matches its mockup.
    cursor_shown: bool,
    drag: Option<Point<Pixels>>,
    /// A Viewer grabbed by its tab: its id and the last pointer position.
    win_drag: Option<(WinId, Point<Pixels>)>,
    /// The camera waiting to be saved to the workspace's layout (`canvas_save`).
    cam_pending: Option<(f32, f32, f32)>,
    /// The crumb's chat switcher is open, its cursor on this row (`canvas_chats`).
    switcher: Option<usize>,
    /// When it opened (`now_ms`): a dismiss right after is the second click of a double click.
    switcher_at: f64,
    /// A Viewer's tab chip (attachment id) grabbed at this screen point: released elsewhere, it
    /// moves or tears off (`drop_tab`).
    tab_drag: Option<(WinId, Point<Pixels>)>,
    /// A torn-off tab waits for its new View: (newest View id before it, drop point in canvas px).
    torn_off: Option<(clerse_protocol::ViewId, f32, f32)>,
    /// The View window whose chain the pointer is on (its link preview is drawn).
    link_hover: Option<WinId>,
    /// Last pointer position of a middle-button pan (it starts anywhere, also over a window).
    mid_drag: Option<Point<Pixels>>,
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
    /// UI-only control state (composer popovers, per-thread model label).
    pub controls: Controls,
    /// The input had the focus when the open popover opened: it gets it back on close.
    refocus_input: bool,
    /// A drag that started on the minimap pans the canvas to follow it.
    map_drag: bool,
    /// The camera move the app is making by itself (`camera::Glide`), if any.
    glide: Option<Glide>,
    /// The cursor's dot stream on the canvas grid (`stream`); empty and idle at rest.
    stream: Stream,
    clock: std::time::Instant,
    /// Tests pin the workbench clock here (ms), so a slow run cannot look like time passing.
    #[cfg(test)]
    frozen_ms: Option<f64>,
    /// The launch splash over the canvas (live mode, once per launch; `--fixture splash`).
    splash: Option<Splash>,
    _tasks: Vec<Task<()>>,
    /// run7 G3: the btw panel and history window (`btw`), the hover radials (`radial`).
    btw: btw::Btw,
    radial: radial::Radial,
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
        let mut model = Model::new(&cwd);
        // Launch → Home → a project: the splash plays over the menu's Home.
        model.start_in_menu();
        model.load_prefs(crate::prefs::path());
        let mut this = Self::with_model(model, window, cx);
        this._tasks = vec![
            live::run_connection(window, cx),
            live::run_ticker(window, cx),
        ];
        this.splash = Some(Splash::new());
        this
    }

    /// Show the launch splash (the `splash` dev fixture; live mode starts with it).
    pub fn show_splash(&mut self) {
        self.splash = Some(Splash::new());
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
        let input = cx.new(|cx| TextInput::new("", window, cx));
        let path_input = cx.new(|cx| TextInput::new("", window, cx));
        cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
            t.on_submit(e.0.clone(), w, cx)
        })
        .detach();
        cx.subscribe_in(&input, window, |t, _, e: &HistoryStep, _, cx| {
            t.recall(e.0, cx)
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
            renaming: None,
            path_input,
            anchors: Rc::default(),
            last: Rc::new(RefCell::new(HashMap::new())),
            routes: Rc::default(),
            drafts: HashMap::new(),
            queue: Default::default(),
            composer_win: None,
            history: HashMap::new(),
            recall: None,
            hidden: HashSet::new(),
            cursor: None,
            cursor_shown: false,
            drag: None,
            win_drag: None,
            cam_pending: None,
            switcher: None,
            switcher_at: 0.,
            tab_drag: None,
            torn_off: None,
            link_hover: None,
            mid_drag: None,
            last_canvas: None,
            camera_auto: false,
            reader: None,
            menu_view: None,
            source,
            controls: Controls::default(),
            add_open: false,
            refocus_input: false,
            map_drag: false,
            glide: None,
            stream: Stream::default(),
            clock: std::time::Instant::now(),
            #[cfg(test)]
            frozen_ms: None,
            splash: None,
            _tasks: vec![],
            btw: Default::default(),
            radial: Default::default(),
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
            self.pump_queue(cx);
            self.after_model(window, cx);
        }
    }

    /// The streaming reply of window `win`: its turn is running (live only).
    fn running_reply(&self, win: WinId) -> Option<clerse_protocol::NodeId> {
        let l = self.live_ref()?;
        (l.model.nodes.iter())
            .filter(|n| n.status == clerse_protocol::NodeStatus::Streaming)
            .filter(|n| l.win_of_node.get(&n.id) == Some(&win))
            .map(|n| n.id)
            .max()
    }

    /// Held messages whose turn ended: a normal finish sends them to that reply (the window's
    /// tail) through the model; a stop or failure, or a chat closed meanwhile, puts them back in
    /// the text box, never sent.
    fn pump_queue(&mut self, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let nodes = &l.model.nodes;
        let ended = self
            .queue
            .ended(|id| nodes.iter().find(|n| n.id == id).map(|n| n.status));
        let mut back = vec![];
        for (win, node, text, done) in ended {
            // A chat closed meanwhile gets no turn nobody sees: the text waits in its box.
            if done && !l.model.is_off_canvas(node) {
                l.model.turn_options = self.controls.options(win);
                let calls = l.model.submit_to(node, &text);
                l.send_all(calls);
            } else {
                back.push((win, text));
            }
        }
        for (win, text) in back {
            self.return_to_box(win, text, cx);
        }
    }

    /// The tray's edit (held text back into the box) or x (dropped).
    fn queue_back(&mut self, win: WinId, edit: bool, cx: &mut Context<Self>) {
        if let Some(text) = self.queue.take(win)
            && edit
        {
            self.return_to_box(win, text, cx);
        }
        self.redraw_queue(cx);
    }

    /// The tray shows from the queue: have the next frame derive and sync it.
    fn redraw_queue(&mut self, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            l.dirty = true;
        }
        cx.notify();
    }

    /// Put `text` in front of whatever is typed for window `win`.
    fn return_to_box(&mut self, win: WinId, text: String, cx: &mut Context<Self>) {
        // The input is one line: paragraphs join with a space (ponytail: no multi-line box yet).
        let text = text.replace("\n\n", " ");
        let join = |typed: &str| match typed.is_empty() {
            true => text.clone(),
            false => format!("{text} {typed}"),
        };
        if self.composer_win == Some(win) {
            let typed = self.input.read(cx).content.to_string();
            let all = join(&typed);
            self.input.update(cx, |i, cx| {
                i.set_text(all);
                cx.notify();
            });
        } else {
            let all = join(self.drafts.get(&win).map_or("", String::as_str));
            self.drafts.insert(win, all);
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
        // inbox would answer one request after another, a held `d` trash row after row: dropped.
        let blocked = if menu {
            held && matches!(key, "y" | "a" | "n" | "N" | "d")
        } else {
            l.model.mode == Mode::Modal && (held || l.guard.blocks(l.now_ms()))
        };
        if blocked {
            return false;
        }
        // The Views panel is open: g tiles the chat's open Views, Esc closes the panel.
        let panel = !menu && l.model.mode == Mode::Normal && l.model.collection_open;
        if panel && key == "g" {
            self.tile(cx);
            return true;
        }
        if panel && key == "escape" {
            l.model.collection_open = false;
            l.dirty = true;
            cx.notify();
            return true;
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

    /// A click in the menu: what `model_key` does for a menu key, with a `Click` instead of a
    /// key name. Decision keys have no `Click`, so there is nothing to block here.
    fn menu_click(
        &mut self,
        click: crate::menu_live::Click,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(l) = self.live_mut() else {
            return;
        };
        if l.model.view != View::Menu {
            return;
        }
        let calls = l.model.menu_click(click);
        l.send_all(calls);
        l.sync_guard();
        let replay = std::mem::take(&mut l.model.replay);
        self.after_model(window, cx);
        for k in replay {
            self.view_key(k, window, cx);
        }
        cx.notify();
    }

    /// The canvas keys bound to view actions (`views::bind_keys`), by key name.
    fn view_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        match key {
            "m" => self.toggle(Toggle::Minimap, cx),
            "z" => self.toggle(Toggle::Focus, cx),
            "p" => self.toggle(Toggle::Park(None), cx),
            "o" => self.toggle_attachment(cx),
            "+" => self.zoom_step(1., window, cx),
            "-" => self.zoom_step(-1., window, cx),
            "0" => self.zoom_step(0., window, cx),
            // The Hub's "New workspace" (button, palette): the folder picker.
            "ctrl-o" => self.pick_project(window, cx),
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
        // An open popover keeps the keys (Enter there must not send the composer's text).
        let popover = self.controls.open.is_some() || self.renaming.is_some();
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
            _ if popover => {}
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

    /// Enter in the composer. A prompt the model sent on joins the history (a refused one comes
    /// back into the input instead); the same prompt twice in a row is kept once.
    fn on_submit(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        // A turn is running in this window: hold the message instead of sending (an edit-and-resend
        // is not a continuation of the running turn: it goes to the daemon, which says `busy`).
        // A description (`E`) or a side question (`b`) is not a prompt at all: never held, never
        // sent as a turn later (review-6 #3).
        let resending = self.live_ref().is_some_and(|l| {
            l.model.resend.is_some() || l.model.desc_armed.is_some() || l.model.btw_armed
        });
        if !resending
            && let Some(win) = self.composer_win
            && let Some(node) = self.running_reply(win)
        {
            if !text.trim().is_empty() {
                self.queue.hold(win, node, &text);
            }
            self.recall = None;
            self.redraw_queue(cx);
            return;
        }
        let mut sent = false;
        let options = self
            .composer_win
            .map(|w| self.controls.options(w))
            .unwrap_or_default();
        self.with_live(window, cx, |l| {
            l.model.turn_options = options;
            let calls = l.model.submit(&text);
            sent = !calls.is_empty();
            l.send_all(calls);
        });
        self.recall = None;
        let text = text.trim();
        let history = self.history.entry(self.history_key()).or_default();
        if sent && history.last().map(String::as_str) != Some(text) {
            history.push(text.into());
        }
    }

    /// Up (`step` < 0) / Down in the composer: show the older / newer sent prompt. Up stops on
    /// the oldest; Down past the newest puts back the draft that was being typed.
    fn recall(&mut self, step: i32, cx: &mut Context<Self>) {
        // Up with messages held: take them back into the box to edit.
        if step < 0
            && self.recall.is_none()
            && let Some(win) = self.composer_win
            && let Some(text) = self.queue.take(win)
        {
            self.return_to_box(win, text, cx);
            self.redraw_queue(cx);
            return;
        }
        // `at == history.len()` stands for the draft.
        let history = self
            .history
            .get(&self.history_key())
            .cloned()
            .unwrap_or_default();
        let (at, draft) = match self.recall.take() {
            Some(r) => r,
            None if step < 0 && !history.is_empty() => {
                (history.len(), self.input.read(cx).content.to_string())
            }
            None => return,
        };
        let at = if step < 0 {
            at.saturating_sub(1)
        } else {
            at + 1
        };
        let text = match history.get(at) {
            Some(t) => {
                self.recall = Some((at, draft));
                t.clone()
            }
            None => draft,
        };
        self.input.update(cx, |i, cx| {
            i.set_text(text);
            cx.notify();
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
        l.ui.fork_heads = l.model.window_heads();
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
        l.request_of_item.clear(); // canvas cards only: the Reader's card is keys-only
        let offline = !l.model.connected;
        let this = cx.entity().downgrade();
        let reader = self
            .reader
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    let mut r = ReaderView::live(lr.scene.clone(), input, cx);
                    r.on_event = Some(std::rc::Rc::new(move |e, w, cx| {
                        this.update(cx, |t, cx| match e {
                            super::reader::ReaderEvent::Rail(a) => t.rail(a, w, cx),
                            super::reader::ReaderEvent::Composer(h) => t.composer_hit(h, w, cx),
                            super::reader::ReaderEvent::Ui(a) => {
                                if let UiAction::Toggle(Menu::Context, win, _) = a {
                                    t.fetch_context(win);
                                }
                                t.ui_action(a, w, cx)
                            }
                            super::reader::ReaderEvent::Copy(win, i) => t.copy_message(win, i, cx),
                            super::reader::ReaderEvent::Edit(win, i) => {
                                t.edit_message(win, i, w, cx)
                            }
                            super::reader::ReaderEvent::Tool(win, i, c) => {
                                t.tool_click(win, i, c, cx)
                            }
                            e => t.reader_event(e, w, cx),
                        })
                        .ok();
                    }));
                    r
                })
            })
            .clone();
        let controls = self.controls.clone();
        let turn_times = l.turn_times(lr.win);
        let node = |i: usize| l.node_of_item.get(&(lr.win, i)).copied();
        let target = match (lr.card.and_then(node), lr.cursor.and_then(node)) {
            (Some(n), _) => Some((n as u64, true)),
            (None, c) => c.map(|n| (n as u64, false)),
        };
        let queue = self.queue.paragraphs(lr.win).to_vec();
        reader.update(cx, |r, cx| {
            r.target = target;
            r.set_live(lr.scene, lr.win, lr.cursor, lr.card, offline);
            r.controls = controls;
            r.turn_times = turn_times;
            r.queue = queue;
            cx.notify();
        });
        // The composer follows the selected thread here too; drafts stay per thread.
        self.move_draft(Some(lr.win), cx);
        true
    }

    /// Rail buttons: the keys they stand for (same rules: never while typing). Canvas / Reader
    /// are `c` / `r`, New opens the Add drawer, Search is the palette (`tab` then ctrl-k), Inbox and Settings
    /// open the menu (`tab`) on that screen / sheet, as the palette's commands do.
    fn rail(&mut self, a: ui::RailAction, window: &mut Window, cx: &mut Context<Self>) {
        use crate::menu_live::{Layer, MenuScreen};
        use ui::RailAction as R;
        let keys: &[&str] = match a {
            R::Canvas => &["c"],
            R::Reader => &["r"],
            // `+` opens the Add drawer (ctrl-n and the menu's "Add a workspace" still add one).
            R::New => {
                if self.on_canvas() {
                    self.add_open = !self.add_open;
                    if self.add_open {
                        // The rail click already blurred the composer: leave Insert with it.
                        self.focus_canvas(window, cx);
                    }
                    cx.notify();
                }
                return;
            }
            R::Search => &["tab", "ctrl-k"],
            R::Inbox | R::Settings => &["tab"],
            // The logo is the crumb's workspace name: one path to the menu home.
            R::Home => return self.crumb_home(window, cx),
            R::Daemon => return,
        };
        // A click must not switch views (and move the composer) under the user's cursor.
        if self.input.read(cx).focus.is_focused(window) {
            return;
        }
        for k in keys {
            if !self.model_key(k, false, window, cx) {
                return;
            }
        }
        if let Some(l) = self.live_mut()
            && l.model.view == View::Menu
        {
            match a {
                R::Inbox => {
                    l.model.menu.screen = MenuScreen::Inbox;
                    l.model.menu.row = 0;
                    let live = l.model.menu_live(0);
                    crate::menu_live::pin(&mut l.model.menu, &live);
                }
                R::Settings => l.model.menu.layer = Layer::Settings,
                // The palette over the surface it was opened from, not over the Hub.
                R::Search => l.model.menu.palette_only = true,
                _ => {}
            }
            cx.notify();
        }
    }

    /// A row of the Add drawer: Chat starts a new root chat, Progress shows the chat's progress
    /// tab, Image / File pick a file into a new View at the selected message.
    fn add_pick(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ADD_ROWS.get(row).is_none_or(|r| r.disabled) {
            return;
        }
        self.add_open = false;
        match ADD_ROWS[row].label {
            "Progress" => return self.add_progress(cx),
            "Image" | "File" => return self.add_file_view(window, cx),
            _ => {}
        }
        self.with_live(window, cx, |l| {
            let calls = l.model.new_root_chat();
            l.send_all(calls);
        });
        cx.notify();
    }

    /// The Add drawer's Image / File: the system file picker, then a View holding the file.
    fn add_file_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let paths = match rx.await {
                Ok(Ok(Some(paths))) => paths,
                // No picker (no desktop portal): say why nothing opens.
                Ok(Err(e)) => {
                    let msg = format!("no file picker: {e}");
                    this.update_in(cx, |t, w, cx| {
                        t.with_live(w, cx, |l| l.model.set_error(msg))
                    })
                    .ok();
                    return;
                }
                _ => return, // cancelled: nothing to make
            };
            this.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| {
                    let node = l.model.live_selected();
                    for p in &paths {
                        match crate::viewer::user_file_view(&l.model, node, p) {
                            Ok(calls) => l.send_all(calls),
                            Err(e) => l.model.set_error(e),
                        }
                    }
                });
            })
            .ok();
        })
        .detach();
    }

    /// Crumb workspace name: the menu's home (`tab`).
    fn crumb_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).focus.is_focused(window) || !self.model_key("tab", false, window, cx)
        {
            return;
        }
        if let Some(l) = self.live_mut()
            && l.model.view == View::Menu
        {
            l.model.menu.screen = crate::menu_live::MenuScreen::Home;
            l.model.menu.row = 0;
            cx.notify();
        }
    }

    fn refresh_canvas(&mut self, cx: &mut Context<Self>) {
        self.place_torn_off();
        self.return_refused_ask(cx);
        let Source::Live(l) = &mut self.source else {
            return;
        };
        if !l.dirty {
            return;
        }
        l.dirty = false;
        let t = std::time::Instant::now();
        // Fork heads live in the Model (persisted per project); UiState gets a copy per derive.
        l.ui.fork_heads = l.model.window_heads();
        let d = derive(&l.model, &l.ui, unix_ms());
        l.derives += 1;
        l.derive_ms = Some(t.elapsed().as_secs_f64() * 1e3);
        let mut scene = d.scene;
        scene.inbox = l.model.permissions.len() as u32;
        // "Moved" is a different message, not a different item index: folding tool lines
        // shifts the indices under a cursor that has not moved.
        let at = |m: &HashMap<(WinId, usize), NodeId>, c: Option<(WinId, usize)>| {
            c.map(|c| (c.0, m.get(&c).copied()))
        };
        let was = at(&l.node_of_item, self.cursor);
        l.node_of_item = d.node_of_item;
        l.win_of_node = d.win_of_node;
        l.request_of_item = d.request_of_item;
        l.title_key = d.title_key;
        let moved = at(&l.node_of_item, d.cursor) != was;
        self.cursor = d.cursor;
        self.cursor_shown = true;
        self.scene = scene;
        // The btw panel goes with its window (a closed chat, a deleted branch).
        if (self.btw.panel.as_ref())
            .is_some_and(|p| !self.scene.windows.iter().any(|w| w.id == p.win))
        {
            self.btw.panel = None;
        }
        self.add_link_preview();
        self.sync(cx);
        if moved && let Some((w, i)) = self.cursor {
            self.scroll_to(w, i, cx);
        }
    }

    /// Live: keep the selected window in view and centre a fresh project (`camera::Follow`).
    fn follow(&mut self, c: Rect) {
        self.home_win(c);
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
        // Follow acts on where the camera is going, not where a glide has got to.
        let cam = self.glide.map_or(self.camera, |g| Camera {
            pan: point(g.to.0.0, g.to.0.1),
            zoom: g.to.1,
        });
        let (minimap, focus) = (self.scene.minimap, self.scene.focus);
        let stepped = l
            .follow
            .step(t, (cam.pan.x, cam.pan.y), cam.zoom, c, minimap, focus);
        // Fitted on opening: resizes keep fitting until the camera moves for another reason.
        let fitted = stepped.is_some() && l.follow.fitted;
        let ((mut pan, zoom), mut moved) = (
            stepped.unwrap_or(((cam.pan.x, cam.pan.y), cam.zoom)),
            stepped.is_some(),
        );
        if let Some((a, b, alone)) = self.pair_to_show(sel, r) {
            let (dx, dy) = reveal_pair(a, b, alone, pan, zoom, c, minimap, focus);
            pan = (pan.0 + dx, pan.1 + dy);
            moved |= (dx, dy) != (0., 0.);
        }
        if moved {
            self.camera_auto = fitted;
            let ms = if fitted {
                motion::SLOW_MS
            } else {
                motion::BASE_MS
            };
            self.glide_to(pan, zoom, ms);
        }
    }

    /// Two windows the camera shows together once (placement unchanged): a branch this client
    /// just made with the window it forks from, or a View it just asked for with the selected
    /// window `sel` at `r`. (a, b, the one shown alone when both do not fit.)
    fn pair_to_show(&mut self, sel: WinId, r: Rect) -> Option<(Rect, Rect, Rect)> {
        let Source::Live(l) = &mut self.source else {
            return None;
        };
        let rect = |id: WinId| {
            self.scene
                .windows
                .iter()
                .find(|w| w.id == id)
                .map(|w| w.rect)
        };
        if let Some(b) = l.model.new_branch.take() {
            let parent = (l.model.selected == Some(b))
                .then(|| l.model.index_of(b))
                .flatten()
                .and_then(|i| l.model.nodes[i].parent_id)
                .and_then(|p| l.win_of_node.get(&p).copied())
                .filter(|&w| w != sel)
                .and_then(rect);
            if let Some(p) = parent {
                return Some((p, r, r));
            }
        }
        let newest = l.view_wanted?;
        let v = l.model.views.iter().map(|v| v.id).find(|&v| v > newest)?;
        l.view_wanted = None;
        let vr = rect(crate::viewer::view_win(v))?;
        Some((r, vr, vr))
    }

    /// The empty project's home chat, sized to the canvas (`camera::home_size`); its "Main
    /// thread" section grows with it. None when the selection is anything else. Idempotent.
    fn home_win(&mut self, c: Rect) -> Option<Rect> {
        if self.scene.selected != Some(EMPTY_WIN) {
            return None;
        }
        let w = self.scene.windows.iter_mut().find(|w| w.id == EMPTY_WIN)?;
        let (hw, hh) = home_size(c);
        let (dw, dh) = (hw - w.rect.w, hh - w.rect.h);
        w.rect.w = hw;
        w.rect.h = hh;
        let r = w.rect;
        if let Some(s) = self
            .scene
            .sections
            .iter_mut()
            .find(|s| s.id == crate::layout::MAIN)
        {
            s.rect.w += dw;
            s.rect.h += dh;
        }
        Some(r)
    }

    // ---------------------------------------------------------------- camera motion

    fn now_ms(&self) -> f64 {
        #[cfg(test)]
        if let Some(ms) = self.frozen_ms {
            return ms;
        }
        self.clock.elapsed().as_secs_f64() * 1e3
    }

    /// Where the camera is going (a running glide's end), else where it is.
    fn target_camera(&self) -> Camera {
        self.glide.map_or(self.camera, |g| Camera {
            pan: point(g.to.0.0, g.to.0.1),
            zoom: g.to.1,
        })
    }

    /// Move the camera by itself to (pan, zoom), eased over `ms` (at once with motion off).
    fn glide_to(&mut self, pan: (f32, f32), zoom: f32, ms: u64) {
        let shown = ((self.camera.pan.x, self.camera.pan.y), self.camera.zoom);
        let now = self.now_ms();
        let g = Glide::retarget(self.glide.as_ref(), shown, (pan, zoom), now, glide_ms(ms));
        if g.done(now) {
            self.glide = None;
            self.camera = Camera {
                pan: point(pan.0, pan.1),
                zoom,
            };
        } else {
            self.glide = Some(g);
        }
    }

    /// This frame's step of a running glide; scroll offsets (px) follow the zoom.
    fn step_glide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = self.glide else { return };
        let now = self.now_ms();
        let (pan, zoom) = g.at(now);
        self.rescale_scrolls(zoom / self.camera.zoom, cx);
        self.camera = Camera {
            pan: point(pan.0, pan.1),
            zoom,
        };
        if g.done(now) {
            self.glide = None;
        } else {
            window.request_animation_frame();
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
        // A status pinned to a node (its turn) shows only in that node's window.
        let (status, status_win) = match &self.source {
            Source::Live(l) => (
                Some((l.model.status.clone(), l.model.status_is_error())),
                l.model
                    .status_scope()
                    .map(|n| l.win_of_node.get(&n).copied()),
            ),
            Source::Fixture { .. } => (None, None),
        };
        let shown = self.cursor_shown;
        if let Source::Live(l) = &self.source {
            self.controls.chips = l.model.attachments.iter().map(|a| a.name.clone()).collect();
        }
        let this = cx.entity().downgrade();
        let on_event: EventHandler = Rc::new(move |ev, w, cx| {
            this.update(cx, |t, cx| t.win_event(ev, w, cx)).ok();
        });
        for v in window_views(&self.scene, &self.hidden) {
            let id = v.win.id;
            let selected = self.scene.selected == Some(id);
            let full = composer_win == Some(id);
            let cursor = self
                .cursor
                .filter(|(cw, _)| shown && *cw == id)
                .map(|(_, i)| i);
            let input = full.then(|| self.input.clone());
            let rename = self
                .renaming
                .as_ref()
                .filter(|f| f.r.win == id)
                .map(|f| f.input.clone());
            let status = if full && status_win.is_none_or(|w| w == Some(id)) {
                status.clone()
            } else {
                None
            };
            let composer_ui = match &v.win.body {
                Body::Thread {
                    composer: Composer::Full { model, .. },
                    ..
                } if full => {
                    if let Source::Live(l) = &self.source {
                        self.controls.seed(
                            id,
                            &l.model.inherited_options(id as clerse_protocol::NodeId),
                        );
                    }
                    Some(self.controls.composer(id, model))
                }
                _ => None,
            };
            let turn_times = match &self.source {
                Source::Live(l) => l.turn_times(id),
                Source::Fixture { .. } => vec![],
            };
            let queue = self.queue.paragraphs(id).to_vec();
            let anchors = self.anchors.clone();
            let on = on_event.clone();
            let entity = self
                .windows
                .entry(id)
                .or_insert_with(|| cx.new(|_| ThreadWindow::new(v.win.clone(), anchors, on)))
                .clone();
            let nodes: Vec<_> = match (&self.source, &v.win.body) {
                (Source::Live(l), Body::Thread { items, .. }) => (0..items.len())
                    .map(|i| l.node_of_item.get(&(id, i)).copied())
                    .collect(),
                _ => vec![],
            };
            entity.update(cx, |t, cx| {
                let mut changed = t.apply(v, selected, cursor);
                if t.nodes != nodes {
                    t.nodes = nodes;
                    changed = true;
                }
                if t.input.as_ref().map(Entity::entity_id) != input.as_ref().map(Entity::entity_id)
                {
                    t.input = input;
                    changed = true;
                }
                if t.rename.as_ref().map(Entity::entity_id)
                    != rename.as_ref().map(Entity::entity_id)
                {
                    t.rename = rename;
                    changed = true;
                }
                if t.status != status {
                    t.status = status;
                    changed = true;
                }
                if t.composer_ui != composer_ui {
                    t.composer_ui = composer_ui;
                    changed = true;
                }
                if t.turn_times != turn_times {
                    t.turn_times = turn_times;
                    changed = true;
                }
                if t.queue != queue {
                    t.queue = queue;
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
    /// no composer window, or in a window that no longer exists (the "New chat" stand-in became
    /// the real thread), stays in the input instead of being dropped.
    fn move_draft(&mut self, to: Option<WinId>, cx: &mut Context<Self>) {
        if to == self.composer_win {
            return;
        }
        // What is in the input (a recalled prompt too) is this window's draft from here on.
        self.recall = None;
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

    /// A click on window `id` (`item`: on that message, else anywhere): select it and put the
    /// message cursor on `item` or its last message, as j / k would.
    fn click_window(&mut self, id: WinId, item: Option<usize>, cx: &mut Context<Self>) {
        let last = match self.scene.windows.iter().find(|w| w.id == id) {
            Some(Win {
                body: Body::Thread { items, .. },
                folded: false,
                ..
            }) if !items.is_empty() => Some((
                id,
                item.filter(|&i| i < items.len()).unwrap_or(items.len() - 1),
            )),
            _ => None,
        };
        if item.is_some() && last.is_some() {
            self.cursor_shown = true;
        }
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
        if let Some((wid, i)) = self.cursor {
            self.toggle_attachment_at(wid, i, cx);
        }
    }

    /// `shift-p` on a reply: pin the first file its tool uses touch that is not pinned yet; when
    /// all are pinned, unpin them. Reads the file from disk once (read-only viewer window).
    fn pin_file(&mut self, cx: &mut Context<Self>) {
        let Some((wid, i)) = self.cursor else { return };
        if !self.on_canvas() {
            return;
        }
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(node) = l.node_of_item.get(&(wid, i)).copied() else {
            return;
        };
        let Some(n) = l.model.nodes.iter().find(|n| n.id == node) else {
            return;
        };
        let mut paths: Vec<String> = n
            .content
            .tools
            .iter()
            .map(|t| crate::derive::str_of(&t.input, "file_path"))
            .filter(|p| !p.is_empty())
            .collect();
        paths.dedup();
        let pinned = &mut l.ui.pinned_files;
        match paths.iter().find(|p| !pinned.iter().any(|f| &f.path == *p)) {
            Some(p) => pinned.push(crate::derive::PinnedFile::read(p)),
            None => pinned.retain(|f| !paths.contains(&f.path)),
        }
        // An unpinned file's name goes with it.
        let ui = &mut l.ui;
        ui.titles.retain(|k, _| match k {
            crate::derive::TitleKey::File(p) => ui.pinned_files.iter().any(|f| &f.path == p),
            _ => true,
        });
        l.dirty = true;
        cx.notify();
    }

    /// `o` on message `i` of window `wid` (also its margin icons' click).
    fn toggle_attachment_at(&mut self, wid: WinId, i: usize, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        if let Source::Live(l) = &mut self.source {
            let Some(node) = l.node_of_item.get(&(wid, i)).copied() else {
                return;
            };
            return self.toggle_message_views(node, cx);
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
                    // No folding while a window is expanded (owner's preview): leave focus first.
                    Toggle::Park(_) if l.ui.focus => return,
                    Toggle::Park(win) => {
                        // WinId is the thread's head node (ADR 0004 "Streaming").
                        if let Some(head) = win.or(selected).map(|w| w as NodeId)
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
                Toggle::Park(_) => {}
            },
        }
        cx.notify();
    }

    // ---------------------------------------------------------------- mouse and popovers

    /// A click in a canvas window: the same action its key would take, on that window.
    fn win_event(&mut self, ev: WinEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev {
            WinEvent::Select(id) => {
                self.pick_view(id);
                self.click_window(id, None, cx)
            }
            WinEvent::Message(id, i) => self.click_window(id, Some(i), cx),
            WinEvent::Park(id) => self.toggle(Toggle::Park(Some(id)), cx),
            // A chat or branch going fullscreen is read mode (V010 §8); a View keeps its focus.
            WinEvent::Focus(id)
                if crate::viewer::view_of_win(id).is_none() && self.live_ref().is_some() =>
            {
                self.read_window(id, cx)
            }
            WinEvent::Focus(_) => self.toggle(Toggle::Focus, cx),
            WinEvent::Attachment(id, i) => self.toggle_attachment_at(id, i, cx),
            WinEvent::Composer(h) => self.composer_hit(h, window, cx),
            WinEvent::Decide(id, i, key) => self.click_decision(id, i, key, window, cx),
            WinEvent::Copy(id, i) => self.copy_message(id, i, cx),
            WinEvent::Edit(id, i) => self.edit_message(id, i, window, cx),
            WinEvent::Tool(id, i, c) => self.tool_click(id, i, c, cx),
            WinEvent::Grab(id, at) => self.win_drag = Some((id, at)),
            WinEvent::Minimise(id) => self.minimise(id, cx),
            WinEvent::ViewerTab(tab) => self.show_tab(tab, cx),
            WinEvent::TabGrab(tab, at) => self.tab_drag = Some((tab, at)),
            WinEvent::Rename(id) => self.start_rename(id, window, cx),
            WinEvent::Link(id) => self.toggle_link(id, cx),
            WinEvent::ProgressItem(id, i) => self.toggle_item(id, i, cx),
            WinEvent::LinkHover(id, on) => self.link_hover(id, on, cx),
            WinEvent::Close(id) if crate::viewer::view_of_win(id).is_some() => {
                self.close_view(id, cx)
            }
            WinEvent::Close(id) => self.close_window(id, window, cx),
        }
    }

    /// Double click on a branch or Viewer title: its text becomes a selected field. Enter saves,
    /// Esc cancels, a click away or focus loss saves (`Rename::finish` keeps the old name for
    /// blank or unchanged text).
    fn start_rename(&mut self, id: WinId, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_rename(None, window, cx);
        // The press that began this double click armed a drag; its release was stopped.
        self.win_drag = None;
        self.tab_drag = None;
        // Only windows derive marked renamable (branches, Viewers, pinned files) have a key.
        let Some(key) = self.live_ref().and_then(|l| l.title_key.get(&id).cloned()) else {
            return;
        };
        let Some(r) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == id)
            .and_then(Rename::start)
        else {
            return;
        };
        let title = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.title.clone());
        let input = cx.new(|cx| TextInput::new("", window, cx));
        input.update(cx, |i, _| {
            i.set_text(title.unwrap_or_default());
            i.select_all();
        });
        let focus = input.read(cx).focus.clone();
        let subs = [
            cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
                t.finish_rename(Some(e.0.clone()), w, cx)
            }),
            cx.on_blur(&focus, window, |t, w, cx| t.save_rename(w, cx)),
        ];
        window.focus(&focus);
        self.renaming = Some(RenameField {
            r,
            key,
            input,
            _subs: subs,
        });
        self.sync(cx);
    }

    /// `at` is on the rename field's box: its text line plus the field's side and vertical padding
    /// (about 8 design px, at the canvas zoom).
    fn in_rename_box(&self, input: &Entity<TextInput>, at: Point<Pixels>, cx: &App) -> bool {
        let pad = px(8. * self.camera.zoom);
        input.read(cx).bounds.dilate(pad).contains(&at)
    }

    /// Close the open field with what is typed in it (a click away, a lost focus).
    fn save_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self
            .renaming
            .as_ref()
            .map(|f| f.input.read(cx).content.to_string());
        self.finish_rename(typed, window, cx);
    }

    /// Close the open field: `typed` is the text to save, `None` cancels (Esc).
    fn finish_rename(
        &mut self,
        typed: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(f) = self.renaming.take() else {
            return;
        };
        // A window closed under the field no longer has the key: nothing to name.
        let key = f.key;
        if let Some(t) = f.r.finish(typed.as_deref())
            && let Some(l) = self.live_mut()
            && l.title_key.values().any(|k| *k == key)
        {
            match key {
                // A chat's title is the daemon's (`chat.update`); it comes back as `node_updated`.
                // A progress tab's field adds an item; it names nothing.
                crate::derive::TitleKey::Step(v) => {
                    let calls = crate::viewer::add_item(&l.model, v, &t);
                    l.send_all(calls);
                }
                crate::derive::TitleKey::Chat(root) => {
                    l.send_all(vec![clerse_protocol::Call::ChatUpdate {
                        node_id: root,
                        title: Some(t),
                        description: None,
                        by: clerse_protocol::Author::Owner,
                        starred: None,
                        collection: None,
                        state: None,
                    }]);
                }
                _ => {
                    l.ui.titles.insert(key, t);
                }
            }
            l.dirty = true;
        }
        // Focus goes where the mode says (the composer in Insert), not always the canvas.
        let insert = self
            .live_ref()
            .is_some_and(|l| l.model.mode == Mode::Insert);
        window.focus(&if insert {
            self.input.read(cx).focus.clone()
        } else {
            self.focus.clone()
        });
        self.sync(cx);
    }

    /// A click on a tool line of message `item` of thread `win` (live threads; the Reader only
    /// folds summary lines). A single line does what `o` does for that one tool: its attachment
    /// window opens or closes.
    fn tool_click(
        &mut self,
        win: WinId,
        item: usize,
        c: super::window::ToolClick,
        cx: &mut Context<Self>,
    ) {
        use super::window::ToolClick;
        let canvas = self.on_canvas();
        let Source::Live(l) = &mut self.source else {
            return;
        };
        if matches!(c, ToolClick::Minimise | ToolClick::Restore) {
            l.ui.tools_min = c == ToolClick::Minimise;
            l.dirty = true;
            return cx.notify();
        }
        let Some(node) = l.node_of_item.get(&(win, item)).copied() else {
            return;
        };
        if c == ToolClick::Plan {
            if !l.ui.plan_hidden.remove(&node) {
                l.ui.plan_hidden.insert(node);
            }
            l.dirty = true;
            return cx.notify();
        }
        if let ToolClick::Open(t) = c
            && canvas
        {
            return self.open_tool(node, t, cx);
        }
        if c == ToolClick::Retry {
            // The failed reply's prompt, asked again as a new sibling turn.
            let prompt = l
                .model
                .nodes
                .iter()
                .find(|n| n.id == node)
                .and_then(|n| n.parent_id);
            let calls = prompt.map(|p| l.model.retry(p)).unwrap_or_default();
            l.send_all(calls);
            return cx.notify();
        }
        let (set, key) = match c {
            ToolClick::Group(k) => (&mut l.ui.tools_open, (node, k)),
            ToolClick::Open(_)
            | ToolClick::Minimise
            | ToolClick::Restore
            | ToolClick::Plan
            | ToolClick::Retry => {
                return;
            }
        };
        if !set.remove(&key) {
            set.insert(key);
        }
        l.dirty = true;
        cx.notify();
    }

    /// The copy button under message `item` of thread `win` (canvas or Reader): the message's
    /// own text, as it was sent, goes to the clipboard. Live threads only: a fixture's sample
    /// messages are parsed blocks without their source text.
    fn copy_message(&mut self, win: WinId, item: usize, cx: &mut Context<Self>) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let node = l.node_of_item.get(&(win, item));
        let Some(n) = node.and_then(|id| l.model.nodes.iter().find(|n| n.id == *id)) else {
            return;
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(n.content.text.clone()));
        l.model.status = "message copied".into();
        l.dirty = true;
        cx.notify();
    }

    /// The edit button under the user's message `item` of thread `win`: its text goes into the
    /// box, and the next send is `turn.resend` of that message with the edited text (a new
    /// sibling turn; the original stays). Live threads only.
    fn edit_message(
        &mut self,
        win: WinId,
        item: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.input.clone();
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let Some(id) = l.node_of_item.get(&(win, item)).copied() else {
            return;
        };
        let Some(text) = l.model.edit_resend(id) else {
            return cx.notify();
        };
        l.dirty = true;
        input.update(cx, |i, cx| {
            i.set_text(text);
            cx.notify();
        });
        self.after_model(window, cx);
    }

    /// A click on a decision of the canvas request card at (`win`, `item`): the same as pressing
    /// its key, through `model_key` (the `ModalGuard` grace period, then the model's "only the
    /// card on screen answers" rule). Nothing happens unless that card is the one the keys
    /// would answer: the front request of this project, on the canvas, with no popover or key
    /// sheet over it. A queued card and a question card never answer a click.
    /// One difference from the keys: a click also answers while the composer has the focus
    /// (there a key is text; a click on the button is not).
    fn click_decision(
        &mut self,
        win: WinId,
        item: usize,
        key: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.controls.open.is_some() {
            return;
        }
        let Some(l) = self.live_ref() else {
            return;
        };
        let m = &l.model;
        let front = m.front_request();
        let clicked = l.request_of_item.get(&(win, item)).map(String::as_str);
        let question = m
            .permissions
            .iter()
            .any(|p| Some(p.request_id.as_str()) == front && crate::state::is_question(p));
        if m.view != View::Canvas
            || m.mode != Mode::Modal
            || m.help
            || front.is_none()
            || clicked != front
            || question
        {
            return;
        }
        self.model_key(key, false, window, cx);
    }

    /// A full-composer click (canvas or live Reader): send is Enter; the rest is UI-only.
    fn composer_hit(&mut self, h: ComposerHit, window: &mut Window, cx: &mut Context<Self>) {
        if h == ComposerHit::Stop {
            // The stop square is ctrl-c: the same key, the same `turn.cancel`.
            self.model_key("ctrl-c", false, window, cx);
            return;
        }
        if let ComposerHit::Chip(i) = h {
            self.with_live(window, cx, |l| l.model.remove_attachment(i));
            return;
        }
        if matches!(h, ComposerHit::QueueEdit | ComposerHit::QueueClear) {
            if let Some(win) = self.composer_win {
                self.queue_back(win, h == ComposerHit::QueueEdit, cx);
            }
            return;
        }
        let Some(h) = super::window::hit(h) else {
            self.input.update(cx, |i, cx| i.submit_now(cx));
            return;
        };
        if let Some((win, model)) = self.composer_now(cx) {
            let a = self.controls.hit(h, win, &model);
            self.ui_action(a, window, cx);
        }
    }

    /// ctrl-m / ctrl-u: open (or close) a popover on the composer that is showing.
    fn open_menu(&mut self, m: Menu, window: &mut Window, cx: &mut Context<Self>) {
        let Some((win, model)) = self.composer_now(cx) else {
            return;
        };
        let a = match m {
            Menu::Model => self.controls.toggle_model(win, &model),
            Menu::Attach | Menu::Context => UiAction::Toggle(m, win, 0),
        };
        if m == Menu::Context {
            self.fetch_context(win);
        }
        self.ui_action(a, window, cx);
    }

    /// ctrl-l: the permission pill, ask <-> plan, on the composer that is showing.
    fn toggle_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((win, _)) = self.composer_now(cx) {
            self.ui_action(UiAction::ToggleMode(win), window, cx);
        }
    }

    /// Opening the context panel: if the daemon's snapshot for this thread's last finished reply
    /// is not here yet (older than this session), ask for it.
    fn fetch_context(&mut self, win: WinId) {
        let Source::Live(l) = &mut self.source else {
            return;
        };
        let last = (l.model.nodes.iter())
            .filter(|n| n.status == clerse_protocol::NodeStatus::Done)
            .filter(|n| n.role == clerse_protocol::Role::Assistant)
            .filter(|n| l.win_of_node.get(&n.id) == Some(&win))
            .map(|n| n.id)
            .max();
        if let Some(node_id) = last
            && !l.model.context.contains_key(&node_id)
        {
            l.send_all(vec![clerse_protocol::Call::ContextUsage { node_id }]);
        }
    }

    /// The full composer on screen: its window and the scene's model label.
    fn composer_now(&self, cx: &App) -> Option<(WinId, String)> {
        let win = self.composer_win?;
        let composer = match (&self.reader, self.view()) {
            (Some(r), View::Reader) => r.read(cx).scene.thread.composer.clone(),
            _ => match &self.scene.windows.iter().find(|w| w.id == win)?.body {
                Body::Thread { composer, .. } => composer.clone(),
                _ => return None,
            },
        };
        match composer {
            Composer::Full { model, .. } => Some((win, model)),
            Composer::Compact { .. } => None,
        }
    }

    /// Popovers open on the canvas or Reader in normal or insert mode only: never over the menu,
    /// a modal field, the key sheet, or while a request card has the keys.
    fn can_open_popover(&self) -> bool {
        match self.live_ref() {
            Some(l) => {
                l.model.view != View::Menu
                    && matches!(l.model.mode, Mode::Normal | Mode::Insert)
                    && !l.model.help
            }
            None => true,
        }
    }

    /// Change the UI-only state; the open popover takes the keys, and on close they go back to
    /// the input if it had them. Sends nothing.
    pub fn ui_action(&mut self, a: UiAction, window: &mut Window, cx: &mut Context<Self>) {
        // An attach row closes the menu, then does its thing.
        let pick = self.controls.attach_pick(a);
        let a = if pick.is_some() { UiAction::Close } else { a };
        let was_open = self.controls.open.is_some();
        if !was_open {
            if matches!(a, UiAction::Toggle(..)) && !self.can_open_popover() {
                return;
            }
            self.refocus_input = self.input.read(cx).focus.is_focused(window);
        }
        self.controls.apply(a);
        let open = self.controls.open.is_some();
        if open && !was_open {
            window.focus(&self.focus);
        } else if !open && was_open && self.refocus_input {
            window.focus(&self.input.read(cx).focus.clone());
        }
        self.sync(cx);
        if let Some(r) = &self.reader {
            let c = self.controls.clone();
            r.update(cx, |r, cx| {
                r.controls = c;
                cx.notify();
            });
        }
        if let Some(row) = pick {
            self.attach_row(row, window, cx);
        }
    }

    /// An attach menu row (composer `+`, ctrl-u).
    fn attach_row(&mut self, row: AttachRow, window: &mut Window, cx: &mut Context<Self>) {
        match row {
            AttachRow::File => {
                let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: true,
                    prompt: None,
                });
                cx.spawn_in(window, async move |this, cx| {
                    let picked = rx.await;
                    this.update_in(cx, |t, w, cx| match picked {
                        Ok(Ok(Some(paths))) => t.attach_paths(&paths, w, cx),
                        Ok(Err(e)) => t.attach_note(format!("file picker: {e}"), w, cx),
                        _ => {} // cancelled
                    })
                    .ok();
                })
                .detach();
            }
            AttachRow::Viewers => {
                let win = self.composer_win;
                let found = match self.live_ref() {
                    Some(l) => {
                        let mut v = vec![];
                        let open = l
                            .model
                            .views
                            .iter()
                            .filter(|x| x.state == clerse_protocol::ViewState::Open);
                        for tab in open.flat_map(|x| &x.tabs) {
                            let Some((n, t)) = crate::viewer::tool_of(&l.model, tab) else {
                                continue;
                            };
                            if l.win_of_node.get(&n.id).copied() == win
                                && let Some(a) = crate::attach::viewer_input(&n.content.tools[t])
                            {
                                v.push(a);
                            }
                        }
                        v
                    }
                    None => vec![],
                };
                let msg = if found.is_empty() {
                    Some("no open viewer to link: open one with o".to_string())
                } else {
                    None
                };
                self.with_live(window, cx, |l| {
                    for a in found {
                        l.model.attach(a);
                    }
                    if let Some(m) = msg {
                        l.model.status = m;
                    }
                });
            }
            // V010-SPEC 5: the btw panel out of the chat's left edge.
            AttachRow::SideQuestion => self.open_btw(window, cx),
        }
    }

    fn attach_note(&mut self, msg: String, window: &mut Window, cx: &mut Context<Self>) {
        self.with_live(window, cx, |l| l.model.set_error(msg));
    }

    /// Files picked or dropped: each becomes a chip (or an error on the status line).
    pub fn attach_paths(
        &mut self,
        paths: &[std::path::PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_live(window, cx, |l| {
            for p in paths {
                l.model.attach_path(p);
            }
        });
    }

    /// ctrl-v: an image on the clipboard becomes a chip. (Text paste is not built.)
    fn paste_attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let img = cx.read_from_clipboard().and_then(|c| {
            c.entries().iter().find_map(|e| match e {
                gpui::ClipboardEntry::Image(i) => Some(i.clone()),
                _ => None,
            })
        });
        let Some(img) = img else {
            return self.attach_note("no image on the clipboard".into(), window, cx);
        };
        let (ext, mt) = match img.format {
            gpui::ImageFormat::Png => ("png", "image/png"),
            gpui::ImageFormat::Jpeg => ("jpg", "image/jpeg"),
            gpui::ImageFormat::Webp => ("webp", "image/webp"),
            gpui::ImageFormat::Gif => ("gif", "image/gif"),
            _ => {
                return self.attach_note("clipboard image format not supported".into(), window, cx);
            }
        };
        let name = format!("pasted.{ext}");
        match crate::attach::image_input(&name, mt, &img.bytes) {
            Ok(a) => self.with_live(window, cx, |l| l.model.attach(a)),
            Err(e) => self.attach_note(e, window, cx),
        }
    }

    /// A key while a popover is open: only its keys act (j / k, arrows, Enter, Esc, and its own
    /// chord to close it); every other key is swallowed.
    fn popover_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        match live::key_name(&e.keystroke).as_deref() {
            Some("ctrl-m") => self.open_menu(Menu::Model, window, cx),
            Some("ctrl-u") => self.open_menu(Menu::Attach, window, cx),
            Some("ctrl-g") => self.open_menu(Menu::Context, window, cx),
            Some(k) => {
                if let Some(a) = popover_key(k) {
                    self.ui_action(a, window, cx);
                }
            }
            None => {}
        }
    }

    // ---------------------------------------------------------------- camera

    /// Zoom keeping the screen point `at` fixed. Scroll offsets are px, so rescale them too.
    pub fn set_zoom(&mut self, zoom: f32, at: Point<f32>, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        self.camera_auto = false;
        self.glide = None;
        let ratio = self.camera.zoom_about(zoom, at);
        self.rescale_scrolls(ratio, cx);
        cx.notify();
    }

    /// Zoom keys `+` / `-` / `0` (and the bottom bar): zoom about the canvas centre, eased;
    /// repeated presses compound on where the camera is going. `dir` > 0 is in, < 0 out, 0 resets.
    /// In and out go to the next multiple of 10% of the bottom bar's label (87% → 90% or 80%).
    fn zoom_step(&mut self, dir: f32, window: &Window, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        if dir == 0. {
            self.clear_positions();
            self.save_positions("reset layout");
        }
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let mut t = self.target_camera();
        // The label is `zoom_percent * zoom` (`chrome::zoom_label`); 100 in the live app.
        let base = self.scene.zoom_percent as f32 / 100.;
        let live = self.live_ref().is_some();
        let zoom = if dir == 0. {
            // The standard view: 90% in the live app (fixtures keep their mockup's natural size).
            if live { ZOOM_HOME } else { 1. }
        } else {
            zoom_snap(t.zoom * base, dir > 0.) / base
        };
        t.zoom_about(zoom, point(c.x + c.w / 2., c.y + c.h / 2.));
        if dir == 0.
            && let Some(win) = self.home_win(c)
        {
            // On a fresh project the home chat goes back in place too.
            let (x, y) = home_pan(win, c);
            t.pan = point(x, y);
        }
        self.camera_auto = false;
        let ratio = t.zoom / self.camera.zoom;
        self.glide_to((t.pan.x, t.pan.y), t.zoom, motion::BASE_MS);
        if self.glide.is_none() {
            // Landed at once (motion off): scroll offsets follow the zoom now.
            self.rescale_scrolls(ratio, cx);
        }
        cx.notify();
    }

    /// A Viewer's `-` / its folded tab: fold it to tab + base, or restore it (live only). A
    /// View's state is the daemon's; a pinned file's is UI state.
    fn minimise(&mut self, id: WinId, cx: &mut Context<Self>) {
        if let Some(l) = self.live_mut() {
            match crate::viewer::view_of_win(id) {
                Some(v) => {
                    let calls = crate::viewer::toggle_min(&l.model, v);
                    l.send_all(calls);
                }
                None if !l.ui.win_min.remove(&id) => {
                    l.ui.win_min.insert(id);
                }
                None => {}
            }
            l.dirty = true;
            cx.notify();
        }
    }

    /// Drag the grabbed Viewer to the pointer: the override is its rect's top-left plus the
    /// pointer's move in canvas px (screen px / zoom).
    fn drag_window(&mut self, to: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((id, from)) = self.win_drag else {
            return;
        };
        self.win_drag = Some((id, to));
        let d = (to - from) / self.camera.zoom;
        let Some(r) = self
            .scene
            .windows
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.rect)
        else {
            return;
        };
        if let Some(l) = self.live_mut() {
            let at = l.ui.win_pos.entry(id).or_insert((r.x, r.y));
            at.0 += f32::from(d.x);
            at.1 += f32::from(d.y);
            l.dirty = true;
            cx.notify();
        }
    }

    /// Forget every dragged Viewer position (Tidy, zoom reset): the derived layout again.
    fn clear_positions(&mut self) {
        self.win_drag = None;
        if let Some(l) = self.live_mut()
            && !(l.ui.win_pos.is_empty() && l.ui.win_size.is_empty())
        {
            l.ui.win_pos.clear();
            l.ui.win_size.clear();
            l.dirty = true;
        }
    }

    /// Tidy (V010 §4): only the selected chat or branch and everything below it go back to the
    /// row layout: the branches under it lose their saved spots (a selected branch too; a chat
    /// stays put). Views stay where they are (Tile arranges them). One undo step; then the
    /// composition is fitted again, eased.
    fn tidy(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        self.win_drag = None;
        let scope = self.tidy_scope();
        if let Source::Live(l) = &mut self.source {
            for id in &scope {
                l.ui.win_pos.remove(id);
                l.ui.win_size.remove(id);
            }
            // Pinned files are not saved: a drag of one is only this session's.
            l.ui.win_pos
                .retain(|id, _| id & crate::derive::pinned_win(0) == 0);
            let saved = l.model.layout.clone().unwrap_or_default();
            let mut layout = saved.clone();
            layout.windows.retain(|p| {
                p.kind == clerse_protocol::WindowKind::View || !scope.contains(&(p.id as WinId))
            });
            if layout.windows != saved.windows {
                let calls = l.model.set_layout(layout, Some("tidy"));
                l.send_all(calls);
            }
            l.dirty = true;
        }
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let (pan, zoom) = fit::initial_camera(c);
        let ratio = zoom / self.camera.zoom;
        self.glide_to(pan, zoom, motion::SLOW_MS);
        if self.glide.is_none() {
            self.rescale_scrolls(ratio, cx);
        }
        self.camera_auto = true;
        cx.notify();
    }

    /// The thread windows Tidy resets: the selected one when it is a branch, and every branch
    /// that hangs off it, at any depth. Nothing selected: every branch.
    fn tidy_scope(&self) -> Vec<WinId> {
        let Some(l) = self.live_ref() else {
            return vec![];
        };
        let parent = |w: WinId| {
            l.model
                .index_of(w as NodeId)
                .and_then(|i| l.model.nodes[i].parent_id)
                .and_then(|p| l.win_of_node.get(&p).copied())
        };
        let sel = self.scene.selected;
        let mut out = vec![];
        for w in self
            .scene
            .windows
            .iter()
            .filter(|w| w.kind == WinKind::Thread)
        {
            let Some(mut up) = parent(w.id) else {
                continue; // a chat: it stays put
            };
            if sel.is_none() || sel == Some(w.id) {
                out.push(w.id);
                continue;
            }
            loop {
                if Some(up) == sel {
                    out.push(w.id);
                    break;
                }
                match parent(up) {
                    Some(p) => up = p,
                    None => break,
                }
            }
        }
        out
    }

    /// A click or drag on the minimap: centre the canvas on that point (at once: the user's own).
    fn minimap_to(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let pan = chrome::minimap_pan(c, self.camera.zoom, (at.x.into(), at.y.into()));
        self.glide = None;
        self.camera_auto = false;
        self.camera.pan = point(pan.0, pan.1);
        cx.notify();
    }

    fn pan_by(&mut self, dx: f32, dy: f32, cx: &mut Context<Self>) {
        if !self.on_canvas() {
            return;
        }
        self.camera_auto = false;
        self.glide = None;
        self.camera.pan.x += dx;
        self.camera.pan.y += dy;
        cx.notify();
    }

    // ---------------------------------------------------------------- dot stream

    /// The pointer at `at` (window px) as the dot stream sees it, in grid space: None when the
    /// effect is off, another view is shown, or the pointer is not on bare canvas (outside the
    /// canvas, on a popout, or over a window: the stream never plays there).
    /// A point where a shift-press may start a pan: inside the canvas, off the popouts.
    fn pan_zone(&self, at: Point<Pixels>, window: &Window) -> bool {
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let pop = fit::popouts(c, self.scene.focus, self.scene.minimap);
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        c.x <= x && x < c.x + c.w && c.y <= y && y < c.y + c.h && !fit::on_popout(c, pop, x, y)
    }

    fn stream_point(&self, at: Point<Pixels>, window: &Window) -> Option<(f32, f32)> {
        if !stream_on() || !self.on_canvas() {
            return None;
        }
        let inside =
            |r: Rect, x: f32, y: f32| r.x <= x && x < r.x + r.w && r.y <= y && y < r.y + r.h;
        let (w, h) = size_f(window.viewport_size());
        let c = chrome::canvas_rect(w, h);
        let pop = fit::popouts(c, self.scene.focus, self.scene.minimap);
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let cam = self.camera;
        let (wx, wy) = ((x - cam.pan.x) / cam.zoom, (y - cam.pan.y) / cam.zoom);
        let bare = inside(c, x, y)
            && !fit::on_popout(c, pop, x, y)
            && !drawn_rects(&self.scene, &self.hidden)
                .iter()
                .any(|(_, r)| inside(*r, wx, wy));
        bare.then_some((wx - GRID_PHASE.0, wy - GRID_PHASE.1))
    }

    /// The pointer moved: the stream follows it on bare canvas and lets go elsewhere. The notify
    /// starts the frames; `canvas_frame` keeps them coming only while a dot is lit.
    fn stream_move(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        match self.stream_point(at, window) {
            Some(p) => {
                self.stream.aim(p, self.now_ms() / 1e3);
                cx.notify();
            }
            None => self.stream.leave(),
        }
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
        // Esc in the rename field cancels it and nothing else.
        if self.renaming.is_some() {
            return self.finish_rename(None, window, cx);
        }
        // Esc in the btw panel's box (or on the canvas while it is open) hides the panel.
        if self.btw_focused(window, cx)
            || (self.btw.panel.is_some()
                && self.on_canvas()
                && self
                    .live_ref()
                    .is_some_and(|l| l.model.mode == Mode::Normal))
        {
            return self.close_btw(window, cx);
        }
        // Read mode Esc: closes the collection panel, else back from a branch, else leaves.
        if self.view() == View::Reader
            && self
                .live_ref()
                .is_some_and(|l| l.model.mode == Mode::Normal)
        {
            self.reader_escape(cx);
            return self.after_model(window, cx);
        }
        // A dropped Esc (the request card's grace period) leaves the focus in the composer too.
        if self.model_key("escape", false, window, cx) {
            window.focus(&self.focus);
        }
    }

    /// Keys with no canvas binding (g, G, b, u, ctrl-r, a, ctrl-n, [ ], ctrl-c, ?, :, y a n d …) go to the
    /// model in live mode. Keys typed into an input belong to that input.
    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The open Add drawer owns the keys: Esc closes it, nothing else gets through.
        if self.add_open {
            cx.stop_propagation();
            if e.keystroke.key == "escape" {
                self.add_open = false;
                cx.notify();
            }
            return;
        }
        if self.switcher.is_some() {
            cx.stop_propagation();
            if let Some(key) = live::key_name(&e.keystroke) {
                self.switcher_key(&key, window, cx);
            }
            return;
        }
        if self.controls.open.is_some() {
            return self.popover_key(e, window, cx);
        }
        if self.live_ref().is_none()
            || self.input.read(cx).focus.is_focused(window)
            || self.path_input.read(cx).focus.is_focused(window)
            || self.renaming.is_some()
            || self.btw_focused(window, cx)
        {
            return;
        }
        let Some(key) = live::key_name(&e.keystroke) else {
            return;
        };
        // Canvas `e`: rename the selected chat or branch (the same field a double click opens).
        if key == "e"
            && self.on_canvas()
            && self
                .live_ref()
                .is_some_and(|l| l.model.mode == Mode::Normal)
            && let Some(win) = self.live_ref().and_then(|l| {
                l.model
                    .selected
                    .and_then(|n| l.win_of_node.get(&n).copied())
            })
        {
            self.start_rename(win, window, cx);
            return self.after_model(window, cx);
        }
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
        // ctrl-o: add a project by picking its folder (V010-SPEC 1). ctrl-n still types a path.
        if key == "ctrl-o"
            && self
                .live_ref()
                .is_some_and(|l| l.model.mode == Mode::Normal)
        {
            return self.pick_project(window, cx);
        }
        // Handled here, the keystroke is not also typed into the box it may have just focused.
        if self.g3_key(&key, window, cx) {
            return cx.stop_propagation();
        }
        self.model_key(&key, e.is_held, window, cx);
    }

    /// yazi in `$TERMINAL` first; when that cannot run, the system folder dialog (desktop portal);
    /// when that fails too, the error says to type the path. A picked folder is `project.add`ed.
    fn pick_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let yazi = cx
            .background_executor()
            .spawn(async { crate::picker::pick_with_yazi() });
        cx.spawn_in(window, async move |this, cx| {
            let path = match yazi.await {
                Ok(p) => p,
                Err(why) => {
                    let Ok(rx) = this.update(cx, |_, cx| {
                        cx.prompt_for_paths(gpui::PathPromptOptions {
                            files: false,
                            directories: true,
                            multiple: false,
                            prompt: None,
                        })
                    }) else {
                        return;
                    };
                    // Failed, cancelled, or no portal answered (the receiver is dropped): say
                    // why nothing happened, also over the Hub.
                    let picked = match rx.await {
                        Ok(Ok(Some(mut paths))) if !paths.is_empty() => {
                            Ok(paths.swap_remove(0).to_string_lossy().into_owned())
                        }
                        Ok(Err(e)) => Err(crate::picker::no_folder(&why, Some(&e.to_string()))),
                        _ => Err(crate::picker::no_folder(&why, None)),
                    };
                    match picked {
                        Ok(p) => Some(p),
                        Err(msg) => {
                            this.update_in(cx, |t, w, cx| {
                                t.with_live(w, cx, |l| l.model.notice(msg))
                            })
                            .ok();
                            return;
                        }
                    }
                }
            };
            if let Some(path) = path {
                this.update_in(cx, |t, w, cx| {
                    t.with_live(w, cx, |l| {
                        l.send_all(vec![clerse_protocol::Call::ProjectAdd { path }])
                    })
                })
                .ok();
            }
        })
        .detach();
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
                self.glide = None;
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
            self.restore_camera();
        }
        self.step_glide(window, cx);
        self.save_camera_later(cx);
        // The dot stream advances once per frame and asks for the next frame only while a dot is
        // lit or its nozzle is still catching up: at rest it costs nothing.
        let now = self.now_ms() / 1e3;
        if self.stream.step(now) {
            window.request_animation_frame();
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
                stream: self.stream.lit(now),
            },
            self.camera,
        );
        let this = cx.entity().downgrade();
        let on_bar = move |a: BarAction, window: &mut Window, cx: &mut App| {
            this.update(cx, |t, cx| match a {
                BarAction::ZoomIn => t.zoom_step(1., window, cx),
                BarAction::ZoomOut => t.zoom_step(-1., window, cx),
                BarAction::ZoomReset => t.zoom_step(0., window, cx),
                BarAction::Focus => t.toggle(Toggle::Focus, cx),
                BarAction::Tidy => t.tidy(window, cx),
                // Section has no behaviour (SPEC §7.7): hover only.
                BarAction::Section => {}
            })
            .ok();
        };
        let focus = self.scene.focus;
        let pop = fit::popouts(c, focus, self.scene.minimap);
        let offline = self.live_ref().is_some_and(|l| !l.model.connected);
        let mut frame = ui::frame((c.x, c.y, c.w, c.h), chrome::notches(c, pop))
            .own_grid()
            .on_canvas(world)
            .on_canvas(self.side_layer(c, &rects, window, cx))
            .overlay({
                let rail = ui::rail(false, (self.scene.inbox > 0).then_some(self.scene.inbox))
                    .disconnected(offline);
                let rail = if self.add_open {
                    let (a, b) = (cx.entity().downgrade(), cx.entity().downgrade());
                    rail.add_drawer(
                        ADD_ROWS.to_vec(),
                        move |i, w, cx| {
                            a.update(cx, |t, cx| t.add_pick(i, w, cx)).ok();
                        },
                        move |_, cx| {
                            b.update(cx, |t, cx| {
                                t.add_open = false;
                                cx.notify();
                            })
                            .ok();
                        },
                    )
                } else {
                    rail
                };
                if self.live_ref().is_some() {
                    let this = cx.entity().downgrade();
                    rail.on_action(move |a, w, cx| {
                        this.update(cx, |t, cx| t.rail(a, w, cx)).ok();
                    })
                } else {
                    rail
                }
            })
            .overlay(chrome::crumb(
                &self.scene,
                c,
                pop.crumb_len,
                {
                    // Live only: the menu's home is where the workspace list lives.
                    self.live_ref().is_some().then(|| {
                        let this = cx.entity().downgrade();
                        let f: chrome::Handler = Rc::new(move |w, cx| {
                            this.update(cx, |t, cx| t.crumb_home(w, cx)).ok();
                        });
                        f
                    })
                },
                self.switcher_handler(cx),
            ))
            .overlay(self.switcher_overlay(c, pop.crumb_len, cx))
            .overlay(self.collection_overlay(cx))
            .overlay(chrome::bottom_bar(
                chrome::zoom_label(&self.scene, self.camera),
                focus,
                c,
                pop,
                on_bar,
            ));
        if pop.minimap {
            let (a, b) = (cx.entity().downgrade(), cx.entity().downgrade());
            let on = chrome::MinimapInput {
                hide: Rc::new(move |_, cx| {
                    a.update(cx, |t, cx| t.toggle(Toggle::Minimap, cx)).ok();
                }),
                press: Rc::new(move |at, w, cx| {
                    b.update(cx, |t, cx| {
                        t.map_drag = true;
                        t.minimap_to(at, w, cx);
                    })
                    .ok();
                }),
            };
            for e in chrome::minimap(&self.scene, &rects, self.camera, c, Some(on)) {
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
    fn menu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
                cx.subscribe_in(
                    &v,
                    window,
                    |t, _, c: &crate::menu_live::Click, window, cx| {
                        t.menu_click(c.clone(), window, cx)
                    },
                )
                .detach();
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
                    ("↑ ↓", "sent messages, while writing"),
                    ("esc", "back to the canvas"),
                    ("b", "branch from the selected message"),
                    ("[ ]", "previous / next chat"),
                    ("u", "undo (ctrl r redo)"),
                    ("a", "collection panel"),
                    ("B", "btw: ask on the side"),
                    ("ctrl b", "btw history"),
                    ("X", "hide / show all children"),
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
        // The composer's mode tag is one letter; the app has no tooltips, so the words are here.
        panel = panel.child(ui::sheet_label("Mode tag: N normal · I insert · R request"));
        centred(h, panel, 90.)
    }
}

#[derive(Clone, Copy)]
enum Toggle {
    Minimap,
    Focus,
    /// The given window, else the selected one.
    Park(Option<WinId>),
}

use crate::scene::Win;

#[path = "btw.rs"]
mod btw;
#[path = "canvas_chats.rs"]
mod canvas_chats;
#[path = "canvas_save.rs"]
mod canvas_save;
#[path = "radial.rs"]
mod radial;

#[path = "collection.rs"]
mod collection;
#[path = "read_mode.rs"]
mod read_mode;
#[path = "view_windows.rs"]
mod view_windows;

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

impl Workbench {
    /// The launch screen: the brick mark centred on the canvas colour over the whole window,
    /// "Connecting to the daemon" under it until the first connection. It fades out onto Home.
    /// While it shows, clicks stop on it.
    fn splash_overlay(&mut self, window: &mut Window) -> Option<AnyElement> {
        let connected = self.live_ref().is_some_and(|l| l.model.connected);
        let phase = self
            .splash
            .as_mut()?
            .phase(std::time::Instant::now(), connected);
        if phase == SplashPhase::Gone {
            self.splash = None;
            return None;
        }
        // The mark moves in every phase: the launch, then it hovers with the eye turning while
        // the daemon is not up, and keeps moving as it fades. With motion off it rests and no
        // frame is requested (the launch and the fade take no time then).
        let moving = !motion::disabled();
        if moving {
            window.request_animation_frame();
        }
        let pose = self
            .splash
            .as_ref()
            .filter(|_| moving)
            .map(|s| mark::launch_pose(s.seconds(std::time::Instant::now())));
        let m = mark(u(96.)).pose(pose);
        let el =
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(color(CANVAS))
                .occlude()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(u(20.))
                .child(m)
                // The line keeps its height when it empties, so the mark never jumps.
                .child(
                    div().h(u(18.)).children((!connected).then(|| {
                        ui::text(TYPE_LABEL, TEXT_HINT).child("Connecting to the daemon")
                    })),
                );
        Some(match phase {
            SplashPhase::Leaving => motion::animate(
                el,
                "splash-out",
                motion::dur(motion::SPLASH_OUT_MS),
                |d, t| d.opacity(1. - t),
            ),
            _ => el.into_any_element(),
        })
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = self
            .live_ref()
            .and_then(|l| l.stats.as_ref())
            .map(|_| std::time::Instant::now());
        self.refresh(cx);
        // Painted fields rewrite their bounds below; one not drawn this frame keeps no dead
        // rectangle for the shift-pan test.
        for i in [&self.input, &self.path_input] {
            i.update(cx, |i, _| i.bounds = gpui::Bounds::default());
        }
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
        if menu.is_none()
            && let Some(v) = &self.menu_view
        {
            v.update(cx, |m, _| m.leave());
        }
        let win_h = size_f(window.viewport_size()).1;
        let splash = self.splash_overlay(window);

        // A short fade-in from the canvas colour when the view changes (Canvas, Reader, Menu).
        // An overlay, not the content's opacity: cached window views would keep a faded paint.
        let view = self.view();
        let fade = (!motion::fast().is_zero()).then(|| {
            motion::animate(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(color(CANVAS)),
                ("view-fade", view as usize),
                motion::fast(),
                |d, t| d.opacity(1. - t),
            )
        });
        let root = div()
            .id("workbench")
            // In the menu no canvas binding fires: every key reaches `on_key` and the model.
            // An open popover likewise owns the keys (`popover_key`).
            .key_context(
                if self.controls.open.is_some() || self.add_open || self.switcher.is_some() {
                    POPOVER
                } else if menu.is_some() {
                    "Menu"
                } else {
                    CONTEXT
                },
            )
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
            .on_action(cx.listener(|t, _: &ZoomIn, w, cx| t.zoom_step(1., w, cx)))
            .on_action(cx.listener(|t, _: &ZoomOut, w, cx| t.zoom_step(-1., w, cx)))
            .on_action(cx.listener(|t, _: &ZoomReset, w, cx| t.zoom_step(0., w, cx)))
            .on_action(cx.listener(|t, _: &ToggleMinimap, _, cx| t.toggle(Toggle::Minimap, cx)))
            .on_action(cx.listener(|t, _: &ToggleFocus, _, cx| t.toggle(Toggle::Focus, cx)))
            .on_action(cx.listener(|t, _: &Park, _, cx| t.toggle(Toggle::Park(None), cx)))
            .on_action(cx.listener(|t, _: &OpenModelPicker, w, cx| t.open_menu(Menu::Model, w, cx)))
            .on_action(cx.listener(|t, _: &OpenAttachMenu, w, cx| t.open_menu(Menu::Attach, w, cx)))
            .on_action(
                cx.listener(|t, _: &OpenContextPanel, w, cx| t.open_menu(Menu::Context, w, cx)),
            )
            .on_action(cx.listener(|t, _: &TogglePlanMode, w, cx| t.toggle_plan(w, cx)))
            .on_action(cx.listener(|t, _: &PasteAttach, w, cx| t.paste_attach(w, cx)))
            .on_drop(
                cx.listener(|t, p: &gpui::ExternalPaths, w, cx| t.attach_paths(p.paths(), w, cx)),
            )
            .on_action(cx.listener(|t, _: &ToggleAttachment, _, cx| t.toggle_attachment(cx)))
            .on_action(cx.listener(|t, _: &PinFile, _, cx| t.pin_file(cx)))
            .on_key_down(cx.listener(Self::on_key))
            .on_scroll_wheel(cx.listener(Self::on_wheel))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|t, e: &MouseDownEvent, w, cx| {
                    t.drag = Some(e.position);
                    w.focus(&t.focus);
                    // Windows stop this event, so here the click is on bare canvas: a splash.
                    if let Some(p) = t.stream_point(e.position, w) {
                        t.stream.splash(p, t.now_ms() / 1e3);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|t, e: &MouseUpEvent, _, cx| {
                    t.drag = None;
                    t.commit_drag();
                    t.win_drag = None;
                    if let Some((tab, from)) = t.tab_drag.take() {
                        let d = e.position - from;
                        if f32::from(d.x).hypot(f32::from(d.y)) > TAB_DRAG_SLOP {
                            t.drop_tab(tab, e.position, cx);
                        }
                    }
                    t.map_drag = false;
                }),
            )
            // A press outside the rename field's box saves it (the press itself goes on). First,
            // so a shift-press below cannot stop the event before it.
            .capture_any_mouse_down(cx.listener(|t, e: &MouseDownEvent, w, cx| {
                if t.renaming
                    .as_ref()
                    .is_some_and(|f| !t.in_rename_box(&f.input, e.position, cx))
                {
                    t.save_rename(w, cx);
                }
            }))
            // Shift + left-drag pans from anywhere on the canvas (not its chrome, popouts or the
            // Reader), unless it starts in a text field. Capture phase, so windows never see the
            // press; it reuses the left-drag pan below. ponytail: a shift+click on a button inside
            // a window is swallowed too; add a few-px slop before arming if that matters.
            .capture_any_mouse_down(cx.listener(|t, e: &MouseDownEvent, w, cx| {
                if e.button == MouseButton::Left
                    && e.modifiers.shift
                    && t.on_canvas()
                    && t.pan_zone(e.position, w)
                    && ![&t.input, &t.path_input]
                        .iter()
                        .any(|i| i.read(cx).bounds.contains(&e.position))
                    && !t
                        .renaming
                        .as_ref()
                        .is_some_and(|f| t.in_rename_box(&f.input, e.position, cx))
                {
                    t.drag = Some(e.position);
                    cx.stop_propagation();
                }
            }))
            // Windows stop the bubbling release, so a shift-drag over one would leave `drag` set.
            .capture_any_mouse_up(cx.listener(|t, e: &MouseUpEvent, _, _| {
                if e.button == MouseButton::Left {
                    t.drag = None;
                }
            }))
            // Middle-drag pans from anywhere, windows included: they stop only the left button.
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|t, e: &MouseDownEvent, _, _| t.mid_drag = Some(e.position)),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|t, _, _, _| t.mid_drag = None),
            )
            .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, w, cx| {
                t.stream_move(e.position, w, cx);
                t.radial_move(e.position, e.pressed_button.is_some(), cx);
                if t.map_drag && e.dragging() {
                    return t.minimap_to(e.position, w, cx);
                }
                if t.win_drag.is_some() && e.pressed_button == Some(MouseButton::Left) {
                    return t.drag_window(e.position, cx);
                }
                // Each drag follows its own button, so a release gpui never saw (outside the
                // window) cannot turn a later drag with the other button into a pan.
                let last = match e.pressed_button {
                    Some(MouseButton::Left) => &mut t.drag,
                    Some(MouseButton::Middle) => &mut t.mid_drag,
                    _ => return,
                };
                if let Some(from) = *last {
                    *last = Some(e.position);
                    let d = e.position - from;
                    t.pan_by(d.x.into(), d.y.into(), cx);
                }
            }))
            .child(content)
            .children(menu)
            .children(adding.then(|| self.add_project_overlay(win_h)))
            .children(help.then(|| Self::help_overlay(win_h)))
            .children(splash)
            .children(fade);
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
    fn the_rail_logo_opens_the_menu_like_tab(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        let b = cx.debug_bounds("rail-Home").expect("the rail logo");
        cx.simulate_click(b.center(), gpui::Modifiers::none());
        assert_eq!(view_of(&wb, cx), View::Menu);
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
                items.push(Item::User(crate::markdown::paragraph(vec![Span::plain(
                    "more text to scroll",
                )])));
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
        // What the bottom bar shows. canvas-1's mockup labels its natural size 72%.
        let label = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| chrome::zoom_label(&t.scene, t.camera))
        };
        cx.simulate_keystrokes("0");
        assert_eq!(wb.read_with(cx, |t, _| t.camera.zoom), 1.);
        assert_eq!(label(cx), 72);
        // From in between, a key lands on the next multiple of 10; from there, 10% steps.
        cx.simulate_keystrokes("-");
        assert_eq!(label(cx), 70);
        cx.simulate_keystrokes("-");
        assert_eq!(label(cx), 60);
        cx.simulate_keystrokes("+ +");
        assert_eq!(label(cx), 80);
        // Ctrl-wheel stays smooth (87%); the keys snap from wherever it left the zoom.
        let at = point(400., 300.);
        wb.update(cx, |t, cx| t.set_zoom(0.87 / 0.72, at, cx));
        assert_eq!(label(cx), 87);
        cx.simulate_keystrokes("-");
        assert_eq!(label(cx), 80);
        wb.update(cx, |t, cx| t.set_zoom(0.87 / 0.72, at, cx));
        cx.simulate_keystrokes("+");
        assert_eq!(label(cx), 90);
        cx.simulate_keystrokes("0");
        assert_eq!(wb.read_with(cx, |t, _| t.camera.zoom), 1.);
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

    // ------------------------------------------------------------ mouse

    #[gpui::test]
    fn middle_drag_pans_from_anywhere_left_drag_only_from_bare_canvas(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        let pan = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.pan);
        let none = Modifiers::default();
        let body = wb.read_with(cx, |t, _| t.anchors.borrow()[&Anchor::Body(1)].center());
        let to = body + point(px(40.), px(-25.));
        let pan0 = pan(cx);
        // Over a window: the middle button pans the canvas...
        cx.simulate_mouse_down(body, MouseButton::Middle, none);
        cx.simulate_mouse_move(to, MouseButton::Middle, none);
        assert_eq!(pan(cx), pan0 + point(40., -25.));
        // ...until it is released.
        cx.simulate_mouse_up(to, MouseButton::Middle, none);
        cx.simulate_mouse_move(body, MouseButton::Middle, none);
        assert_eq!(pan(cx), pan0 + point(40., -25.));
        // The left button over a window still belongs to the window.
        cx.simulate_mouse_down(body, MouseButton::Left, none);
        cx.simulate_mouse_move(to, MouseButton::Left, none);
        cx.simulate_mouse_up(to, MouseButton::Left, none);
        assert_eq!(pan(cx), pan0 + point(40., -25.));
        // On bare canvas (left of the main window) both buttons pan.
        let bare = point(px(355.), px(700.));
        for button in [MouseButton::Left, MouseButton::Middle] {
            let before = pan(cx);
            cx.simulate_mouse_down(bare, button, none);
            cx.simulate_mouse_move(bare + point(px(-10.), px(30.)), button, none);
            cx.simulate_mouse_up(bare + point(px(-10.), px(30.)), button, none);
            assert_eq!(pan(cx), before + point(-10., 30.), "{button:?}");
        }
    }

    #[gpui::test]
    fn shift_left_drag_pans_from_anywhere_but_a_text_field(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        let pan = |cx: &mut VisualTestContext| wb.read_with(cx, |t, _| t.camera.pan);
        let none = Modifiers::default();
        let shift = Modifiers::shift();
        let by = point(px(40.), px(-25.));
        let drag = |cx: &mut VisualTestContext, from: Point<Pixels>, m: Modifiers| {
            cx.simulate_mouse_down(from, MouseButton::Left, m);
            cx.simulate_mouse_move(from + by, MouseButton::Left, m);
            cx.simulate_mouse_up(from + by, MouseButton::Left, m);
        };
        let body = wb.read_with(cx, |t, _| t.anchors.borrow()[&Anchor::Body(1)].center());
        let pan0 = pan(cx);
        // Plain left-drag over a window stays the window's.
        drag(cx, body, none);
        assert_eq!(pan(cx), pan0);
        // Shift pans over it, and the release is not left armed for a later plain drag.
        drag(cx, body, shift);
        assert_eq!(pan(cx), pan0 + point(40., -25.));
        drag(cx, body, none);
        assert_eq!(pan(cx), pan0 + point(40., -25.));
        // A press in the composer is a text press, not a pan.
        let field = wb.read_with(cx, |t, cx| t.input.read(cx).bounds);
        assert!(field.size.width > px(0.), "composer was painted");
        drag(cx, field.center(), shift);
        assert_eq!(pan(cx), pan0 + point(40., -25.));
    }

    /// Shift is only a pan key on the canvas itself: a shift+click on the bar, the rail or the
    /// Reader's chrome is still a click.
    fn shift_click(cx: &mut VisualTestContext, sel: &'static str) {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let at = cx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel}"))
            .center();
        cx.simulate_mouse_move(at, None, Modifiers::shift());
        cx.simulate_click(at, Modifiers::shift());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn shift_click_reaches_the_bar(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.run_until_parked();
        let z0 = wb.read_with(cx, |t, _| t.camera.zoom);
        shift_click(cx, "bar-ZoomIn");
        assert!(wb.read_with(cx, |t, _| t.camera.zoom) > z0);
    }

    #[gpui::test]
    fn shift_click_works_in_the_reader(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.simulate_keystrokes("r");
        assert_eq!(view_of(&wb, cx), View::Reader);
        shift_click(cx, "rail-Canvas");
        assert_eq!(view_of(&wb, cx), View::Canvas);
    }

    #[gpui::test]
    fn a_closed_path_field_leaves_no_dead_shift_pan_zone(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.simulate_keystrokes("ctrl-n");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let at = wb.read_with(cx, |t, cx| t.path_input.read(cx).bounds);
        assert!(at.size.width > px(0.), "the path field was painted");
        cx.simulate_keystrokes("escape");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert_eq!(
            wb.read_with(cx, |t, cx| t.path_input.read(cx).bounds.size.width),
            px(0.)
        );
    }

    /// The dot stream through real mouse events. What it looks like is not checked here (nor in
    /// the headless shots, which have no pointer): only which dots are lit, and when.
    #[gpui::test]
    fn the_pointer_lights_grid_dots_on_bare_canvas_only(cx: &mut TestAppContext) {
        use std::time::Duration;
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.run_until_parked();
        let none = Modifiers::default();
        let lit = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| t.stream.lit(t.now_ms() / 1e3).len())
        };
        // The stream reads the workbench clock. Pin it, so a slow test run cannot look like a
        // pointer that paused or dots that faded: it moves only where the test says.
        let hold_clock = |cx: &mut VisualTestContext| {
            wb.update(cx, |t, _| t.frozen_ms = Some(0.));
        };
        // A frame at `d` on the clock (and it stays at `d`): the window draws again.
        let frame_at = |cx: &mut VisualTestContext, d: Duration| {
            wb.update(cx, |t, _| t.frozen_ms = Some(d.as_secs_f64() * 1e3));
            cx.update(|w, _| w.refresh());
            cx.run_until_parked();
        };
        let seen =
            |cx: &mut VisualTestContext, at| cx.update(|w, cx| wb.read(cx).stream_point(at, w));
        hold_clock(cx);
        assert_eq!(lit(cx), 0, "nothing at rest");

        // A stroke down the bare canvas left of the main window lights dots behind the pointer.
        let a = point(px(355.), px(640.));
        cx.simulate_mouse_move(a, None, none);
        cx.simulate_mouse_move(a + point(px(0.), px(200.)), None, none);
        frame_at(cx, Duration::from_millis(30));
        assert!(lit(cx) > 0, "dots are lit");

        // Over a window, or on the bottom bar, the stream lets go...
        let body = wb.read_with(cx, |t, _| t.anchors.borrow()[&Anchor::Body(1)].center());
        cx.simulate_mouse_move(body, None, none);
        assert!(seen(cx, body).is_none(), "not over a window");
        assert!(
            seen(cx, point(px(930.), px(955.))).is_none(),
            "not on the bar"
        );
        assert!(seen(cx, a).is_some());
        // ...what was lit fades out, and then no more frames are asked for.
        frame_at(cx, Duration::from_secs(5));
        assert_eq!(lit(cx), 0);
        assert!(!wb.update(cx, |t, _| t.stream.step(t.now_ms() / 1e3)));

        // A click on bare canvas splashes at once; a click on a window does not.
        hold_clock(cx);
        cx.simulate_mouse_down(body, MouseButton::Left, none);
        cx.simulate_mouse_up(body, MouseButton::Left, none);
        assert_eq!(lit(cx), 0);
        cx.simulate_mouse_down(a, MouseButton::Left, none);
        cx.simulate_mouse_up(a, MouseButton::Left, none);
        assert!(lit(cx) > 12, "a splash");

        // World space: zooming about the pointer leaves it on the same grid dot.
        let before = seen(cx, a).unwrap();
        wb.update(cx, |t, cx| t.set_zoom(0.5, point(355., 640.), cx));
        let after = seen(cx, a).unwrap();
        assert!((before.0 - after.0).abs() < 0.01 && (before.1 - after.1).abs() < 0.01);
    }

    fn click(cx: &mut VisualTestContext, at: Point<Pixels>) {
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }

    /// Click the centre of the element with debug selector `sel`.
    fn click_on(cx: &mut VisualTestContext, sel: &'static str) {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let b = cx
            .debug_bounds(sel)
            .unwrap_or_else(|| panic!("{sel} is drawn"));
        click(cx, b.center());
    }

    #[gpui::test]
    fn clicking_a_margin_icon_moves_the_cursor_and_toggles_its_attachment(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        // A margin icon of the main window whose attachment window is showing.
        let (item, at, target) = wb.read_with(cx, |t, _| {
            let anchors = t.anchors.borrow();
            let w = t.scene.windows.iter().find(|w| w.id == 1).unwrap();
            let Body::Thread { items, .. } = &w.body else {
                panic!("a thread")
            };
            anchors
                .iter()
                .find_map(|(a, b)| match *a {
                    Anchor::Icon(1, i, k) => match &items[i] {
                        Item::Assistant { attachments, .. } => {
                            attachments[k].opens.map(|t| (i, b.center(), t))
                        }
                        _ => None,
                    },
                    _ => None,
                })
                .expect("an attachment icon")
        });
        assert!(!wb.read_with(cx, |t, _| t.hidden.contains(&target)));
        click(cx, at);
        wb.read_with(cx, |t, _| {
            assert_eq!(t.cursor, Some((1, item)), "the cursor is on that message");
            assert!(t.hidden.contains(&target), "o on it: its window closed");
        });
        click(cx, at);
        assert!(
            !wb.read_with(cx, |t, _| t.hidden.contains(&target)),
            "and back"
        );
    }

    #[gpui::test]
    fn the_model_picker_opens_by_click_and_key_and_owns_the_keys(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        let before = wb.read_with(cx, |t, _| (t.cursor, t.camera, t.scene.selected));
        // ctrl-m opens it on the main window's composer, on its current model (Opus 5.5).
        cx.simulate_keystrokes("ctrl-m");
        assert_eq!(
            wb.read_with(cx, |t, _| (t.controls.open, t.controls.cursor)),
            (Some((Menu::Model, 1)), 1)
        );
        // j and h belong to the popover now: no canvas key fires.
        cx.simulate_keystrokes("j h");
        wb.read_with(cx, |t, _| {
            assert_eq!((t.cursor, t.camera, t.scene.selected), before);
            assert_eq!(t.controls.cursor, 2);
        });
        cx.simulate_keystrokes("enter");
        wb.read_with(cx, |t, _| {
            assert_eq!(t.controls.open, None);
            assert_eq!(t.controls.model_label(1, "Opus 5.5"), "Sonnet 5.5");
        });
        // By mouse: the label opens it, a row picks.
        click_on(cx, "composer-model");
        assert_eq!(
            wb.read_with(cx, |t, _| t.controls.open),
            Some((Menu::Model, 1))
        );
        click_on(cx, "popover-row-3");
        wb.read_with(cx, |t, cx| {
            assert_eq!(t.controls.open, None);
            assert_eq!(t.controls.model_label(1, "Opus 5.5"), "Haiku 5.5");
            let shown = t.windows[&1].read(cx).composer_ui.clone().unwrap();
            assert_eq!(shown.model, "Haiku 5.5", "the composer shows it");
        });
        // The attach menu: a click outside closes it and does nothing else.
        click_on(cx, "composer-attach");
        assert_eq!(
            wb.read_with(cx, |t, _| t.controls.open),
            Some((Menu::Attach, 1))
        );
        click(cx, point(px(355.), px(700.)));
        assert_eq!(
            wb.read_with(cx, |t, _| (t.controls.open, t.camera)),
            (None, before.1)
        );
    }

    #[gpui::test]
    fn composer_clicks_send_like_enter_and_ui_only_ones_send_nothing(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.run_until_parked();
        sent(&wb, cx);
        click_on(cx, "composer-model");
        click_on(cx, "popover-row-0");
        click_on(cx, "composer-attach");
        click_on(cx, "popover-row-1");
        cx.simulate_keystrokes("escape");
        assert!(sent(&wb, cx).is_empty(), "the popovers sent nothing");
        let win = wb.read_with(cx, |t, _| t.composer_win.unwrap());
        assert_eq!(
            wb.read_with(cx, |t, _| t.controls.model_label(win, "x")),
            "Fable 5.2"
        );
        cx.simulate_keystrokes("enter");
        cx.simulate_input("hi");
        click_on(cx, "composer-send");
        assert_eq!(
            sent(&wb, cx),
            vec![Call::TurnSend {
                node_id: 2,
                prompt: "hi".into(),
                // The picker choice (Fable, row 0) now rides the turn.
                options: clerse_protocol::TurnOptions {
                    model: Some("fable".into()),
                    ..Default::default()
                },
                attachments: vec![],
            }]
        );
    }

    /// Verify A 31: the first click on an unselected branch's bin deletes it (the press used to
    /// select the window, whose bigger tab moved the bin from under the release).
    #[gpui::test]
    fn the_first_click_on_an_unselected_branch_bin_deletes_it(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let made = Call::BranchCreate {
                project_id: 1,
                parent_id: Some(2),
            };
            l.model
                .on_response(&made, Ok(json!(node(3, Some(2), Role::User))));
            l.model.apply(Event::NodeCreated {
                node: node(4, Some(3), Role::Assistant),
            });
            l.model.select(Some(2));
            l.dirty = true;
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(1));
        // The branch mid-screen, clear of the minimap.
        let r = rect_of(&wb, cx, 3);
        wb.update(cx, |t, _| {
            t.glide = None;
            let z = t.camera.zoom;
            t.camera.pan = point(800. - r.x * z, 300. - r.y * z);
        });
        sent(&wb, cx);
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let at = cx.debug_bounds("win-close-frame-3").unwrap().center();
        let none = Modifiers::default();
        cx.simulate_mouse_move(at, None, none);
        cx.simulate_mouse_down(at, MouseButton::Left, none);
        // A frame between press and release, as on screen.
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        cx.simulate_mouse_up(at, MouseButton::Left, none);
        assert!(
            sent(&wb, cx)
                .iter()
                .any(|c| matches!(c, Call::NodeDelete { node_id: 3, .. })),
            "the branch is deleted"
        );
    }

    #[gpui::test]
    fn picked_files_show_as_chips_that_can_be_removed_and_ride_the_send(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.run_until_parked();
        sent(&wb, cx);
        let dir = std::env::temp_dir().join(format!("clerse-chip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        std::fs::write(&a, "one").unwrap();
        std::fs::write(&b, "two").unwrap();
        wb.update_in(cx, |t, w, cx| t.attach_paths(&[a, b], w, cx));
        cx.run_until_parked();
        cx.simulate_resize(gpui::size(px(1601.), px(1000.)));
        assert!(cx.debug_bounds("composer-chip-x-1").is_some(), "two chips");
        click_on(cx, "composer-chip-x-0");
        cx.run_until_parked();
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        let shown = |t: &Workbench, cx: &App| {
            let win = t.composer_win.unwrap();
            t.windows[&win].read(cx).composer_ui.clone().unwrap().chips
        };
        assert_eq!(wb.read_with(cx, shown), ["b.txt"], "one left");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("look");
        click_on(cx, "composer-send");
        let calls = sent(&wb, cx);
        let [Call::TurnSend { attachments, .. }] = &calls[..] else {
            panic!("{calls:?}")
        };
        assert_eq!(
            attachments
                .iter()
                .map(|a| (a.name.as_str(), a.data.as_str()))
                .collect::<Vec<_>>(),
            [("b.txt", "two")]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[gpui::test]
    fn the_attach_menu_arms_a_side_question_that_goes_out_as_aside_ask(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.run_until_parked();
        sent(&wb, cx);
        click_on(cx, "composer-attach");
        click_on(cx, "popover-row-2");
        cx.simulate_input("why?");
        cx.simulate_keystrokes("enter");
        assert_eq!(
            sent(&wb, cx),
            vec![Call::AsideAsk {
                node_id: 2,
                prompt: "why?".into()
            }]
        );
    }

    #[gpui::test]
    fn the_send_button_is_a_stop_square_while_a_turn_runs(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.run_until_parked();
        assert!(cx.debug_bounds("composer-stop").is_none());
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::AssistantDelta {
                node_id: 2,
                text: "wor".into(),
            })),
        );
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        sent(&wb, cx);
        click_on(cx, "composer-stop");
        assert_eq!(sent(&wb, cx), vec![Call::TurnCancel { node_id: Some(2) }]);
    }

    /// A live workbench with window 1's reply (node 2) streaming and the composer open.
    fn busy_live(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.simulate_keystrokes("enter");
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::AssistantDelta {
                node_id: 2,
                text: "wor".into(),
            })),
        );
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        sent(&wb, cx);
        (wb, cx)
    }

    fn turn_ends(wb: &Entity<Workbench>, cx: &mut VisualTestContext, ev: Event) {
        incoming(wb, cx, Incoming::msg(ServerMsg::event(ev)));
    }

    fn done() -> Event {
        Event::Result {
            node_id: 2,
            text: "ok".into(),
            cost_usd: None,
            session_id: None,
            usage: json!(null),
            is_error: false,
            reason: None,
        }
    }

    fn held(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> Vec<String> {
        wb.read_with(cx, |t, _| t.queue.paragraphs(1).to_vec())
    }

    fn box_text(wb: &Entity<Workbench>, cx: &mut VisualTestContext) -> String {
        let input = wb.read_with(cx, |t, _| t.input.clone());
        input.read_with(cx, |i, _| i.content.to_string())
    }

    #[gpui::test]
    fn enter_during_a_turn_holds_and_more_sends_append(cx: &mut TestAppContext) {
        let (wb, cx) = busy_live(cx);
        cx.simulate_input("one");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("two");
        cx.simulate_keystrokes("enter");
        assert_eq!(sent(&wb, cx), vec![], "nothing sent while the turn runs");
        assert_eq!(held(&wb, cx), ["one", "two"]);
        assert_eq!(box_text(&wb, cx), "");
    }

    #[gpui::test]
    fn a_description_and_a_side_question_are_not_held_while_the_turn_runs(cx: &mut TestAppContext) {
        // Review-6 #3: both used to land in the held tray and go out later as a paid turn.
        let (wb, cx) = busy_live(cx);
        wb.update(cx, |t, _| t.live_mut().unwrap().model.arm_description());
        cx.simulate_input("what this chat is");
        cx.simulate_keystrokes("enter");
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::ChatUpdate { description: Some(d), .. }] if d == "what this chat is"),
            "{calls:?}"
        );
        assert!(held(&wb, cx).is_empty());
        // The composer is open again for a side question while the reply still streams.
        cx.simulate_keystrokes("enter");
        wb.update(cx, |t, _| t.live_mut().unwrap().model.arm_btw());
        cx.simulate_input("why?");
        cx.simulate_keystrokes("enter");
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::AsideAsk { prompt, .. }] if prompt == "why?"),
            "{calls:?}"
        );
        assert!(held(&wb, cx).is_empty());
    }

    #[gpui::test]
    fn the_held_text_is_sent_to_the_tail_when_the_turn_is_done(cx: &mut TestAppContext) {
        let (wb, cx) = busy_live(cx);
        cx.simulate_input("one");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("two");
        cx.simulate_keystrokes("enter");
        turn_ends(&wb, cx, done());
        assert_eq!(
            sent(&wb, cx),
            vec![Call::TurnSend {
                node_id: 2,
                prompt: "one\n\ntwo".into(),
                options: Default::default(),
                attachments: vec![],
            }]
        );
        assert!(held(&wb, cx).is_empty());
    }

    /// review-p4: a held message of a chat closed meanwhile is never sent into it (a paid turn
    /// nobody sees); it goes back to that chat's text box.
    /// Both windows fully in view at the camera's target (where a glide ends).
    fn both_in_view(wb: &Entity<Workbench>, cx: &mut VisualTestContext, a: WinId, b: WinId) {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let (w, h) = cx.update(|w, _| size_f(w.viewport_size()));
        let c = chrome::canvas_rect(w, h);
        wb.read_with(cx, |t, _| {
            let cam = t.target_camera();
            for id in [a, b] {
                let r = t
                    .scene
                    .windows
                    .iter()
                    .find(|w| w.id == id)
                    .expect("drawn")
                    .rect;
                let pan = (cam.pan.x, cam.pan.y);
                let d = reveal(r, pan, cam.zoom, c, t.scene.minimap, t.scene.focus);
                assert_eq!(d, (0., 0.), "window {id} at {r:?}, pan {pan:?}");
            }
        });
    }

    /// The camera far away from everything (a manual pan).
    fn pan_away(wb: &Entity<Workbench>, cx: &mut VisualTestContext) {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        wb.update(cx, |t, _| {
            t.glide = None;
            t.camera.pan = point(0., -4000.);
        });
    }

    /// review-p4 rec. 3: `b` shows the new branch with the window it forks from when both fit.
    #[gpui::test]
    fn a_new_branch_is_shown_with_the_window_it_forks_from(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(2400.)));
        pan_away(&wb, cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let made = Call::BranchCreate {
                project_id: 1,
                parent_id: Some(2),
            };
            l.model
                .on_response(&made, Ok(json!(node(3, Some(2), Role::User))));
            l.dirty = true;
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let branch = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
        assert_ne!(branch, 1, "the branch has its own window");
        both_in_view(&wb, cx, 1, branch);
    }

    /// review-p4 rec. 2: a View the user asked for is shown with the selected window.
    #[gpui::test]
    fn a_new_view_is_shown_with_the_selected_window(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        pan_away(&wb, cx);
        let tab = clerse_protocol::ViewTab {
            kind: clerse_protocol::ViewKind::Note,
            title: "n".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some("x".into()),
            media_type: None,
            data: None,
        };
        let view = clerse_protocol::View {
            id: 5,
            project_id: 1,
            node_id: Some(2),
            linked_id: None,
            state: clerse_protocol::ViewState::Open,
            tabs: vec![tab.clone()],
            created_at: 0,
            updated_at: 0,
        };
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.send_all(vec![Call::ViewCreate {
                project_id: 1,
                node_id: Some(2),
                linked_id: None,
                state: clerse_protocol::ViewState::Open,
                tabs: vec![tab],
            }]);
            l.model.apply(Event::ViewUpdated { view });
            l.dirty = true;
        });
        both_in_view(&wb, cx, 1, crate::viewer::view_win(5));
    }

    #[gpui::test]
    fn a_closed_chat_does_not_send_its_held_text(cx: &mut TestAppContext) {
        let (wb, cx) = busy_live(cx);
        cx.simulate_input("held");
        cx.simulate_keystrokes("enter");
        wb.update(cx, |t, _| {
            let mut root = node(1, None, Role::User);
            root.content.off_canvas = true;
            let close = Call::ChatCanvas {
                node_id: 1,
                off_canvas: true,
            };
            t.live_mut()
                .unwrap()
                .model
                .on_response(&close, Ok(json!(root)));
        });
        turn_ends(&wb, cx, done());
        assert_eq!(sent(&wb, cx), vec![]);
        assert!(held(&wb, cx).is_empty());
        let kept = wb.read_with(cx, |t, _| t.drafts.get(&1).cloned());
        assert!(
            kept.as_deref() == Some("held") || box_text(&wb, cx) == "held",
            "{kept:?}"
        );
    }

    #[gpui::test]
    fn up_takes_the_held_text_back_into_the_box(cx: &mut TestAppContext) {
        let (wb, cx) = busy_live(cx);
        cx.simulate_input("one");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("two");
        cx.simulate_keystrokes("enter");
        cx.simulate_keystrokes("up");
        assert_eq!(box_text(&wb, cx), "one two");
        assert!(held(&wb, cx).is_empty());
        turn_ends(&wb, cx, done());
        assert_eq!(sent(&wb, cx), vec![], "edited text is not sent by itself");
    }

    #[gpui::test]
    fn a_failed_turn_returns_the_held_text_and_keeps_what_is_typed(cx: &mut TestAppContext) {
        let (wb, cx) = busy_live(cx);
        cx.simulate_input("held");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("typed");
        turn_ends(
            &wb,
            cx,
            Event::Error {
                node_id: Some(2),
                message: "boom".into(),
                reason: None,
            },
        );
        assert_eq!(sent(&wb, cx), vec![]);
        assert_eq!(box_text(&wb, cx), "held typed");
        assert!(held(&wb, cx).is_empty());
    }

    #[gpui::test]
    fn a_stopped_turn_returns_the_held_text_unsent(cx: &mut TestAppContext) {
        let (wb, cx) = busy_live(cx);
        cx.simulate_input("held");
        cx.simulate_keystrokes("enter");
        // The daemon's cancel ends the turn as an error with the typed reason `cancelled`.
        turn_ends(
            &wb,
            cx,
            Event::Error {
                node_id: Some(2),
                message: "cancelled".into(),
                reason: Some(clerse_protocol::EndReason::Cancelled),
            },
        );
        assert_eq!(sent(&wb, cx), vec![]);
        assert_eq!(box_text(&wb, cx), "held");
    }

    #[gpui::test]
    fn the_tray_shows_held_lines_and_its_buttons_edit_and_clear(cx: &mut TestAppContext) {
        let (wb, cx) = busy_live(cx);
        assert!(cx.debug_bounds("queue-edit").is_none());
        cx.simulate_input("one");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("two");
        cx.simulate_keystrokes("enter");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        click_on(cx, "queue-edit");
        assert_eq!(box_text(&wb, cx), "one two");
        assert!(held(&wb, cx).is_empty());
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert!(
            wb.read_with(cx, |t, cx| t.windows[&1].read(cx).queue.is_empty()),
            "tray is gone"
        );
        cx.simulate_input("x");
        cx.simulate_keystrokes("enter");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        click_on(cx, "queue-clear");
        assert!(held(&wb, cx).is_empty());
        turn_ends(&wb, cx, done());
        assert_eq!(sent(&wb, cx), vec![], "a cleared message is never sent");
    }

    #[gpui::test]
    fn bottom_bar_and_minimap_clicks(cx: &mut TestAppContext) {
        let (wb, cx) = open(fixtures::load("canvas-1").unwrap(), cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        cx.run_until_parked();
        let rest = wb.read_with(cx, |t, _| t.camera);
        cx.simulate_keystrokes("- -");
        click_on(cx, "bar-ZoomReset");
        assert_eq!(wb.read_with(cx, |t, _| t.camera.zoom), 1., "the % resets");
        cx.simulate_keystrokes("h h");
        click_on(cx, "bar-Tidy");
        assert_eq!(wb.read_with(cx, |t, _| t.camera), rest, "Tidy refits");
        // A press on the map centres the canvas there; the dash hides the map.
        let c = chrome::canvas_rect(1600., 1000.);
        let at = point(px(c.x + c.w - 150.), px(c.y + c.h - 60.));
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
        let want = chrome::minimap_pan(c, 1., (c.x + c.w - 150., c.y + c.h - 60.));
        assert_eq!(
            wb.read_with(cx, |t, _| (t.camera.pan.x, t.camera.pan.y)),
            want
        );
        click_on(cx, "minimap-hide");
        assert!(!wb.read_with(cx, |t, _| t.scene.minimap));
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
            ..Default::default()
        };
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([p])),
        );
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
        Incoming::msg(ServerMsg::event(Event::ControlRequest(PermissionRequest {
            request_id: id.into(),
            project_id: project,
            node_id: 2,
            tool_name: "Bash".into(),
            input: json!({"command": "ls"}),
            description: None,
            decision_reason: None,
            deadline_ms: 0,
            tool_use_id: None,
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

    /// A live chat with one pinned file (a Viewer window), drawn.
    fn open_with_viewer(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
        let (wb, cx) = open_live(cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.ui.pinned_files.push(crate::derive::PinnedFile {
                path: "/w/a.txt".into(),
                lines: vec!["one".into()],
            });
            l.dirty = true;
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        (wb, cx)
    }

    fn rect_of(
        wb: &Entity<Workbench>,
        cx: &mut VisualTestContext,
        id: WinId,
    ) -> crate::scene::Rect {
        wb.read_with(cx, |t, _| {
            t.scene.windows.iter().find(|w| w.id == id).unwrap().rect
        })
    }

    #[gpui::test]
    fn dragging_a_viewer_tab_moves_it_and_tidy_puts_it_back(cx: &mut TestAppContext) {
        let (wb, cx) = open_with_viewer(cx);
        let id = crate::derive::pinned_win(0);
        let before = rect_of(&wb, cx, id);
        let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
        let grab = cx
            .debug_bounds(Box::leak(format!("win-{id}").into_boxed_str()))
            .unwrap()
            .origin
            + point(px(20.), px(8.));
        let m = Modifiers::default();
        cx.simulate_mouse_move(grab, None, m);
        cx.simulate_mouse_down(grab, MouseButton::Left, m);
        cx.simulate_mouse_move(grab + point(px(60.), px(-40.)), Some(MouseButton::Left), m);
        cx.simulate_mouse_up(grab + point(px(60.), px(-40.)), MouseButton::Left, m);
        cx.run_until_parked();
        let after = rect_of(&wb, cx, id);
        assert!(
            (after.x - (before.x + 60. / zoom)).abs() < 0.01,
            "{before:?} {after:?}"
        );
        assert!((after.y - (before.y - 40. / zoom)).abs() < 0.01);
        assert_eq!((after.w, after.h), (before.w, before.h));
        // The chat did not move, and the camera did not pan.
        click_on(cx, "bar-Tidy");
        assert_eq!(rect_of(&wb, cx, id), before, "Tidy clears the override");
        wb.read_with(cx, |t, _| {
            assert!(t.live_ref().unwrap().ui.win_pos.is_empty())
        });
    }

    /// V010 §2: the crumb's chat title opens the chat list; arrows + Enter pick a chat, Esc
    /// closes it, a double click renames instead.
    #[gpui::test]
    fn the_crumb_title_opens_the_chat_switcher(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
                l.model.apply(Event::NodeCreated { node: n });
            }
            l.model.select(Some(2));
            l.dirty = true;
        });
        click_on(cx, "crumb-thread");
        assert_eq!(
            wb.read_with(cx, |t, _| t.switcher),
            Some(0),
            "on the current chat"
        );
        let rows = wb.read_with(cx, |t, _| super::super::switcher::rows(&t.scene));
        assert_eq!(rows.len(), 2, "{rows:?}");
        cx.simulate_keystrokes("down");
        assert_eq!(wb.read_with(cx, |t, _| t.switcher), Some(1));
        cx.simulate_keystrokes("enter");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        wb.read_with(cx, |t, _| {
            assert_eq!(t.switcher, None);
            // Its newest reply, where a prompt continues it (not turn 1, which forks).
            assert_eq!(t.scene.selected, Some(3), "the second chat's window");
            assert_eq!(
                t.live_ref().unwrap().model.selected,
                Some(4),
                "the second chat's tip is selected"
            );
        });
        click_on(cx, "crumb-thread");
        cx.simulate_keystrokes("escape");
        assert_eq!(wb.read_with(cx, |t, _| t.switcher), None);
        // The second click tells itself from a new click by the workbench clock: pin it, so a
        // slow run does not stretch the double click past DOUBLE_CLICK_MS.
        wb.update(cx, |t, _| t.frozen_ms = Some(0.));
        let at = cx.debug_bounds("crumb-thread").unwrap().center();
        double_click(cx, at);
        wb.read_with(cx, |t, _| {
            assert_eq!(t.switcher, None);
            assert!(t.renaming.is_some(), "a double click renames the chat");
        });
    }

    /// Verify A item 3: with another chat's window drawn under the crumb, a click on the title
    /// opens the list on the current chat; the window under it never sees the press.
    #[gpui::test]
    fn the_crumb_owns_its_clicks_over_a_window_under_it(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
                l.model.apply(Event::NodeCreated { node: n });
            }
            l.model.select(Some(4));
            l.dirty = true;
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        // Put chat 1's window right under the crumb title.
        let at = cx.debug_bounds("crumb-thread").unwrap().center();
        let r = rect_of(&wb, cx, 1);
        wb.update(cx, |t, _| {
            t.glide = None;
            let z = t.camera.zoom;
            t.camera.pan = point(
                f32::from(at.x) - (r.x + r.w / 2.) * z,
                f32::from(at.y) - (r.y + r.h / 2.) * z,
            );
        });
        click_on(cx, "crumb-thread");
        wb.read_with(cx, |t, _| {
            assert_eq!(
                t.live_ref().unwrap().model.selected,
                Some(4),
                "chat 2 stays"
            );
            assert_eq!(t.switcher, Some(1), "the list ticks chat 2");
        });
    }

    /// Verify C: a turn's status ("streaming…", "new branch #n") shows only in its own window,
    /// not in the composer of the chat it forks from.
    #[gpui::test]
    fn a_turn_status_shows_only_in_its_own_window(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        let status_of = |cx: &mut VisualTestContext, id: WinId| {
            cx.update(|w, _| w.refresh());
            cx.run_until_parked();
            wb.read_with(cx, |t, cx| {
                t.windows[&id].read(cx).status.clone().map(|(s, _)| s)
            })
        };
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let made = Call::BranchCreate {
                project_id: 1,
                parent_id: Some(2),
            };
            l.model
                .on_response(&made, Ok(json!(node(3, Some(2), Role::User))));
            l.dirty = true;
        });
        assert_eq!(
            status_of(cx, 3).as_deref(),
            Some("new branch #3 — type a prompt, Enter sends")
        );
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.select(Some(2));
            l.dirty = true;
        });
        assert_eq!(status_of(cx, 1), None, "the main chat's composer");
        // A status not pinned to a node shows in whichever window has the composer.
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.status = "message copied".into();
            l.dirty = true;
        });
        assert_eq!(status_of(cx, 1).as_deref(), Some("message copied"));
    }

    /// V010 §2, §3, §6: a chat's x closes it (off the canvas, no confirm) and a branch's bin
    /// deletes it; `u` takes each back.
    #[gpui::test]
    fn the_x_closes_a_chat_and_the_bin_deletes_a_branch_and_u_takes_them_back(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx) = open_live(cx);
        let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
        sent(&wb, cx);
        let close = |cx: &mut VisualTestContext, id: WinId| {
            wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Close(id), w, cx));
            cx.run_until_parked();
        };
        close(cx, chat);
        let node = chat as NodeId;
        assert_eq!(
            sent(&wb, cx),
            [Call::ChatCanvas {
                node_id: node,
                off_canvas: true
            }]
        );
        cx.simulate_keystrokes("escape u");
        assert_eq!(
            sent(&wb, cx),
            [Call::ChatCanvas {
                node_id: node,
                off_canvas: false
            }]
        );
        // A branch: its head is not a root.
        let branch = wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            l.model
                .nodes
                .iter()
                .find(|n| n.parent_id.is_some())
                .unwrap()
                .id
        });
        close(cx, branch as WinId);
        assert_eq!(sent(&wb, cx), [Call::NodeDelete { node_id: branch }]);
        cx.simulate_keystrokes("u");
        assert_eq!(sent(&wb, cx), [Call::NodeRestore { node_id: branch }]);
    }

    /// V010 §1, §3: a drag is saved to the workspace's layout (`canvas.set`) and `u` / `ctrl-r`
    /// take the move back and do it again.
    #[gpui::test]
    fn a_window_move_is_saved_and_undone_with_u(cx: &mut TestAppContext) {
        let (wb, cx) = open_with_tabs(cx);
        let id = crate::viewer::view_win(1);
        let before = rect_of(&wb, cx, id);
        sent(&wb, cx);
        let grab = cx
            .debug_bounds(Box::leak(format!("win-{id}").into_boxed_str()))
            .unwrap()
            .origin
            + point(px(20.), px(8.));
        let m = Modifiers::default();
        cx.simulate_mouse_move(grab, None, m);
        cx.simulate_mouse_down(grab, MouseButton::Left, m);
        cx.simulate_mouse_move(grab + point(px(60.), px(-40.)), Some(MouseButton::Left), m);
        cx.simulate_mouse_up(grab + point(px(60.), px(-40.)), MouseButton::Left, m);
        cx.run_until_parked();
        let moved = rect_of(&wb, cx, id);
        assert_ne!(moved, before);
        let saved = |c: &[Call]| {
            c.iter().any(|c| {
                matches!(c, Call::CanvasSet { layout, .. }
                    if layout.windows.iter().any(|p| p.kind == clerse_protocol::WindowKind::View && p.id == 1))
            })
        };
        assert!(saved(&sent(&wb, cx)), "the move was saved");
        wb.read_with(cx, |t, _| {
            assert!(
                t.live_ref().unwrap().ui.win_pos.is_empty(),
                "now a saved placement"
            )
        });
        cx.simulate_keystrokes("escape u");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert_eq!(rect_of(&wb, cx, id), before, "u put it back");
        assert!(!saved(&sent(&wb, cx)), "the layout before is saved again");
        cx.simulate_keystrokes("ctrl-r");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert_eq!(rect_of(&wb, cx, id), moved, "ctrl-r moves it again");
    }

    fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let m = Modifiers::default();
        cx.simulate_mouse_move(at, None, m);
        for click_count in [1, 2] {
            cx.simulate_event(gpui::MouseDownEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: m,
                click_count,
                first_mouse: false,
            });
            cx.simulate_event(gpui::MouseUpEvent {
                button: MouseButton::Left,
                position: at,
                modifiers: m,
                click_count,
            });
        }
        cx.run_until_parked();
    }

    #[gpui::test]
    fn double_clicking_a_viewer_title_renames_it(cx: &mut TestAppContext) {
        let (wb, cx) = open_with_viewer(cx);
        let id = crate::derive::pinned_win(0);
        let title = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| {
                t.scene
                    .windows
                    .iter()
                    .find(|w| w.id == id)
                    .unwrap()
                    .title
                    .clone()
            })
        };
        let old = title(cx);
        let at = |cx: &mut VisualTestContext| {
            cx.update(|w, _| w.refresh());
            cx.run_until_parked();
            cx.debug_bounds("win-title")
                .expect("the title is drawn")
                .center()
        };
        let p = at(cx);
        double_click(cx, p);
        assert!(
            wb.read_with(cx, |t, _| t.renaming.is_some()),
            "the field opens"
        );
        assert!(
            cx.debug_bounds(Box::leak(format!("rename-{id}").into_boxed_str()))
                .is_some()
        );
        // The text is selected: typing replaces it. Esc cancels.
        cx.simulate_input("Esc me");
        cx.simulate_keystrokes("escape");
        assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
        assert_eq!(title(cx), old, "Esc keeps the old name");
        // Again: Enter saves.
        let p = at(cx);
        double_click(cx, p);
        cx.simulate_input("Spec notes");
        cx.simulate_keystrokes("enter");
        assert_eq!(title(cx), "Spec notes");
        // Again, blank, then a click away: the name stays.
        let p = at(cx);
        double_click(cx, p);
        cx.simulate_keystrokes("backspace");
        click(cx, point(px(5.), px(700.)));
        assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
        assert_eq!(title(cx), "Spec notes", "blank keeps the old name");
    }

    #[gpui::test]
    fn a_chat_is_renamed_by_double_click_or_e_and_the_name_goes_to_the_daemon(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx) = open_live(cx);
        sent(&wb, cx);
        let rename = |root: i64, t: &str| Call::ChatUpdate {
            node_id: root,
            title: Some(t.into()),
            description: None,
            by: clerse_protocol::Author::Owner,
            starred: None,
            collection: None,
            state: None,
        };
        // Double click on the chat's title.
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let p = cx.debug_bounds("win-title").expect("title").center();
        double_click(cx, p);
        assert!(wb.read_with(cx, |t, _| t.renaming.is_some()), "field opens");
        cx.simulate_input("Parser work");
        cx.simulate_keystrokes("enter");
        assert_eq!(sent(&wb, cx), vec![rename(1, "Parser work")]);
        // `e` opens the same field for the selected chat; Esc leaves it alone.
        cx.simulate_keystrokes("e");
        assert!(wb.read_with(cx, |t, _| t.renaming.is_some()), "e opens it");
        cx.simulate_input("Other");
        cx.simulate_keystrokes("escape");
        assert!(sent(&wb, cx).is_empty());
        cx.simulate_keystrokes("e");
        cx.simulate_input("Second name");
        cx.simulate_keystrokes("enter");
        assert_eq!(sent(&wb, cx), vec![rename(1, "Second name")]);
    }

    #[gpui::test]
    fn typing_in_the_rename_field_never_reaches_the_model(cx: &mut TestAppContext) {
        let (wb, cx) = open_with_viewer(cx);
        incoming(&wb, cx, request("r1", 1));
        sent(&wb, cx);
        let id = crate::derive::pinned_win(0);
        let state = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| {
                let m = &t.live_ref().unwrap().model;
                (m.mode, m.view)
            })
        };
        let before = state(&wb, cx);
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let p = cx.debug_bounds("win-title").unwrap().center();
        double_click(cx, p);
        assert!(wb.read_with(cx, |t, _| t.renaming.is_some()));
        // y answers a request, f forks, r opens the Reader, i enters Insert.
        cx.simulate_input("fry i");
        assert!(sent(&wb, cx).is_empty(), "no Call from typing a name");
        assert_eq!(state(&wb, cx), before, "mode and view unchanged");
        cx.simulate_keystrokes("enter");
        let title = wb.read_with(cx, |t, _| {
            t.scene
                .windows
                .iter()
                .find(|w| w.id == id)
                .unwrap()
                .title
                .clone()
        });
        assert_eq!(title, "fry i");
    }

    /// A Viewer with its title field open (double click); the field's selector bounds.
    fn open_field(
        cx: &mut TestAppContext,
    ) -> (
        Entity<Workbench>,
        &mut VisualTestContext,
        WinId,
        gpui::Bounds<Pixels>,
    ) {
        let (wb, cx) = open_with_viewer(cx);
        let id = crate::derive::pinned_win(0);
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let p = cx.debug_bounds("win-title").unwrap().center();
        double_click(cx, p);
        assert!(wb.read_with(cx, |t, _| t.renaming.is_some()));
        let b = cx
            .debug_bounds(Box::leak(format!("rename-{id}").into_boxed_str()))
            .unwrap();
        (wb, cx, id, b)
    }

    fn title_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: WinId) -> String {
        wb.read_with(cx, |t, _| {
            t.scene
                .windows
                .iter()
                .find(|w| w.id == id)
                .unwrap()
                .title
                .clone()
        })
    }

    #[gpui::test]
    fn pressing_inside_the_field_after_a_double_click_does_not_drag_the_window(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx, id, b) = open_field(cx);
        assert!(
            wb.read_with(cx, |t, _| t.win_drag.is_none()
                && !t.live_ref().unwrap().ui.focus),
            "no drag armed, no focus mode"
        );
        let before = rect_of(&wb, cx, id);
        let m = Modifiers::default();
        let at = b.center();
        cx.simulate_mouse_down(at, MouseButton::Left, m);
        cx.simulate_mouse_move(at + point(px(60.), px(-40.)), Some(MouseButton::Left), m);
        cx.simulate_mouse_up(at + point(px(60.), px(-40.)), MouseButton::Left, m);
        cx.run_until_parked();
        assert_eq!(rect_of(&wb, cx, id), before, "the Viewer did not move");
    }

    #[gpui::test]
    fn a_name_typed_then_a_click_away_is_saved(cx: &mut TestAppContext) {
        let (wb, cx, id, _) = open_field(cx);
        cx.simulate_input("Kept");
        click(cx, point(px(5.), px(700.)));
        assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
        assert_eq!(title_of(&wb, cx, id), "Kept", "a click away saves");
    }

    #[gpui::test]
    fn losing_focus_saves_the_name(cx: &mut TestAppContext) {
        let (wb, cx, id, _) = open_field(cx);
        cx.simulate_input("Blurred");
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        assert!(
            wb.read_with(cx, |t, _| t.renaming.is_some()),
            "activating the window keeps the field"
        );
        wb.update_in(cx, |t, w, _| w.focus(&t.focus));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
        assert_eq!(title_of(&wb, cx, id), "Blurred");
    }

    #[gpui::test]
    fn the_field_padding_is_inside_the_field_and_shift_press_in_it_does_not_pan(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx, _, b) = open_field(cx);
        let pad = b.origin + point(px(-3.), b.size.height / 2.);
        click(cx, pad);
        assert!(
            wb.read_with(cx, |t, _| t.renaming.is_some()),
            "a press on the padding keeps it open"
        );
        let shift = Modifiers::shift();
        cx.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: b.center(),
            modifiers: shift,
            click_count: 1,
            first_mouse: false,
        });
        assert!(
            wb.read_with(cx, |t, _| t.drag.is_none() && t.renaming.is_some()),
            "no pan starts in the field"
        );
        // Shift-press on bare canvas saves it (the pan starts too).
        cx.simulate_event(gpui::MouseDownEvent {
            button: MouseButton::Left,
            position: point(px(5.), px(700.)),
            modifiers: shift,
            click_count: 1,
            first_mouse: false,
        });
        assert!(wb.read_with(cx, |t, _| t.renaming.is_none()));
    }

    #[gpui::test]
    fn a_daemon_message_does_not_steal_focus_from_the_field_in_insert(cx: &mut TestAppContext) {
        let (wb, cx) = open_with_viewer(cx);
        cx.simulate_keystrokes("i");
        assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode == Mode::Insert));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let p = cx.debug_bounds("win-title").unwrap().center();
        double_click(cx, p);
        assert!(wb.read_with(cx, |t, _| t.renaming.is_some()));
        // (Blur only fires in an active window.)
        cx.update(|w, _| w.activate_window());
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::AssistantDelta {
                node_id: 2,
                text: "x".into(),
            })),
        );
        let field_focused = wb.update_in(cx, |t, w, cx| {
            t.renaming
                .as_ref()
                .is_some_and(|f| f.input.read(cx).focus.is_focused(w))
        });
        assert!(field_focused, "the field keeps the focus");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert!(
            wb.read_with(cx, |t, _| t.renaming.is_some()),
            "the field stays open"
        );
        cx.simulate_keystrokes("enter");
        let in_composer = wb.update_in(cx, |t, w, cx| t.input.read(cx).focus.is_focused(w));
        assert!(in_composer, "focus returns to the composer in Insert");
    }

    #[gpui::test]
    fn a_viewers_minus_shrinks_it_to_its_tab_and_its_tab_or_plus_restores_it(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx) = open_with_viewer(cx);
        let id = crate::derive::pinned_win(0);
        let before = rect_of(&wb, cx, id);
        let zoom = wb.read_with(cx, |t, _| t.camera.zoom);
        let b = cx
            .debug_bounds(Box::leak(format!("win-{id}").into_boxed_str()))
            .unwrap();
        // The `-` sits 28.5 px in from the right edge, mid-tab (design px).
        click(
            cx,
            b.origin + point(b.size.width - px(28.5 * zoom), px(15.5 * zoom)),
        );
        let folded = rect_of(&wb, cx, id);
        let is_folded = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| {
                t.scene.windows.iter().find(|w| w.id == id).unwrap().folded
            })
        };
        assert!(is_folded(cx));
        // Tour v3: just its tab (no full-width empty base).
        assert_eq!((folded.x, folded.y), (before.x, before.y));
        assert_eq!(
            (folded.w, folded.h),
            (
                clerse_theme::tokens::MIN_VIEW_W,
                clerse_theme::tokens::FOLD_TAB
            )
        );
        // Folded: a click on its tab restores the derived rect.
        click(cx, b.origin + point(px(20. * zoom), px(8. * zoom)));
        assert!(!is_folded(cx));
        assert_eq!(rect_of(&wb, cx, id), before);
        // Its + beside the tab restores it too (a pinned file has no close).
        click(
            cx,
            b.origin + point(b.size.width - px(28.5 * zoom), px(15.5 * zoom)),
        );
        assert!(is_folded(cx));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert!(cx.debug_bounds("min-close").is_none());
        let plus = cx
            .debug_bounds("min-restore")
            .expect("restore drawn")
            .center();
        click(cx, plus);
        assert!(!is_folded(cx));
    }

    /// Read mode: a View's chain links to the thread being read (the canvas scene is not
    /// refreshed while reading, so "closest window" there is stale or missing).
    #[gpui::test]
    fn in_read_mode_a_views_chain_links_to_the_read_chat(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_keystrokes("r");
        sent(&wb, cx);
        // Made after read mode began: not in the canvas scene.
        let tab = clerse_protocol::ViewTab {
            kind: clerse_protocol::ViewKind::Note,
            title: "n".into(),
            node_id: None,
            tool_use_id: None,
            path: None,
            text: Some("x".into()),
            media_type: None,
            data: None,
        };
        view_answer(&wb, cx, a_view(9, vec![tab]));
        wb.update(cx, |t, cx| t.toggle_link(crate::viewer::view_win(9), cx));
        let calls = sent(&wb, cx);
        assert!(
            matches!(
                &calls[..],
                [Call::ViewUpdate {
                    view_id: 9,
                    linked_id: Some(1),
                    ..
                }]
            ),
            "{calls:?}"
        );
    }

    /// The daemon's answer to a View call, as the model applies it.
    fn view_answer(wb: &Entity<Workbench>, cx: &mut VisualTestContext, v: clerse_protocol::View) {
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            l.model.apply(Event::ViewUpdated { view: v });
            l.dirty = true;
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    }

    fn a_view(id: i64, tabs: Vec<clerse_protocol::ViewTab>) -> clerse_protocol::View {
        clerse_protocol::View {
            id,
            project_id: 1,
            node_id: Some(2),
            linked_id: None,
            state: clerse_protocol::ViewState::Open,
            tabs,
            created_at: 0,
            updated_at: 0,
        }
    }

    /// The tab for tool `t` of node 2.
    fn tool_tab(
        wb: &Entity<Workbench>,
        cx: &mut VisualTestContext,
        t: usize,
    ) -> clerse_protocol::ViewTab {
        wb.read_with(cx, |w, _| {
            let m = &w.live_ref().unwrap().model;
            crate::viewer::tab_for_tool(&m.nodes[m.index_of(2).unwrap()], t).unwrap()
        })
    }

    /// A live chat whose node 2 has two tools (a Read and a Bash) in one View (id 1).
    fn open_with_tabs(cx: &mut TestAppContext) -> (Entity<Workbench>, &mut VisualTestContext) {
        let (wb, cx) = open_live(cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let call = |id: &str, name: &str, key: &str, v: &str| clerse_protocol::ToolCall {
                id: id.into(),
                name: name.into(),
                input: json!({ key: v }),
                result: Some("out".into()),
                is_error: false,
                ..Default::default()
            };
            let n = l.model.nodes.iter_mut().find(|n| n.id == 2).unwrap();
            n.content.tools = vec![
                call("a", "Read", "file_path", "/w/a.rs"),
                call("b", "Bash", "command", "ls"),
            ];
            l.dirty = true;
        });
        let tabs = vec![tool_tab(&wb, cx, 0), tool_tab(&wb, cx, 1)];
        view_answer(&wb, cx, a_view(1, tabs));
        (wb, cx)
    }

    #[gpui::test]
    fn a_minimised_view_is_its_tab_with_restore_and_close(cx: &mut TestAppContext) {
        let (wb, cx) = open_with_tabs(cx);
        let tabs = vec![tool_tab(&wb, cx, 0), tool_tab(&wb, cx, 1)];
        let mut v = a_view(1, tabs);
        v.state = clerse_protocol::ViewState::Minimised;
        view_answer(&wb, cx, v);
        let r = rect_of(&wb, cx, crate::viewer::view_win(1));
        assert_eq!(
            (r.w, r.h),
            (
                clerse_theme::tokens::MIN_VIEW_W,
                clerse_theme::tokens::FOLD_TAB
            )
        );
        sent(&wb, cx);
        click_on(cx, "min-close");
        let calls = sent(&wb, cx);
        assert!(
            calls.iter().any(|c| matches!(
                c,
                Call::ViewUpdate {
                    view_id: 1,
                    state: Some(clerse_protocol::ViewState::Closed),
                    ..
                }
            )),
            "{calls:?}"
        );
    }

    #[gpui::test]
    fn a_view_draws_its_tabs_and_a_chip_shows_one(cx: &mut TestAppContext) {
        let (wb, cx) = open_with_tabs(cx);
        let v = crate::viewer::view_win(1);
        let viewer = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| {
                let vs: Vec<_> = t
                    .scene
                    .windows
                    .iter()
                    .filter(|w| w.kind != crate::scene::WinKind::Thread)
                    .collect();
                assert_eq!(vs.len(), 1, "one window, not two");
                let links: Vec<_> = t.scene.links.iter().filter(|l| l.to_win == v).collect();
                assert_eq!(links.len(), 2, "each tab keeps its chat link");
                (
                    vs[0].kind,
                    vs[0].tabs.iter().map(|t| t.active).collect::<Vec<_>>(),
                )
            })
        };
        use crate::scene::WinKind;
        assert_eq!(viewer(cx), (WinKind::File, vec![true, false]));
        let b = crate::viewer::tab_id(1, 1);
        click_on(cx, Box::leak(format!("viewer-tab-{b}").into_boxed_str()));
        assert_eq!(viewer(cx), (WinKind::Terminal, vec![false, true]));
    }

    /// V010 §4: a tab torn out onto bare canvas becomes a View of its own (placed where it was
    /// dropped once the daemon made it); dropped onto another View it moves there, and a View
    /// left empty is deleted. Rewritten from run 6's UI-only tab_home test: tabs are daemon data.
    #[gpui::test]
    fn a_tab_dragged_out_of_a_view_tears_off_and_dropped_on_one_moves_back(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx) = open_with_tabs(cx);
        sent(&wb, cx);
        let drag = |cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>| {
            let m = Modifiers::default();
            cx.simulate_mouse_move(from, None, m);
            cx.simulate_mouse_down(from, MouseButton::Left, m);
            cx.simulate_mouse_move(to, Some(MouseButton::Left), m);
            cx.simulate_mouse_up(to, MouseButton::Left, m);
            cx.run_until_parked();
        };
        let b = crate::viewer::tab_id(1, 1);
        let from = cx
            .debug_bounds(Box::leak(format!("viewer-tab-{b}").into_boxed_str()))
            .unwrap()
            .center();
        let to = point(from.x - px(300.), from.y + px(250.));
        let (zoom, pan) = wb.read_with(cx, |t, _| (t.camera.zoom, t.camera.pan));
        drag(cx, from, to);
        let calls = sent(&wb, cx);
        let (ta, tb) = (tool_tab(&wb, cx, 0), tool_tab(&wb, cx, 1));
        assert!(
            matches!(&calls[..], [Call::ViewCreate { tabs, .. }, Call::ViewUpdate { view_id: 1, tabs: Some(rest), .. }]
                if *tabs == vec![tb.clone()] && *rest == vec![ta.clone()]),
            "{calls:?}"
        );
        // The daemon answers: View 2 holds b, View 1 keeps a; View 2 lands at the drop point.
        view_answer(&wb, cx, a_view(1, vec![ta.clone()]));
        view_answer(&wb, cx, a_view(2, vec![tb.clone()]));
        let r = rect_of(&wb, cx, crate::viewer::view_win(2));
        assert!(
            (r.x - ((f32::from(to.x) - pan.x) / zoom - 20.)).abs() < 0.01,
            "{r:?}"
        );
        assert!((r.y - ((f32::from(to.y) - pan.y) / zoom - 8.)).abs() < 0.01);
        let calls = sent(&wb, cx);
        assert!(matches!(&calls[..], [Call::CanvasSet { .. }]), "{calls:?}");
        // Drop View 2's tab onto View 1: it moves there and View 2 goes.
        let on_1 = cx
            .debug_bounds(Box::leak(
                format!("win-{}", crate::viewer::view_win(1)).into_boxed_str(),
            ))
            .unwrap()
            .center();
        wb.update(cx, |t, cx| {
            t.drop_tab(crate::viewer::tab_id(2, 0), on_1, cx)
        });
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::ViewUpdate { view_id: 1, tabs: Some(t), .. }, Call::ViewDelete { view_id: 2 }]
                if *t == vec![ta, tb]),
            "{calls:?}"
        );
    }

    #[gpui::test]
    fn unpinning_a_file_drops_its_title(cx: &mut TestAppContext) {
        let (wb, cx) = open_with_tabs(cx);
        wb.update(cx, |t, cx| {
            let l = t.live_ref().unwrap();
            let (&at, _) = l.node_of_item.iter().find(|(_, n)| **n == 2).unwrap();
            t.cursor = Some(at);
            t.pin_file(cx);
            let l = t.live_mut().unwrap();
            assert_eq!(l.ui.pinned_files.len(), 1, "pinned");
            let path = l.ui.pinned_files[0].path.clone();
            l.ui.titles
                .insert(crate::derive::TitleKey::File(path), "Spec".into());
            t.pin_file(cx);
            let l = t.live_ref().unwrap();
            assert!(l.ui.pinned_files.is_empty(), "unpinned");
            assert!(l.ui.titles.is_empty(), "its name went with it");
        });
    }

    /// V010 §4 "Link": the chain is the only control. Hovering an unlinked View's chain draws a
    /// dashed preview from the closest chat; a click links it there (one solid line), a second
    /// click unlinks it.
    #[gpui::test]
    fn the_chain_previews_links_to_the_closest_chat_and_unlinks(cx: &mut TestAppContext) {
        use crate::scene::LinkKind;
        let (wb, cx) = open_with_tabs(cx);
        let v = crate::viewer::view_win(1);
        let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
        let kinds = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| {
                let mut k: Vec<_> = t
                    .scene
                    .links
                    .iter()
                    .filter(|l| l.to_win == v)
                    .map(|l| (l.kind, l.from_win))
                    .collect();
                k.dedup();
                k
            })
        };
        assert_eq!(
            kinds(cx),
            [(LinkKind::Attachment, chat)],
            "unlinked: dotted to its message"
        );
        wb.update_in(cx, |t, w, cx| {
            t.win_event(WinEvent::LinkHover(v, true), w, cx)
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert!(
            kinds(cx).contains(&(LinkKind::Preview, chat)),
            "{:?}",
            kinds(cx)
        );
        sent(&wb, cx);
        click_on(cx, "win-link");
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::ViewUpdate { view_id: 1, linked_id: Some(n), .. }] if *n == chat as i64),
            "{calls:?}"
        );
        let mut linked = a_view(1, vec![tool_tab(&wb, cx, 0), tool_tab(&wb, cx, 1)]);
        linked.linked_id = Some(chat as i64);
        view_answer(&wb, cx, linked);
        assert_eq!(
            kinds(cx),
            [(LinkKind::ViewLinked, chat)],
            "one solid line, no preview"
        );
        wb.read_with(cx, |t, _| {
            assert!(t.scene.windows.iter().any(|w| w.id == v && w.linked))
        });
        click_on(cx, "win-link");
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::ViewUpdate { unlink: true, .. }]),
            "{calls:?}"
        );
    }

    /// Verify B v4: the Tile tooltip opens below the panel's head row, clear of its x.
    #[gpui::test]
    fn the_tile_tooltip_does_not_cover_the_views_panel_close(cx: &mut TestAppContext) {
        let (_wb, cx) = open_live(cx);
        cx.simulate_keystrokes("a");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let tile = cx.debug_bounds("views-tile").expect("the panel is drawn");
        let close = cx.debug_bounds("views-close").unwrap();
        // The pointer at the top of the button, the worst case.
        let at = point(tile.center().x, tile.origin.y + px(1.));
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(1000));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let tip = cx.debug_bounds("text-tip").expect("the tooltip shows");
        assert!(
            tip.origin.y >= close.origin.y + close.size.height,
            "{tip:?} under {close:?}"
        );
    }

    /// V010 §4: `a` opens the Views panel left of the chat; it lists closed Views too and a
    /// row's click opens one again (undoable); its x closes the panel.
    #[gpui::test]
    fn the_views_panel_lists_a_closed_view_and_a_click_opens_it(cx: &mut TestAppContext) {
        let (wb, cx) = open_with_tabs(cx);
        let mut closed = a_view(1, vec![tool_tab(&wb, cx, 0), tool_tab(&wb, cx, 1)]);
        closed.state = clerse_protocol::ViewState::Closed;
        view_answer(&wb, cx, closed);
        sent(&wb, cx);
        cx.simulate_keystrokes("a");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let panel = cx.debug_bounds("views-panel").expect("the panel is drawn");
        let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
        let chat_x = cx
            .debug_bounds(Box::leak(format!("win-{chat}").into_boxed_str()))
            .unwrap()
            .origin
            .x;
        assert!(
            panel.origin.x + panel.size.width <= chat_x,
            "left of the chat"
        );
        click_on(cx, "views-row-0");
        let calls = sent(&wb, cx);
        assert!(
            matches!(
                &calls[..],
                [Call::ViewUpdate {
                    view_id: 1,
                    state: Some(clerse_protocol::ViewState::Open),
                    ..
                }]
            ),
            "{calls:?}"
        );
        click_on(cx, "views-close");
        wb.read_with(cx, |t, _| {
            assert!(!t.live_ref().unwrap().model.collection_open)
        });
    }

    /// V010 §4: Tile puts the selected chat's open Views in the grid beside it (saved, one
    /// undo step); Tidy leaves Views alone. Rewritten from run 6's "Tidy tiles the chat and its
    /// linked Viewers": Tile is its own action now and Tidy is scoped (next test).
    #[gpui::test]
    fn g_in_the_views_panel_tiles_the_chats_views_beside_it_and_tidy_leaves_them(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx) = open_with_tabs(cx);
        let v = crate::viewer::view_win(1);
        let chat = wb.read_with(cx, |t, _| t.scene.selected.unwrap());
        let c = rect_of(&wb, cx, chat);
        sent(&wb, cx);
        cx.simulate_keystrokes("a g");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let r = rect_of(&wb, cx, v);
        assert_eq!((r.x, r.y), (c.x + c.w + 32., c.y), "{c:?} {r:?}");
        assert_eq!(r.w, 760.);
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::CanvasSet { layout, .. }]
            if layout.windows.iter().any(|p| p.kind == clerse_protocol::WindowKind::View && p.id == 1)),
            "{calls:?}"
        );
        click_on(cx, "bar-Tidy");
        assert_eq!(rect_of(&wb, cx, v), r, "Tidy does not move Views");
        cx.simulate_keystrokes("escape");
        wb.read_with(cx, |t, _| {
            assert!(!t.live_ref().unwrap().model.collection_open)
        });
    }

    /// V010 §4: Tidy arranges only the selected chat or branch and everything below it.
    #[gpui::test]
    fn tidy_resets_only_the_selected_branch_and_what_hangs_off_it(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        // 1 -> 2 (main); 3 branches off 1, 4 off 3's reply; 6 branches off 1 again.
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            for n in [
                node(3, Some(1), Role::Assistant),
                node(4, Some(3), Role::User),
                node(5, Some(3), Role::User),
                node(6, Some(1), Role::Assistant),
            ] {
                l.model.apply(Event::NodeCreated { node: n });
            }
            l.dirty = true;
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let scope = |cx: &mut VisualTestContext, sel: i64| {
            wb.update(cx, |t, _| {
                let l = t.live_mut().unwrap();
                l.model.select(Some(sel));
                l.dirty = true;
            });
            cx.update(|w, _| w.refresh());
            cx.run_until_parked();
            let mut s = wb.read_with(cx, |t, _| t.tidy_scope());
            s.sort();
            s
        };
        assert_eq!(scope(cx, 3), [3, 5], "the branch and the one under it");
        assert_eq!(
            scope(cx, 1),
            [3, 5, 6],
            "a chat: all its branches, not itself"
        );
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
                prompt: "hello".into(),
                options: Default::default(),
                attachments: vec![],
            }]
        );
        assert_eq!(input.read_with(cx, |i, _| i.content.to_string()), "");
        // A refused prompt (busy) comes back into the input.
        let call = Call::TurnSend {
            node_id: 2,
            prompt: "hello".into(),
            options: Default::default(),
            attachments: vec![],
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
    fn up_and_down_in_the_composer_step_through_sent_messages(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        let input = wb.read_with(cx, |t, _| t.input.clone());
        let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.content.to_string());
        // Nothing sent yet: Up has nowhere to go.
        cx.simulate_keystrokes("enter");
        cx.simulate_input("draft");
        cx.simulate_keystrokes("up");
        assert_eq!(text(cx), "draft");
        cx.simulate_keystrokes("backspace backspace backspace backspace backspace");
        // Send "one", "two", and "two" again (kept once).
        for p in ["one", "two", "two"] {
            cx.simulate_input(p);
            cx.simulate_keystrokes("enter enter");
        }
        assert_eq!(sent(&wb, cx).len(), 3);
        let camera = wb.read_with(cx, |t, _| t.camera);
        cx.simulate_input("half");
        let mut seen = vec![];
        for k in ["up", "up", "up", "down", "down", "down"] {
            cx.simulate_keystrokes(k);
            seen.push(text(cx));
        }
        assert_eq!(seen, ["two", "one", "one", "two", "half", "half"]);
        assert_eq!(
            wb.read_with(cx, |t, _| t.camera),
            camera,
            "the arrows did not pan the canvas"
        );
        // A recalled prompt can be sent again; a refused (empty) one is not remembered.
        cx.simulate_keystrokes("backspace backspace backspace backspace up up enter");
        assert_eq!(
            sent(&wb, cx),
            vec![Call::TurnSend {
                node_id: 2,
                prompt: "one".into(),
                options: Default::default(),
                attachments: vec![],
            }]
        );
        cx.simulate_keystrokes("enter enter");
        assert!(sent(&wb, cx).is_empty(), "an empty prompt is refused");
        cx.simulate_keystrokes("up");
        assert_eq!(text(cx), "one");
    }

    /// V010 §2: each chat has its own composer history (a chat and its branches share one).
    #[gpui::test]
    fn each_chat_steps_through_its_own_sent_messages(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            for n in [node(3, None, Role::User), node(4, Some(3), Role::Assistant)] {
                l.model.apply(Event::NodeCreated { node: n });
            }
            l.model.select(Some(2));
            l.dirty = true;
        });
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let input = wb.read_with(cx, |t, _| t.input.clone());
        let text = |cx: &mut VisualTestContext| input.read_with(cx, |i, _| i.content.to_string());
        cx.simulate_keystrokes("enter");
        cx.simulate_input("first chat");
        cx.simulate_keystrokes("enter enter");
        assert_eq!(sent(&wb, cx).len(), 1);
        // The other chat: nothing to step back to.
        cx.simulate_keystrokes("escape ]");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert_eq!(wb.read_with(cx, |t, _| t.scene.selected), Some(3));
        cx.simulate_keystrokes("enter up");
        assert_eq!(text(cx), "");
        // Back in the first chat its prompt comes back.
        cx.simulate_keystrokes("escape [");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        cx.simulate_keystrokes("enter up");
        assert_eq!(text(cx), "first chat");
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
            Incoming::msg(ServerMsg::event(Event::PermissionResolved {
                request_id: "r1".into(),
                allowed: true,
                reason: String::new(),
                outcome: None,
                resolved_at: None,
                tool_use_id: None,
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
    fn the_copy_button_under_a_message_of_yours_copies_its_text(cx: &mut TestAppContext) {
        const TEXT: &str = "Make the timeout **configurable**.\n\n- up to 120 s";
        cx.update(crate::views::bind_keys);
        let mut m = live_model();
        m.nodes[0].content.text = TEXT.into();
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
        cx.run_until_parked();
        let copied = |cx: &mut VisualTestContext| cx.read_from_clipboard().and_then(|c| c.text());
        // The user's message is node 1; the reply (node 2) has no copy button.
        let (win, item) = wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            *l.node_of_item.iter().find(|(_, n)| **n == 1).unwrap().0
        });
        assert!(
            cx.debug_bounds("copy-1-1").is_none(),
            "only your own messages"
        );
        click_on(cx, Box::leak(format!("copy-{win}-{item}").into_boxed_str()));
        assert_eq!(copied(cx).as_deref(), Some(TEXT), "the text as it was sent");
        // The Reader's bubble has the same button.
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("other".into()));
        cx.simulate_keystrokes("r");
        cx.run_until_parked();
        click_on(
            cx,
            Box::leak(format!("reader-copy-{item}").into_boxed_str()),
        );
        assert_eq!(copied(cx).as_deref(), Some(TEXT));
    }

    #[gpui::test]
    fn edit_puts_the_message_back_in_the_box_and_enter_resends_it(cx: &mut TestAppContext) {
        cx.update(crate::views::bind_keys);
        let mut m = live_model();
        m.nodes[0].content.text = "Make the timeout configurable".into();
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
        cx.run_until_parked();
        let original = wb.read_with(cx, |t, _| {
            t.live_ref().unwrap().model.nodes[0].content.text.clone()
        });
        let (win, item) = wb.read_with(cx, |t, _| {
            *t.live_ref()
                .unwrap()
                .node_of_item
                .iter()
                .find(|(_, n)| **n == 1)
                .unwrap()
                .0
        });
        click_on(cx, Box::leak(format!("edit-{win}-{item}").into_boxed_str()));
        assert_eq!(box_text(&wb, cx), original);
        cx.simulate_keystrokes("enter");
        assert_eq!(
            sent(&wb, cx),
            vec![Call::TurnResend {
                node_id: 1,
                prompt: Some(original)
            }]
        );
        // The Reader's bubble has the same button.
        cx.simulate_keystrokes("r");
        cx.run_until_parked();
        click_on(
            cx,
            Box::leak(format!("reader-edit-{item}").into_boxed_str()),
        );
        assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.resend == Some(1)));
    }

    #[gpui::test]
    fn a_failed_reply_has_a_retry_button_that_resends_its_prompt(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        turn_ends(
            &wb,
            cx,
            Event::Error {
                node_id: Some(2),
                message: "API Error: 529".into(),
                reason: Some(clerse_protocol::EndReason::Overloaded),
            },
        );
        sent(&wb, cx);
        click_on(cx, "retry");
        assert_eq!(
            sent(&wb, cx),
            vec![Call::TurnResend {
                node_id: 1,
                prompt: None
            }]
        );
    }

    /// Reads and searches fold into one line that a click opens; a single line's click opens
    /// that tool's attachment window, as `o` does.
    #[gpui::test]
    fn a_tool_summary_line_unfolds_and_a_single_line_opens_its_window(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        let ev = |e| Incoming::msg(ServerMsg::event(e));
        for (id, name, input) in [
            ("t0", "Read", json!({"file_path": "a.rs"})),
            ("t1", "Grep", json!({"pattern": "x"})),
            (
                "t2",
                "Edit",
                json!({"file_path": "b.rs", "old_string": "a", "new_string": "b"}),
            ),
        ] {
            incoming(
                &wb,
                cx,
                ev(Event::ToolUse {
                    node_id: 2,
                    id: id.into(),
                    name: name.into(),
                    input,
                    started_at: None,
                }),
            );
            incoming(
                &wb,
                cx,
                ev(Event::ToolResult {
                    node_id: 2,
                    tool_use_id: id.into(),
                    content: "ok".into(),
                    is_error: false,
                    finished_at: None,
                }),
            );
        }
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        // Items of node 2: the reply, then the summary line, then the edit.
        let (win, reply) = wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            let at = l
                .node_of_item
                .iter()
                .filter(|(_, n)| **n == 2)
                .map(|(k, _)| *k);
            at.min_by_key(|k| k.1).unwrap()
        });
        let group: &'static str = Box::leak(format!("tools-{win}-{}", reply + 1).into_boxed_str());
        let edit: &'static str = Box::leak(format!("tool-{win}-{}-2", reply + 2).into_boxed_str());
        click_on(cx, group);
        wb.read_with(cx, |t, _| {
            assert!(t.live_ref().unwrap().ui.tools_open.contains(&(2, 0)));
        });
        let row: &'static str = Box::leak(format!("tool-{win}-{}-0", reply + 1).into_boxed_str());
        // Its rows are drawn now, and a read row opens its file window.
        sent(&wb, cx);
        click_on(cx, row);
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::ViewCreate { tabs, .. }] if tabs[0].tool_use_id.as_deref() == Some("t0")),
            "{calls:?}"
        );
        click_on(cx, group);
        wb.read_with(cx, |t, _| {
            assert!(t.live_ref().unwrap().ui.tools_open.is_empty())
        });
        click_on(cx, edit);
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::ViewCreate { tabs, .. }] if tabs[0].tool_use_id.as_deref() == Some("t2")),
            "{calls:?}"
        );

        // The dash on a finished line folds every finished tool line of every chat into one
        // chip after the reply; the chip's click brings them all back.
        let min: &'static str =
            Box::leak(format!("tool-min-{win}-{}-2", reply + 2).into_boxed_str());
        let chip: &'static str =
            Box::leak(format!("tools-folded-{win}-{}", reply + 1).into_boxed_str());
        assert!(cx.debug_bounds(chip).is_none());
        click_on(cx, min);
        wb.read_with(cx, |t, _| assert!(t.live_ref().unwrap().ui.tools_min));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        // (debug bounds of lines that left are not cleared: the chip being drawn is the proof.)
        assert!(cx.debug_bounds(chip).is_some());
        // The dash stopped at mouse down: the line's own click (open its View) did not also
        // fire, and no tool line is left in the scene.
        assert!(sent(&wb, cx).is_empty());
        wb.read_with(cx, |t, _| {
            let w = t.scene.windows.iter().find(|w| w.id == win).unwrap();
            let Body::Thread { items, .. } = &w.body else {
                panic!()
            };
            assert!(
                !items
                    .iter()
                    .any(|i| matches!(i, Item::Tool(_) | Item::ToolGroup(_))),
                "{items:?}"
            );
            assert!(items.iter().any(|i| matches!(i, Item::ToolsFolded(_))));
        });
        let chip: &'static str =
            Box::leak(format!("tools-folded-{win}-{}", reply + 1).into_boxed_str());
        click_on(cx, chip);
        wb.read_with(cx, |t, _| assert!(!t.live_ref().unwrap().ui.tools_min));
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
    }

    #[gpui::test]
    fn the_plan_card_dismisses_to_a_note_and_the_note_reopens_it(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::ToolUse {
                node_id: 2,
                id: "p".into(),
                name: "TaskCreate".into(),
                input: json!({"subject": "b"}),
                started_at: None,
            })),
        );
        let task = |id: &str, status| clerse_protocol::PlanTask {
            id: id.into(),
            subject: id.into(),
            description: String::new(),
            active_form: None,
            status,
        };
        incoming(
            &wb,
            cx,
            Incoming::msg(ServerMsg::event(Event::PlanUpdated {
                node_id: 2,
                tasks: vec![
                    task("a", clerse_protocol::TaskStatus::Completed),
                    task("b", clerse_protocol::TaskStatus::Pending),
                ],
            })),
        );
        let has = |wb: &Entity<Workbench>, cx: &mut VisualTestContext, plan: bool| {
            wb.read_with(cx, |t, _| {
                t.scene.windows.iter().any(|w| match &w.body {
                    Body::Thread { items, .. } => items.iter().any(|i| match i {
                        Item::Plan(_) => plan,
                        Item::PlanNote { done: 1, total: 2 } => !plan,
                        _ => false,
                    }),
                    _ => false,
                })
            })
        };
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert!(has(&wb, cx, true));
        click_on(cx, "plan-dismiss");
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        assert!(has(&wb, cx, false), "the card became the note");
        click_on(cx, "plan-note");
        assert!(has(&wb, cx, true), "the note brought the card back");
    }

    /// Redraw, so `debug_bounds` reflects what the last click changed.
    fn drawn(cx: &mut VisualTestContext, sel: &'static str) -> bool {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        cx.debug_bounds(sel).is_some()
    }

    fn open_drawer(cx: &mut VisualTestContext) {
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        click_on(cx, "rail-New");
    }

    #[gpui::test]
    fn the_rail_plus_opens_the_add_drawer_not_add_workspace(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
        assert!(!wb.read_with(cx, |t, _| t.add_open));
        click_on(cx, "rail-New");
        assert!(
            cx.debug_bounds("add-drawer").is_some(),
            "the drawer is open"
        );
        assert!(wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode
            != Mode::AddProject));
        // The same button again closes it (the click lands on the backdrop).
        click_on(cx, "rail-New");
        assert!(!wb.read_with(cx, |t, _| t.add_open));
    }

    #[gpui::test]
    fn the_drawers_chat_row_makes_a_root_branch(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        open_drawer(cx);
        sent(&wb, cx);
        click_on(cx, "add-row-0");
        assert_eq!(
            sent(&wb, cx),
            vec![Call::BranchCreate {
                project_id: 1,
                parent_id: None
            }]
        );
        assert!(!wb.read_with(cx, |t, _| t.add_open), "picking closes it");
    }

    #[gpui::test]
    fn opening_the_drawer_while_typing_leaves_insert(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_keystrokes("enter");
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode),
            Mode::Insert
        );
        open_drawer(cx);
        assert!(wb.read_with(cx, |t, _| t.add_open));
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.mode),
            Mode::Normal
        );
    }

    #[gpui::test]
    fn the_drawers_disabled_rows_do_nothing(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        open_drawer(cx);
        sent(&wb, cx);
        // Image and File (rows 2, 3) open the file picker since P3-fix; only Note is left.
        click_on(cx, "add-row-1");
        assert!(sent(&wb, cx).is_empty(), "Note sends nothing");
        assert!(wb.read_with(cx, |t, _| t.add_open), "Note keeps it open");
    }

    /// V010 §4: the drawer's Progress row (live since G2; it was disabled, rewritten out of
    /// `the_drawers_disabled_rows_do_nothing`) makes the chat's one progress tab; its own items
    /// tick by click.
    #[gpui::test]
    fn the_progress_row_makes_the_chats_progress_tab_and_items_tick(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        wb.update(cx, |t, _| t.live_mut().unwrap().model.select(Some(2)));
        open_drawer(cx);
        sent(&wb, cx);
        click_on(cx, "add-row-4");
        let calls = sent(&wb, cx);
        let Some(Call::ViewCreate { tabs, .. }) = calls.first() else {
            panic!("{calls:?}")
        };
        assert_eq!(tabs[0].kind, clerse_protocol::ViewKind::Progress);
        let mut tab = tabs[0].clone();
        tab.text = Some("- [ ] write docs\n".into());
        view_answer(&wb, cx, a_view(3, vec![tab]));
        click_on(cx, "own-step-0");
        let calls = sent(&wb, cx);
        assert!(
            matches!(&calls[..], [Call::ViewUpdate { view_id: 3, tabs: Some(t), .. }]
                if t[0].text.as_deref() == Some("- [x] write docs\n")),
            "{calls:?}"
        );
    }

    #[gpui::test]
    fn esc_or_a_click_outside_closes_the_drawer(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        open_drawer(cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!wb.read_with(cx, |t, _| t.add_open), "esc closes it");
        open_drawer(cx);
        sent(&wb, cx);
        assert!(wb.read_with(cx, |t, _| t.add_open), "reopened");
        assert!(drawn(cx, "add-drawer"));
        click(cx, point(px(1300.), px(100.)));
        assert!(
            !wb.read_with(cx, |t, _| t.add_open),
            "a click outside closes it"
        );
        assert!(sent(&wb, cx).is_empty());
    }

    /// Click decision `key` on the canvas card that shows request `id`.
    fn click_decision_of(wb: &Entity<Workbench>, cx: &mut VisualTestContext, id: &str, key: &str) {
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        let (win, item) = wb.read_with(cx, |t, _| {
            let l = t.live_ref().unwrap();
            let at = l.request_of_item.iter().find(|(_, r)| r.as_str() == id);
            *at.expect("the request has a card on the canvas").0
        });
        let sel: &'static str = Box::leak(format!("decide-{win}-{item}-{key}").into_boxed_str());
        click_on(cx, sel);
    }

    /// Move the guard's clock: a future origin freezes it at 0, a past one steps it forward.
    fn set_guard_clock(wb: &Entity<Workbench>, cx: &mut VisualTestContext, secs_ago: i64) {
        use std::time::{Duration, Instant};
        let at = if secs_ago < 0 {
            Instant::now() + Duration::from_secs(-secs_ago as u64)
        } else {
            Instant::now() - Duration::from_secs(secs_ago as u64)
        };
        wb.update(cx, |t, _| t.live_mut().unwrap().started = at);
    }

    #[gpui::test]
    fn a_decision_click_waits_for_the_grace_period_then_sends_what_its_key_sends(
        cx: &mut TestAppContext,
    ) {
        let (wb, cx) = open_live(cx);
        sent(&wb, cx);
        set_guard_clock(&wb, cx, -3600);
        incoming(&wb, cx, request("r1", 1));
        for key in ["y", "a", "n", "d"] {
            click_decision_of(&wb, cx, "r1", key);
        }
        assert!(
            responses(&sent(&wb, cx)).is_empty(),
            "too soon after the card appeared"
        );
        // Ten seconds later. The request stays queued until `permission_resolved`, so the
        // key can be pressed after the click and the two calls compared.
        set_guard_clock(&wb, cx, 10);
        for (key, decision) in [
            ("y", Decision::Allow),
            ("a", Decision::AllowAlways),
            ("n", Decision::Deny),
            ("d", Decision::Defer),
        ] {
            click_decision_of(&wb, cx, "r1", key);
            let by_click = sent(&wb, cx);
            assert_eq!(
                responses(&by_click),
                vec![("r1".to_string(), decision)],
                "a click on {key}"
            );
            cx.simulate_keystrokes(key);
            assert_eq!(
                by_click,
                sent(&wb, cx),
                "the click on {key} sent what the key sends"
            );
        }
    }

    #[gpui::test]
    fn a_decision_click_on_a_queued_card_does_nothing(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        sent(&wb, cx);
        set_guard_clock(&wb, cx, -3600);
        incoming(&wb, cx, request("r1", 1));
        incoming(&wb, cx, request("r2", 1));
        set_guard_clock(&wb, cx, 10);
        // r2 waits behind r1: its card is drawn, but the keys (and so the clicks) are r1's.
        for key in ["y", "a", "n", "d"] {
            click_decision_of(&wb, cx, "r2", key);
        }
        assert!(
            responses(&sent(&wb, cx)).is_empty(),
            "only the front request answers"
        );
        click_decision_of(&wb, cx, "r1", "n");
        assert_eq!(
            responses(&sent(&wb, cx)),
            vec![("r1".to_string(), Decision::Deny)]
        );
    }

    #[gpui::test]
    fn a_decision_click_answers_while_the_composer_has_the_focus(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_keystrokes("enter");
        set_guard_clock(&wb, cx, -3600);
        incoming(&wb, cx, request("r1", 1));
        sent(&wb, cx);
        click_decision_of(&wb, cx, "r1", "y");
        assert!(responses(&sent(&wb, cx)).is_empty(), "the grace period");
        set_guard_clock(&wb, cx, 10);
        // A typed y is text here (`request_keys_are_ignored_while_typing`); a click is not.
        click_decision_of(&wb, cx, "r1", "y");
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
                // The recording client sent its prompt from its selection: be there too.
                if let Call::TurnSend { node_id, .. } = &r.call {
                    let id = *node_id;
                    wb.update_in(cx, |t, w, cx| {
                        t.with_live(w, cx, |l| l.model.select(Some(id)))
                    });
                }
                calls.insert(r.id, r.call);
                continue;
            }
            let msg: ServerMsg = serde_json::from_value(v["msg"].clone()).unwrap();
            wb.update_in(cx, |t, w, cx| {
                t.with_live(w, cx, |l| match msg {
                    ServerMsg::Event(e) => l.model.apply(*e),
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
            assert!(win.status.live(), "the streaming window is selected");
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
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([])),
        );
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
                    ..Default::default()
                };
                l.model
                    .on_response(&Call::ProjectAdd { path: "/w".into() }, Ok(json!(p)));
                l.model
                    .on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
            });
            t.input.update(cx, |i, _| i.set_text("hello".into()));
        });
        cx.run_until_parked();
        let (vw, vh) = cx.update(|w, _| size_f(w.viewport_size()));
        let c = chrome::canvas_rect(vw, vh);
        wb.read_with(cx, |t, cx| {
            assert_eq!(t.composer_win, Some(crate::derive::EMPTY_WIN));
            assert_eq!(t.input.read(cx).content.to_string(), "hello");
            // The standard view: 90% zoom, home chat sized to the canvas, top 122 below it.
            let win = t.scene.windows.iter().find(|w| w.id == EMPTY_WIN).unwrap();
            let (hw, hh) = home_size(c);
            assert_eq!((win.rect.w, win.rect.h), (hw, hh));
            assert_eq!(t.target_camera().zoom, ZOOM_HOME);
            let top = t.target_camera().pan.y + win.rect.y * ZOOM_HOME;
            assert!((top - (c.y + 122. * ZOOM_HOME)).abs() < 1e-2);
        });
        // Reset (0) after a manual zoom goes back to the same view.
        wb.update(cx, |t, cx| t.set_zoom(2., point(400., 300.), cx));
        cx.simulate_keystrokes("0");
        cx.run_until_parked();
        wb.read_with(cx, |t, _| assert_eq!(t.target_camera().zoom, ZOOM_HOME));
    }

    #[gpui::test]
    fn fifty_deltas_between_frames_cost_one_derive(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        let before = wb.read_with(cx, |t, _| t.live_ref().unwrap().derives);
        // 50 deltas arrive between two frames (one update, no frame in between).
        wb.update_in(cx, |t, w, cx| {
            for i in 0..50 {
                let msg = Incoming::msg(ServerMsg::event(Event::AssistantDelta {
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
    fn expand_enters_read_mode_and_minimise_or_unexpand_leaves_it(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        for control in 0..3 {
            let win = wb.read_with(cx, |t, _| t.scene.selected.expect("a chat"));
            // The chat's maximise (or a double click on its tab) goes fullscreen = read mode.
            wb.update_in(cx, |t, w, cx| t.win_event(WinEvent::Focus(win), w, cx));
            cx.run_until_parked();
            assert_eq!(view_of(&wb, cx), View::Reader);
            // Minimise, Canvas and un-expand on the read chat each leave read mode.
            let b = cx
                .debug_bounds(Box::leak(
                    format!("reader-control-{control}").into_boxed_str(),
                ))
                .expect("the control");
            cx.simulate_click(b.center(), Modifiers::default());
            cx.run_until_parked();
            assert_eq!(view_of(&wb, cx), View::Canvas, "control {control}");
        }
    }

    #[gpui::test]
    fn a_branch_is_read_in_the_centre_and_esc_steps_back_then_leaves(cx: &mut TestAppContext) {
        cx.update(crate::views::bind_keys);
        let mut m = live_model();
        // 1 → 2 → 3 → 4 is the chat; 5 → 6 a branch off reply 2.
        let nodes = vec![
            node(1, None, Role::User),
            node(2, Some(1), Role::Assistant),
            node(3, Some(2), Role::User),
            node(4, Some(3), Role::Assistant),
            node(5, Some(2), Role::User),
            node(6, Some(5), Role::Assistant),
        ];
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        m.select(Some(4));
        let (wb, cx) = cx.add_window_view(|w, cx| Workbench::with_model(m, w, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("r");
        let reader = |cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, cx| {
                t.reader.as_ref().unwrap().read(cx).scene.clone()
            })
        };
        let s = reader(cx);
        let branch = s
            .right
            .groups
            .iter()
            .flat_map(|g| &g.items)
            .find_map(|i| match &i.body {
                crate::reader::SideBody::Window(w) if i.kind == crate::reader::SideKind::Branch => {
                    Some(w.id)
                }
                _ => None,
            })
            .expect("the branch beside reply 2");
        assert!(s.thread.from.is_none());
        wb.update_in(cx, |t, w, cx| {
            t.reader_event(super::super::reader::ReaderEvent::ReadBranch(branch), w, cx)
        });
        cx.run_until_parked();
        let from = reader(cx).thread.from.expect("reading the branch");
        assert_eq!(from.node, 2);
        // a opens the collection panel; Esc closes it first, then goes back, then leaves.
        cx.simulate_keystrokes("a");
        assert!(reader(cx).pins_open);
        cx.simulate_keystrokes("escape");
        assert!(!reader(cx).pins_open);
        assert_eq!(view_of(&wb, cx), View::Reader);
        assert!(reader(cx).thread.from.is_some());
        cx.simulate_keystrokes("escape");
        assert_eq!(view_of(&wb, cx), View::Reader);
        assert!(reader(cx).thread.from.is_none(), "back in the chat");
        assert_eq!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.selected),
            Some(4),
            "back lands on the chat's tip, not on the reply the branch leaves from"
        );
        cx.simulate_keystrokes("escape");
        assert_eq!(view_of(&wb, cx), View::Canvas);
    }

    #[gpui::test]
    fn esc_leaves_read_mode(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        cx.simulate_keystrokes("r");
        assert_eq!(view_of(&wb, cx), View::Reader);
        cx.simulate_keystrokes("escape");
        assert_eq!(view_of(&wb, cx), View::Canvas);
    }

    #[gpui::test]
    fn ctrl_l_in_the_live_reader_composer_changes_the_mode_that_is_sent(cx: &mut TestAppContext) {
        // Review-4 #2: the Reader had its own pill state, so the pill said "plan" and the turn
        // went out without `permission_mode`.
        let (wb, cx) = open_live(cx);
        sent(&wb, cx);
        cx.simulate_keystrokes("r enter");
        cx.simulate_input("plan it");
        cx.simulate_keystrokes("ctrl-l enter");
        let calls = sent(&wb, cx);
        let [Call::TurnSend { options, .. }] = &calls[..] else {
            panic!("{calls:?}")
        };
        assert_eq!(
            options.permission_mode,
            Some(clerse_protocol::PermissionMode::Plan)
        );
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
                prompt: "hello".into(),
                options: Default::default(),
                attachments: vec![],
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
                let msg = Incoming::msg(ServerMsg::event(Event::AssistantDelta {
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
    fn nothing_folds_while_a_window_is_expanded(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        let parked = |wb: &Entity<Workbench>, cx: &mut VisualTestContext| {
            wb.read_with(cx, |t, _| t.live_ref().unwrap().ui.parked.len())
        };
        cx.simulate_keystrokes("z p");
        assert_eq!(parked(&wb, cx), 0, "expanded: p does nothing");
        cx.simulate_keystrokes("z p");
        assert_eq!(parked(&wb, cx), 1, "back on the canvas: p folds");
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
    fn a_held_d_in_the_hub_does_not_trash_row_after_row(cx: &mut TestAppContext) {
        let (wb, cx) = open_live(cx);
        wb.update(cx, |t, _| t.live_mut().unwrap().model.view = View::Menu);
        wb.update_in(cx, |t, w, cx| t.model_key("d", false, w, cx));
        wb.update_in(cx, |t, w, cx| t.model_key("d", true, w, cx));
        assert!(
            wb.read_with(cx, |t, _| t.live_ref().unwrap().model.menu.pending_d),
            "the repeat is dropped: still waiting for a second press"
        );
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
        // A fresh press is held for the Hub's undo window, then sent (menu_live::due).
        assert!(responses(&sent(&wb, cx)).is_empty(), "held for undo");
        wb.update(cx, |t, _| {
            let l = t.live_mut().unwrap();
            let due: Vec<_> = (0..crate::menu_live::HOLD_TICKS)
                .flat_map(|_| crate::menu_live::due(&mut l.model.menu, &l.model.permissions, 0))
                .collect();
            l.send_all(due);
        });
        assert_eq!(responses(&sent(&wb, cx)), [("r1".into(), Decision::Allow)]);
    }
}
