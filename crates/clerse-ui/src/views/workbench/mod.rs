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
                    Some("no open View to link: open one with o".to_string())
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

mod btw;
mod canvas_chats;
mod canvas_save;
mod radial;

mod collection;
mod read_mode;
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
mod tests;
