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
    Icon, components as ui,
    mark::{self, mark},
    motion,
    tokens::{KEYS_CANVAS_BOTTOM, SPLASH_BG, TEXT_HINT, TYPE_LABEL, color, u},
};
use gpui::{
    AnyElement, App, Context, CursorStyle, Entity, FocusHandle, Focusable, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render,
    ScrollWheelEvent, Task, Window, div, point, prelude::*, px,
};

use super::chrome;
use super::rename::Rename;
use super::ui_state::{Controls, Menu};
use super::*;
use crate::args::Start;
use crate::canvas::camera::{Glide, Target};
use crate::canvas::drag::HoldEnd;
use crate::canvas::fit;
use crate::canvas::paint::{Camera, LastOffsets, RouteCache, World, canvas, size_f};
use crate::canvas::scene::{Body, Composer, Item, Rect, Scene, WinId};
use crate::canvas::select::{drawn_rects, message_order, select_window, window_views};
use crate::chat::connection;
use crate::chat::input::{HistoryStep, Submitted, TextInput};
use crate::chat::live::{self, Live, unix_ms};
use crate::chat::note_editor::{CopyNothing, NoteEditor, PasteFiles, chat_box};
use crate::chat::splash::{Splash, SplashPhase};
use crate::chat::stream::Stream;
use crate::chat::window::{Anchor, Anchors, EventHandler, ThreadWindow, WinEvent};
use crate::derive::{EMPTY_WIN, derive};
use crate::state::shells::ShellAnswer;
use crate::state::{Mode, Model, View};
pub(crate) use about::{AboutEdit, AboutEnd};

/// Camera glides run unless motion is off (`CLERSE_NO_MOTION=1`); unit tests check where the
/// camera goes, not how (the easing has its own test in `camera`).
pub(crate) fn glide_ms(ms: u64) -> f64 {
    if cfg!(test) || motion::disabled() {
        0.
    } else {
        ms as f64
    }
}

/// The dot stream (the canvas's cursor effect) plays unless motion is off or it is switched off
/// with `CLERSE_CURSOR=off`. Only the variable is read once: the desktop's word on motion comes
/// after the start, and can change.
pub(crate) fn stream_on() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    !motion::disabled()
        && !*OFF.get_or_init(|| std::env::var("CLERSE_CURSOR").is_ok_and(|v| v == "off"))
}

/// Where the scene comes from.
pub enum Source {
    /// Mockup data. `saved` keeps each window's full-composer values while another window has
    /// the composer, so selection never moves one thread's mode or model to another;
    /// `turn_times` are the finished turns' times a fixture shows (none unless it sets them).
    Fixture {
        saved: HashMap<WinId, Composer>,
        turn_times: HashMap<WinId, Vec<crate::chat::live::TurnTime>>,
    },
    /// The daemon, through the model.
    Live(Box<Live>),
}

/// The rail Add drawer's rows, as the UX page's `.pb-menu` (owner 2026-12-18): Chat and View;
/// the View types (note, image, file) are on the Views window's +.
pub(crate) const ADD_ROWS: [ui::DrawerRow; 2] = [
    ui::DrawerRow::new("Chat", Icon::MessageSquare, false),
    ui::DrawerRow::new("View", Icon::ViewWindow, false),
];

/// Where a rename field is open: where the name was double-clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldAt {
    /// In its window's own tab.
    Window,
    /// In the section tab of this chat (root node).
    Section(NodeId),
    /// In the crumb.
    Crumb,
}

/// An open rename field: the rules (`Rename`), the text input, and the blur watch that saves it.
pub(crate) struct RenameField {
    pub(crate) r: Rename,
    pub(crate) at: FieldAt,
    pub(crate) key: crate::derive::TitleKey,
    pub(crate) input: Entity<TextInput>,
    _subs: [gpui::Subscription; 3],
}

/// The text field open inside a request's card: why a Bash command is denied (M36), or the answer
/// to a question in the user's own words.
pub(crate) struct PermReply {
    pub win: WinId,
    pub request_id: String,
    /// The message that asked.
    pub node: clerse_protocol::NodeId,
    /// Which question of the request it answers; `None`: it says why not.
    pub question: Option<usize>,
    pub input: Entity<TextInput>,
    pub _sub: gpui::Subscription,
}

/// Cached base `/` rows for `Workbench::slash_rows_key`.
pub(crate) struct SlashRowsCache {
    pub(crate) key: crate::chat::SlashRowsKey,
    pub(crate) rev: u64,
    pub(crate) rows: std::sync::Arc<[crate::chat::slash::Row]>,
}

pub struct Workbench {
    pub scene: Scene,
    pub(crate) focus: FocusHandle,
    pub camera: Camera,
    pub windows: HashMap<WinId, Entity<ThreadWindow>>,
    /// The composer's text input (one live input; it is drawn in the full composer's window).
    pub input: Entity<NoteEditor>,
    /// The rail's Add drawer is open (rail `+`).
    pub(crate) add_open: bool,
    /// The Add drawer just closed and is sliding back into the rail (UX `.rl-drawer.out`).
    pub(crate) add_leaving: bool,
    /// The Views window whose + menu is open.
    pub(crate) views_menu: Option<crate::views::window::WinKey>,
    /// The `canvas-keys` dev fixture: the keys sheet is up with no model behind it.
    keys_fixture: bool,
    /// The Hub showed on the last frame, and how many times it has closed: the rail's logo turns
    /// into place each time (index.html `logoTurn`).
    menu_was_shown: bool,
    pub(crate) logo_turn: u64,
    pub(crate) parts: parts::Parts,
    /// The rename field of a branch or Viewer tab, while one is open.
    pub(crate) renaming: Option<RenameField>,
    /// The description field of a chat's row, while one is open.
    pub(crate) about_edit: Option<AboutEdit>,
    /// A message of yours being edited in place (C18), while one is.
    pub(crate) msg_edit: Option<attempts::MsgEdit>,
    /// Inline deny-reason box open in a Bash permission card (M36).
    pub(crate) perm_reply: Option<PermReply>,
    /// The text box has the caret: a key there is text, never an answer to a card.
    pub(crate) in_box: bool,
    /// The add-project field (ctrl-n).
    pub path_input: Entity<TextInput>,
    /// The window whose full composer holds `input` (the last sync's), if any.
    pub(crate) input_win: Option<WinId>,
    pub(crate) anchors: Anchors,
    pub(crate) last: LastOffsets,
    pub(crate) routes: RouteCache,
    /// Windows just cleared that had open branches, and until when those branches' lines take
    /// ([`Workbench::now_ms`]).
    pub(crate) cut_lines: HashMap<WinId, f64>,
    /// Unsent composer text and files per window. The input (and `Model::attachments`) follows the
    /// composer from window to window; what is in it stays with the window it was put in, whatever
    /// changed the scene.
    pub(crate) drafts: HashMap<WinId, crate::chat::queue::Message>,
    /// The line whose draft is in the input now: a window's id, or that of the docked branch shown in
    /// place in it (`Live::line_in`).
    pub(crate) composer_win: Option<WinId>,
    /// When words came back from a window that was refused, while the user was typing them (ms).
    pub(crate) words_back_ms: Option<f64>,
    /// The workspace whose drafts and picks the text box has now ([`Workbench::change_workspace`]),
    /// and what waits in the others.
    pub(crate) workspace: Option<clerse_protocol::ProjectId>,
    pub(crate) left: HashMap<clerse_protocol::ProjectId, Left>,
    /// Keeps all such text over the end of the app (`unsent`).
    pub(crate) kept: unsent::Kept,
    /// Prompts sent in this session, oldest first, per chat (a chat and its
    /// branches share one list; key: `history_key`). View state only: not persisted.
    pub(crate) history: HashMap<WinId, crate::chat::SentHistory>,
    /// Messages sent while their window's turn runs: held until it ends (see `queue`).
    pub(crate) queue: crate::chat::queue::Queue,
    /// Incremented per window when a queued message hands off at turn end (M70: 380 ms slide).
    pub(crate) queue_slide: HashMap<WinId, u64>,
    /// Attachment windows closed with `o` (fixture mode).
    pub hidden: HashSet<WinId>,
    /// Message cursor (window, item).
    pub cursor: Option<(WinId, usize)>,
    /// The cursor's mark shows while the last move was j / k (ux.html `.msel`): a click on a
    /// message or a turn the selection followed moves the cursor without one.
    pub(crate) cursor_shown: bool,
    /// The selection that comes next was made by a click on a window: what was clicked is in view
    /// already, so its text stays where it is.
    pub(crate) clicked: bool,
    pub(crate) drag: Option<Point<Pixels>>,
    /// A free window grabbed by its tab: its id and the last pointer position.
    pub(crate) win_drag: Option<(WinId, Point<Pixels>)>,
    /// A section held by its title, an edge or a gutter, or a loose card by a handle
    /// (`canvas::drag::Hold`).
    pub(crate) win_hold: Option<crate::canvas::drag::Hold>,
    /// Set by a left mouse-up that ended a moved head drag (or by cancelling one mid-way), so the
    /// head's click handlers (rename, Focus) do not also fire on that release. The first of
    /// them to see it takes it; else the release's bubbling mouse-up or the next press clears it.
    pub(crate) suppress_head_click: bool,
    /// The Hub was up since the canvas was last pressed.
    from_hub: bool,
    /// The camera waiting to be saved to the workspace's layout (`canvas::save`).
    pub(crate) cam_pending: Option<(f32, f32, f32)>,
    /// The crumb's chat switcher is open, its cursor on this row (`canvas::chats`).
    pub(crate) switcher: Option<usize>,
    /// The keys moved in that list: only then is their row filled (page: `:focus-visible`).
    pub(crate) switcher_keyed: bool,
    /// When it opened (`now_ms`): a dismiss right after is the second click of a double click.
    pub(crate) switcher_at: f64,
    /// What the pointer carries: a branch, a Views window, a card, a message (`canvas::carrying`).
    pub(crate) carrying: Option<crate::canvas::carrying::Carrying>,
    /// Where the tabs of the stacks stand (`canvas::landing`).
    pub(crate) tab_places: crate::views::window::TabPlaces,
    /// The landing box of the drag that just ended, fading since then (ms).
    pub(crate) box_fade: Option<(Rect, f64)>,
    /// Something pulled out of its window whose place waits for the daemon to make it.
    pub(crate) arriving: Option<crate::canvas::carrying::Arriving>,
    /// New Views waiting for their place (a torn-off tab's drop point, the Add menu's screen
    /// centre, one spot per file of a multi-file pick).
    pub(crate) new_view_at: crate::views::PendingViews,
    /// Last pointer position of a middle-button pan (it starts anywhere, also over a window).
    pub(crate) mid_drag: Option<Point<Pixels>>,
    /// Space is held on the canvas: left-drag pans from anywhere, also over windows (C4).
    pub(crate) space_held: bool,
    /// The left drag is a pan by hand (begun with Space or Shift, or it has moved).
    pub(crate) grabbed: bool,
    /// The focus stage's fade of what is not a window.
    pub(crate) stage_fade: clerse_theme::motion::Tween,
    /// Eased keyboard pan (`Shift+H/J/K/L`, C5).
    pub(crate) key_pan: crate::canvas::camera::KeyPan,
    /// The canvas rect of the last frame: a resize keeps the world point at its centre.
    pub(crate) last_canvas: Option<Rect>,
    /// The camera still shows the fitted composition (`fit::initial_camera`): nobody panned or
    /// zoomed since, so a resize fits it again instead of only keeping the centre.
    pub(crate) camera_auto: bool,
    /// Live menu (created the first time `tab` is pressed); draws `hub::live::scene`.
    pub menu_view: Option<Entity<crate::hub::view::MenuView>>,
    /// How far the Hub covers the canvas: they cross-fade.
    menu_fade: clerse_theme::motion::Tween,
    pub source: Source,
    /// UI-only control state (composer popovers, per-thread model label).
    pub controls: Controls,
    /// The input had the focus when the open popover opened: it gets it back on close.
    pub(crate) refocus_input: bool,
    /// The text field with the keys, and whether its window has had the colour since it got them.
    keys_at: Option<(keys_at::Field, bool)>,
    /// The composer's `/` list (C20b): filtered from the input's text, drawn on the composer.
    pub(crate) slash: crate::chat::slash::SlashMenu,
    /// Cached base `/` rows with a monotonic revision id.
    pub(crate) slash_rows_cache: Option<SlashRowsCache>,
    /// A drag that started on the minimap pans the canvas to follow it, through the projection
    /// the map was drawn with when it started (the map refits as the view moves).
    pub(crate) map_drag: Option<chrome::MapProjection>,
    /// The camera move the app is making by itself (`camera::Glide`), if any.
    pub(crate) glide: Option<Glide>,
    /// Sections or windows moved by themselves in the last frame.
    pub(crate) sections_move: bool,
    /// Set while the wheel or a pinch zooms, and a moment after: its end draws the text again
    /// at its exact size (`paint::picture_zoom`).
    pub(crate) zooming: Option<gpui::Task<()>>,
    /// The selected chat's section whose tiles came or went: the camera fits it on the next
    /// frame (UX page `camFit` after a refit), when the canvas size is known.
    pub(crate) section_fit: Option<(Rect, bool)>,
    /// The next frame's selection does not move the camera: a card was let go in another section, or
    /// a hold moved or resized what is selected.
    pub(crate) keep_camera: bool,
    /// Sections whose tiles move by themselves, and a lifted chat (`canvas::motion`).
    pub(crate) motion: crate::canvas::motion::Motion,
    /// The cursor's dot stream on the canvas grid (`stream`); empty and idle at rest.
    pub(crate) stream: Stream,
    pub(crate) clock: std::time::Instant,
    /// Tests pin the workbench clock here (ms), so a slow run cannot look like time passing.
    #[cfg(test)]
    pub(crate) frozen_ms: Option<f64>,
    /// The launch splash over the canvas (live mode, once per launch; `--fixture splash`).
    pub(crate) splash: Option<Splash>,
    /// The splash was not on screen yet: until then it is drawn alone.
    splash_first: bool,
    /// While the splash shows, every key goes to it first (it skips the splash and goes no
    /// further: keystroke interceptors run before key bindings).
    splash_keys: Option<gpui::Subscription>,
    _tasks: Vec<Task<()>>,
    /// Edited note text on its way to the daemon (`views`), and the timer that sends it.
    pub(crate) note_saves: crate::viewer::NoteSaves,
    /// What stood in the text box when its queue was cleared with the keys in it.
    pub(crate) cleared_over: Option<String>,
    pub(crate) note_timer: Option<Task<()>>,
    /// The thumbnails of the composer's picture chips (`chat::thumbs`).
    pub(crate) thumbs: Vec<crate::chat::thumbs::Thumb>,
    /// The pictures of the messages on screen (`chat::pictures`).
    pub(crate) pictures: Entity<crate::chat::pictures::SentPictures>,
    /// The pending `@word` files ask (`ask_files_soon`): one at a time, replaced per change.
    pub(crate) files_timer: Option<Task<()>>,
    /// The window of a new empty note: its editor takes the keyboard when it appears.
    pub(crate) focus_note: Option<WinId>,
    /// The btw panel and history window (`btw`), the hover radials (`radial`).
    pub(crate) btw: crate::btw::Btw,
    /// The Views list's drawing state (its model flag is `Model::left_popup`).
    pub(crate) views: crate::popups::ViewsPopup,
    /// The same of the list of a chat's agents or shells.
    pub(crate) side_list: crate::popups::SideList,
    /// The tool panel's drawing state (its model flag is `Model::left_popup`).
    pub(crate) tools: crate::popups::ToolsPopup,
    /// A jump's flash waiting for its window (`jump`).
    pub(crate) pending_flash: Option<PendingFlash>,
    pub(crate) radial: crate::popups::radial::Radial,
    /// The folder picker `pick_project` runs off the UI thread (yazi in `$TERMINAL`); tests put
    /// a stub here so no terminal or portal opens.
    pub(crate) folder_picker: fn() -> Result<Option<String>, String>,
    /// The chat in full screen and the camera to put back (`canvas::expand`); the scene gets a
    /// copy (`Scene::expanded`) at every sync.
    pub(crate) expanded: Option<crate::canvas::expand::Expand>,
    /// `--fixture canvas-expanded`: expand the selected chat on the first canvas frame.
    pub(crate) expand_on_open: bool,
    /// `--fixture canvas-agent-tabs`: the first chat's agents and their list open then.
    pub(crate) sides_on_open: bool,
    /// The view before the agents and shells lists and windows (`popups::slide`).
    pub(crate) side_view: Option<crate::popups::Slide>,
    /// The row of tabs of each open agents or shells window.
    pub(crate) side_rows:
        HashMap<crate::state::side_windows::SideKey, clerse_theme::components::TabRowPlace>,
    /// The agents or shells window that just opened: the camera shows it.
    pub(crate) side_opened: Option<crate::state::side_windows::SideKey>,
    /// The slide that made room for the open left popup (`popups::slide`).
    pub(crate) left_slide: Option<crate::popups::Slide>,
    /// The window has the keyboard: what is on screen is kept new ([`Live::look`]).
    pub(crate) in_front: bool,
    /// `CLERSE_FRAME_STATS` recording in fixture mode (live mode owns its own on `Live`).
    fixture_stats: Option<super::stats::FrameStats>,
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
                turn_times: HashMap::new(),
            },
            window,
            cx,
        );
        this.cursor = cursor;
        this.controls.set_accounts(&crate::fixtures::accounts());
        this.fixture_stats = super::stats::FrameStats::from_env();
        if this.fixture_stats.is_some() {
            this._tasks.push(cx.spawn_in(window, async move |wb, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(1))
                        .await;
                    let ok = wb.update(cx, |v, _| {
                        if let Some(s) = &mut v.fixture_stats {
                            s.maybe_write();
                        }
                    });
                    if ok.is_err() {
                        return;
                    }
                }
            }));
        }
        this.sync(cx);
        this
    }

    /// Live mode against the daemon on `socket_path()` (spawned if nobody answers). The splash
    /// plays over what the app was started for.
    pub fn live(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cwd = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let mut model = Model::new(&cwd);
        match start {
            Start::Home => model.start_in_menu(),
            Start::Folder(folder) => model.start_in_folder(folder),
        }
        model.load_prefs(super::prefs::path());
        // The Hub's days and clock times are the user's own (fixtures and tests stay on UTC),
        // read again each time the Hub opens.
        model.system_tz = true;
        model.tz = crate::hub::live::when::Tz::system();
        let mut this = Self::with_model(model, window, cx);
        this._tasks = vec![
            connection::run_connection(window, cx),
            connection::run_ticker(window, cx),
        ];
        this.keep_unsent_in(super::unsent::dir(), cx);
        this.show_splash(cx);
        this
    }

    /// The `splash` dev fixture: the launch splash, held `at` seconds into the launch if given.
    pub fn show_splash_at(&mut self, at: Option<f32>, cx: &mut Context<Self>) {
        self.show_splash(cx);
        if let (Some(s), Some(at)) = (self.splash.as_mut(), at) {
            s.freeze(at);
        }
    }

    /// Show the launch splash (live mode starts with it).
    pub fn show_splash(&mut self, cx: &mut Context<Self>) {
        self.splash = Some(Splash::new(cx.background_executor().now()));
        self.splash_first = true;
        let wb = cx.entity().downgrade();
        self.splash_keys = Some(cx.intercept_keystrokes(move |_, _, cx| {
            wb.update(cx, |t, cx| {
                t.skip_splash(cx);
            })
            .ok();
        }));
    }

    /// Put the keyboard in the first note tab on the canvas (the `canvas-note` dev fixture).
    pub fn focus_first_note(&mut self) {
        self.focus_note = self
            .scene
            .windows
            .iter()
            .find(|w| matches!(w.body, Body::Note { .. }))
            .map(|w| w.id);
    }

    /// Open the canvas's `?` keys sheet (the `canvas-keys` dev fixture).
    pub fn show_keys_sheet(&mut self) {
        self.keys_fixture = true;
    }

    /// Open the rail's Add menu (the `canvas-add-menu` dev fixture).
    pub fn show_add_menu(&mut self) {
        self.add_open = true;
    }

    /// Live mode without a connection (tests drive the model directly).
    pub fn with_model(model: Model, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut l = Live::new("");
        l.model = model;
        // C12: the Map starts folded to its "Map" tab (UX page `let mapHidden = true`).
        l.ui.minimap = false;
        let empty = Scene {
            crumb: vec![],
            sections: vec![],
            windows: vec![],
            links: vec![],
            selected: None,
            views_lit: false,
            zoom_percent: 100,
            inbox: 0,
            minimap: false,
            sample_data: false,
            focus: false,
            expanded: None,
        };
        let mut this = Self::build(empty, Source::Live(Box::new(l)), window, cx);
        this.measure_new_chat(window);
        this.refresh(cx);
        this
    }

    fn build(scene: Scene, source: Source, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| NoteEditor::composer("", chat_box(), window, cx));
        let path_input = cx.new(|cx| TextInput::new("", window, cx));
        cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
            t.on_submit(e.0.clone(), w, cx)
        })
        .detach();
        cx.subscribe_in(&input, window, |t, _, e: &HistoryStep, _, cx| {
            t.recall(e.0, cx)
        })
        .detach();
        cx.subscribe_in(&input, window, |t, _, _: &PasteFiles, w, cx| {
            t.paste_attach(w, cx)
        })
        .detach();
        // Ctrl+C with nothing selected stops the running turn; with a selection it copies.
        cx.subscribe_in(&input, window, |t, _, _: &CopyNothing, w, cx| {
            if t.composer_win
                .is_some_and(|win| t.running_reply(win).is_some())
            {
                t.model_key("ctrl-c", false, w, cx);
            }
        })
        .detach();
        // Every change of the input's text or caret re-filters the `/` list; losing the focus
        // closes it. (The blur arrives while a frame draws, when the input's own notify reaches
        // no observer and a sync would go undrawn: the update runs right after it.)
        cx.observe_in(&input, window, |t, _, w, cx| {
            t.kept.changed = true;
            t.slash_update(w, cx);
            // The text of a window on its way is drawn as another window's (`typed_for_coming`).
            if (t.live_ref()).is_some_and(|l| l.model.coming.typing().is_some()) {
                t.sync(cx);
            }
        })
        .detach();
        let input_focus = input.read(cx).focus.clone();
        // The mode tag follows a click into the text box at once, not at the next event.
        cx.on_focus(&input_focus, window, |_, w, cx| {
            cx.defer_in(w, |t, w, cx| {
                t.adopt_focus(w, cx);
                cx.notify();
            })
        })
        .detach();
        cx.on_blur(&input_focus, window, |_, w, cx| {
            cx.defer_in(w, |t, w, cx| t.slash_update(w, cx))
        })
        .detach();
        cx.subscribe_in(&path_input, window, |t, _, e: &Submitted, w, cx| {
            // A card may have taken the keys since: this Enter is no answer to it.
            if let Some(l) = (t.live_mut()).filter(|l| l.model.mode == Mode::AddProject) {
                l.model.path_input.set(&e.0);
                t.model_key("enter", false, w, cx);
            }
        })
        .detach();
        let pictures = cx.new(|_| crate::chat::pictures::SentPictures::default());
        cx.subscribe(&pictures, |t, _, _: &crate::chat::pictures::Wanted, cx| {
            t.sync_pictures(cx)
        })
        .detach();
        // Derive on notify, before the frame: a derive inside `render` notifies the cached
        // window views mid-draw, which gpui marks but schedules no frame for, so a turn's end
        // stayed unpainted until the next input. Notifies made during a draw do not reach
        // observers, and a clean refresh notifies nothing, so this does not loop.
        cx.observe_self(|t, cx| {
            t.kept.changed = true;
            t.refresh(cx)
        })
        .detach();
        // What is carried goes home when the window loses the focus: its release may never come.
        cx.observe_window_activation(window, |t, w, cx| {
            t.in_front = w.is_window_active();
            if !t.in_front {
                t.carry_home(cx);
            }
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
            input_win: None,
            renaming: None,
            about_edit: None,
            msg_edit: None,
            perm_reply: None,
            in_box: false,
            path_input,
            anchors: Rc::default(),
            last: Rc::new(RefCell::new(HashMap::new())),
            routes: Rc::default(),
            cut_lines: HashMap::new(),
            drafts: HashMap::new(),
            queue: Default::default(),
            queue_slide: HashMap::new(),
            composer_win: None,
            words_back_ms: None,
            workspace: None,
            left: HashMap::new(),
            kept: Default::default(),
            history: HashMap::new(),
            hidden: HashSet::new(),
            cursor: None,
            cursor_shown: false,
            clicked: false,
            drag: None,
            win_drag: None,
            win_hold: None,
            suppress_head_click: false,
            from_hub: false,
            cam_pending: None,
            switcher: None,
            switcher_keyed: false,
            switcher_at: 0.,
            carrying: None,
            tab_places: Default::default(),
            box_fade: None,
            arriving: None,
            new_view_at: Default::default(),
            mid_drag: None,
            space_held: false,
            grabbed: false,
            stage_fade: clerse_theme::motion::Tween::at_rest(1.),
            key_pan: Default::default(),
            last_canvas: None,
            camera_auto: false,
            menu_view: None,
            menu_fade: clerse_theme::motion::Tween::at_rest(0.),
            source,
            controls: Controls::default(),
            add_open: false,
            add_leaving: false,
            views_menu: None,
            keys_fixture: false,
            menu_was_shown: false,
            logo_turn: 0,
            parts: Default::default(),
            refocus_input: false,
            keys_at: None,
            slash: Default::default(),
            slash_rows_cache: None,
            map_drag: None,
            glide: None,
            sections_move: false,
            zooming: None,
            section_fit: None,
            keep_camera: false,
            motion: Default::default(),
            stream: Stream::default(),
            clock: clerse_theme::motion::now(),
            #[cfg(test)]
            frozen_ms: None,
            splash: None,
            splash_first: false,
            splash_keys: None,
            _tasks: vec![],
            note_saves: Default::default(),
            cleared_over: None,
            note_timer: None,
            thumbs: vec![],
            pictures,
            files_timer: None,
            focus_note: None,
            btw: Default::default(),
            views: Default::default(),
            side_list: Default::default(),
            tools: Default::default(),
            pending_flash: None,
            radial: Default::default(),
            folder_picker: crate::hub::picker::pick_with_yazi,
            expanded: None,
            left_slide: None,
            side_view: None,
            side_rows: HashMap::new(),
            side_opened: None,
            expand_on_open: false,
            sides_on_open: false,
            in_front: window.is_window_active(),
            fixture_stats: None,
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
        self.adopt_focus(window, cx);
        if let Some(l) = self.live_mut() {
            f(l);
            self.change_workspace(cx);
            self.pump_queue(cx);
            self.after_model(window, cx);
        }
    }

    /// What the daemon says, as [`Self::with_live`]; each message marks what it can have changed.
    pub(crate) fn hear(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        said: impl IntoIterator<Item = crate::app::client::Incoming>,
    ) {
        self.adopt_focus(window, cx);
        if let Some(l) = self.live_mut() {
            said.into_iter().for_each(|msg| l.on_incoming(msg));
            self.pump_queue(cx);
            self.follow_model(window, cx);
        }
    }

    /// Live top-level view (fixtures are always the canvas).
    pub fn view(&self) -> View {
        self.live_ref().map_or(View::Canvas, |l| l.model.view)
    }
}

/// What waits in a workspace while another one is open. (The drafts of its chats are in
/// `Workbench::drafts`.)
#[derive(Default)]
pub(crate) struct Left {
    picks: crate::app::ui_state::Picks,
    /// Typed in the "New chat" of a workspace without a chat.
    new_chat: crate::chat::queue::Message,
    /// The message being edited there.
    edit: Option<attempts::MsgEdit>,
}

#[derive(Clone, Copy)]
pub(crate) enum Toggle {
    Minimap,
    Focus,
}

use crate::canvas::scene::Win;

mod about;
mod attempts;
mod clicks;
mod held;
mod jump;
mod keys_at;
pub(crate) use jump::{FlashAt, PendingFlash};
mod overlays;
mod parts;
mod release;
mod rename;
mod routing;
mod side;
mod sync;
mod text_box;
mod unsent;
mod versions;

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = (self.live_ref().is_some_and(|l| l.stats.is_some())
            || self.fixture_stats.is_some())
        .then(std::time::Instant::now);
        self.measure_new_chat(window);
        self.refresh(cx);
        // Asked for where no window was at hand (a drop): the keys go to the box before the next one.
        if self.live_ref().is_some_and(|l| l.model.keys_to_box) {
            self.follow_model(window, cx);
        }
        let in_box = self.input.read(cx).focus.is_focused(window);
        if std::mem::replace(&mut self.in_box, in_box) != in_box {
            self.sync(cx);
        }
        self.shown_edit_back(window, cx);
        self.names_back(window, cx);
        self.unsent_back(window, cx);
        self.sync_views_popup(cx);
        self.sync_side_list(cx);
        self.sync_btw_panel(cx);
        self.sync_tools_panel();
        self.sync_side_view();
        self.sync_left_slide();
        self.sync_window_flash(cx);
        self.sync_radial(cx);
        self.settle_keys(window, cx);
        // Painted fields rewrite their bounds below; one not drawn this frame keeps no dead
        // rectangle for the shift-pan test. The composer field is drawn by its window, which
        // gpui may replay from its cache without painting the field again: its bounds stay
        // while a window on the canvas still holds it.
        if self.input_win.is_none() || !self.on_canvas() {
            self.input
                .update(cx, |i, _| i.bounds = gpui::Bounds::default());
        }
        self.path_input
            .update(cx, |i, _| i.bounds = gpui::Bounds::default());
        let (adding, help) = match self.live_ref() {
            Some(l) => (l.model.mode == Mode::AddProject, l.model.help),
            None => (false, self.keys_fixture),
        };
        let menu_shown = self.view() == View::Menu;
        if self.menu_was_shown && !menu_shown {
            self.logo_turn += 1;
        }
        self.menu_was_shown = menu_shown;
        let splash = self.splash_overlay(window, cx);
        // Nothing shows through it: what is under it can wait until the window shows something.
        // That is at the second next frame: a new window is drawn once before its first is asked
        // for, and shown at that one.
        let alone = self.splash_first && splash.is_some();
        self.splash_first = alone;
        if alone {
            cx.on_next_frame(window, |_, window, cx| {
                cx.on_next_frame(window, |t, _, cx| {
                    t.splash_first = false;
                    cx.notify();
                });
            });
        }
        let content = if alone {
            div().into_any_element()
        } else {
            self.canvas_frame(window, cx)
        };
        let menu = (!alone)
            .then(|| self.menu_layer(menu_shown, window, cx))
            .flatten();
        let win_h = size_f(window.viewport_size()).1;
        // A held head or handle keeps its cursor wherever the pointer goes, on the canvas only.
        // A pan (Space or Shift drag, middle drag) grabs; Space held alone offers to.
        let pan = if self.mid_drag.is_some() || (self.drag.is_some() && self.grabbed) {
            Some(CursorStyle::ClosedHand)
        } else {
            self.space_held.then_some(CursorStyle::OpenHand)
        };
        let hold_cursor = (self.win_hold.as_ref().map(|h| h.cursor()))
            .or(self.in_hand().then_some(CursorStyle::ClosedHand))
            .or(pan)
            .filter(|_| self.on_canvas())
            .map(crate::canvas::drag::hold_cursor);

        let root = div()
            .id("workbench")
            // In the menu no canvas binding fires: every key reaches `on_key` and the model.
            // An open popover likewise owns the keys (`popover_key`).
            .key_context(
                if self.controls.open.is_some()
                    || self.add_open
                    || self.views_menu.is_some()
                    || self.switcher.is_some()
                    || help
                {
                    POPOVER
                } else if menu_shown {
                    "Menu"
                } else if (self.live_ref()).is_some_and(|l| l.model.mode == Mode::Modal) {
                    crate::app::ASKED_CONTEXT
                } else {
                    CONTEXT
                },
            )
            .track_focus(&self.focus)
            .size_full()
            .relative()
            // While the composer's `/` list is open it owns arrows, Enter, Tab and Esc, before
            // the input's own actions see them (and Enter on a whole `/command` runs it).
            .capture_action(
                cx.listener(|t, _: &crate::chat::input::Submit, w, cx| t.slash_key("enter", w, cx)),
            )
            .capture_action(
                cx.listener(|t, _: &crate::chat::input::Up, w, cx| t.slash_key("up", w, cx)),
            )
            .capture_action(
                cx.listener(|t, _: &crate::chat::input::Down, w, cx| t.slash_key("down", w, cx)),
            )
            .capture_action(cx.listener(|t, _: &FocusCanvas, w, cx| t.slash_key("escape", w, cx)))
            .capture_key_down(cx.listener(|t, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "tab" && e.keystroke.modifiers == Default::default() {
                    t.slash_key("tab", w, cx);
                }
                if e.keystroke.key == "space"
                    && !e.keystroke.modifiers.control
                    && !e.keystroke.modifiers.alt
                    && !e.keystroke.modifiers.platform
                    && t.on_canvas()
                    && !t.typing_or_modal(w, cx)
                    // Space ticks a row of the card that has the keys.
                    && !(t.live_ref()).is_some_and(|l| {
                        l.model.mode == Mode::Modal && l.model.takes_several()
                    })
                {
                    t.space_held = true;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .capture_key_up(cx.listener(|t, e: &gpui::KeyUpEvent, _, cx| {
                if e.keystroke.key == "space" {
                    t.space_held = false;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|t, _: &SelectNext, w, cx| t.move_cursor(1, w, cx)))
            .on_action(cx.listener(|t, _: &SelectPrev, w, cx| t.move_cursor(-1, w, cx)))
            .on_action(cx.listener(|t, _: &FocusComposer, w, cx| t.focus_composer(w, cx)))
            .on_action(cx.listener(|t, _: &FocusCanvas, w, cx| {
                if t.win_hold.is_some() {
                    t.cancel_hold();
                    return cx.notify();
                }
                t.focus_canvas(w, cx);
            }))
            .on_action(cx.listener(|t, _: &PanLeft, _, cx| t.pan_key(80., 0., cx)))
            .on_action(cx.listener(|t, _: &PanRight, _, cx| t.pan_key(-80., 0., cx)))
            .on_action(cx.listener(|t, _: &PanUp, _, cx| t.pan_key(0., 80., cx)))
            .on_action(cx.listener(|t, _: &PanDown, _, cx| t.pan_key(0., -80., cx)))
            .on_action(cx.listener(|t, _: &ZoomIn, w, cx| t.zoom_step(1., w, cx)))
            .on_action(cx.listener(|t, _: &ZoomOut, w, cx| t.zoom_step(-1., w, cx)))
            .on_action(cx.listener(|t, _: &ZoomReset, w, cx| t.zoom_step(0., w, cx)))
            .on_action(cx.listener(|t, _: &ToggleMinimap, _, cx| t.toggle(Toggle::Minimap, cx)))
            .on_action(cx.listener(|t, _: &ToggleFocus, _, cx| t.toggle(Toggle::Focus, cx)))
            .on_action(cx.listener(|t, _: &Park, w, cx| t.fold(None, w, cx)))
            .on_action(cx.listener(|t, _: &OpenModelPicker, w, cx| t.open_menu(Menu::Model, w, cx)))
            .on_action(cx.listener(|t, _: &OpenAttachMenu, w, cx| t.open_menu(Menu::Attach, w, cx)))
            .on_action(
                cx.listener(|t, _: &OpenContextPanel, w, cx| t.open_menu(Menu::Context, w, cx)),
            )
            .on_action(cx.listener(|t, _: &PasteAttach, w, cx| t.paste_attach(w, cx)))
            .capture_action(cx.listener(|t, _: &crate::chat::note_editor::Undo, w, cx| {
                if t.undo_queue_clear(w, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_drop(cx.listener(|t, p: &gpui::ExternalPaths, w, cx| {
                t.attach_paths(p.paths(), false, w, cx)
            }))
            .on_action(cx.listener(|t, _: &ToggleAttachment, _, cx| t.toggle_attachment(cx)))
            .on_action(cx.listener(|t, _: &PinFile, _, cx| t.pin_file(cx)))
            .on_key_down(cx.listener(Self::on_key))
            .on_scroll_wheel(cx.listener(Self::on_wheel))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|t, e: &MouseDownEvent, w, cx| {
                    t.key_pan.cancel();
                    t.drag = Some(e.position);
                    t.grabbed = false;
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
                cx.listener(|t, _: &MouseUpEvent, _, _| t.left_dropped()),
            )
            // A press outside the rename field's box saves it (the press itself goes on). First,
            // so a shift-press below cannot stop the event before it.
            .capture_any_mouse_down(cx.listener(|t, e: &MouseDownEvent, w, cx| {
                // The first click of a double click was on a row of the Hub, which opened: the
                // second is no double click on what came up under the pointer.
                if std::mem::take(&mut t.from_hub) && e.click_count > 1 {
                    cx.stop_propagation();
                }
                // A hold the canvas left (the Hub opened mid-drag) ends unsaved.
                if !t.on_canvas() {
                    t.cancel_hold();
                    t.space_held = false;
                }
                // A new press: no release before it is still to come.
                t.suppress_head_click = false;
                // A missed left release outside the window followed directly by a new left press.
                if e.button == MouseButton::Left {
                    t.carry_home(cx);
                }
                if e.button == MouseButton::Left && t.end_hold() != HoldEnd::None {
                    cx.notify();
                }
                if t.renaming
                    .as_ref()
                    .is_some_and(|f| !t.in_rename_box(&f.input, e.position, w, cx))
                {
                    t.save_rename(w, cx);
                }
                // The description field saves on its blur: a press outside it (even inside a
                // window, which stops the press before the canvas takes the focus) moves the
                // focus off it. Its "Let Claude write it" button acts on the same press, before
                // the blur arrives, so it still drops what was typed.
                if t.about_edit
                    .as_ref()
                    .is_some_and(|f| !f.editor.read(cx).on_screen(w).contains(&e.position))
                {
                    w.focus(&t.focus);
                }
            }))
            // Shift + left-drag and Space + left-drag pan from anywhere on the canvas (not its
            // chrome, or popouts), unless it starts in a text field. Capture phase, so windows
            // never see the press; it reuses the left-drag pan below.
            .capture_any_mouse_down(cx.listener(|t, e: &MouseDownEvent, w, cx| {
                if e.button == MouseButton::Left
                    && (e.modifiers.shift || t.space_held)
                    && t.on_canvas()
                    && t.pan_zone(e.position, w)
                    && !t.input.read(cx).on_screen(w).contains(&e.position)
                    && !t.path_input.read(cx).on_screen(w).contains(&e.position)
                    && !t
                        .renaming
                        .as_ref()
                        .is_some_and(|f| t.in_rename_box(&f.input, e.position, w, cx))
                    && !t.in_note_editor(e.position, w, cx)
                    && !t
                        .about_edit
                        .as_ref()
                        .is_some_and(|f| f.editor.read(cx).on_screen(w).contains(&e.position))
                {
                    t.key_pan.cancel();
                    t.drag = Some(e.position);
                    t.grabbed = true;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            // Windows stop the bubbling release, so a shift-drag over one would leave `drag` set.
            .capture_any_mouse_up(cx.listener(|t, e: &MouseUpEvent, _, cx| {
                if e.button == MouseButton::Left {
                    t.left_released(e.position, cx);
                }
            }))
            // Middle-drag pans from anywhere, windows included: they stop only the left button.
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|t, e: &MouseDownEvent, _, cx| {
                    t.key_pan.cancel();
                    t.mid_drag = Some(e.position);
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(|t, _, _, cx| {
                    t.mid_drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, w, cx| {
                // What is held moves wherever the pointer is: `release::anywhere`.
                if !t.pointer_holds() {
                    t.pointer_moved(e, w, cx);
                }
            }))
            .child(content)
            .children(self.box_without_window())
            .children(menu)
            .children(adding.then(|| self.add_project_overlay(win_h)))
            .children(help.then(|| self.help_overlay(cx)))
            .children(self.shell_ask_overlay(win_h, cx))
            .children(splash)
            .children(hold_cursor)
            .child(release::anywhere(cx));
        if let Some(t) = started {
            let counts = super::stats::Counts::read(window);
            if let Some(l) = self.live_mut() {
                let derive_ms = l.derive_ms.take();
                if let Some(s) = &mut l.stats {
                    s.frame(t, derive_ms, counts);
                }
            } else if let Some(s) = &mut self.fixture_stats {
                s.frame(t, None, counts);
            }
        }
        root
    }
}

#[cfg(test)]
mod tests;
