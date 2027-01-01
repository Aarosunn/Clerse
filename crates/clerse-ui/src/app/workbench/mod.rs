//! The view of the app (ADR 0004, "Who owns input"): a fixture's scene, or live from the model.

use std::{collections::HashMap, collections::HashSet, rc::Rc};

use clerse_protocol::NodeId;
use clerse_theme::{
    Icon, components as ui,
    mark::mark,
    motion,
    tokens::{KEYS_CANVAS_BOTTOM, SPLASH_BG, TEXT_HINT, TYPE_LABEL, color, u},
};
use gpui::{
    AnyElement, App, Context, CursorStyle, Entity, FocusHandle, Focusable, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, Render, ScrollEvent,
    Task, Window, div, point, prelude::*, px,
};

use super::chrome;
use super::rename::Rename;
use super::ui_state::{Controls, Menu};
use super::*;
use crate::args::Start;
use crate::canvas::camera::{Glide, Target};
use crate::canvas::drag::HoldEnd;
use crate::canvas::fit;
use crate::canvas::paint::{Camera, World, canvas, size_f};
use crate::canvas::scene::{Body, Composer, Item, Rect, Scene, WinId};
use crate::canvas::select::{drawn_rects, message_order, select_window, window_views};
use crate::chat::connection;
use crate::chat::input::{HistoryStep, Submitted, TextInput};
use crate::chat::live::{self, Live, unix_ms};
use crate::chat::note_editor::{CopyNothing, NoteEditor, NoteEvent, PasteFiles, chat_box};
use crate::chat::splash::{Splash, SplashPhase};
use crate::chat::stream::Stream;
use crate::chat::window::{EventHandler, ThreadWindow, WinEvent};
use crate::derive::{EMPTY_WIN, derive};
use crate::state::elsewhere::Elsewhere;
use crate::state::shells::ShellAnswer;
use crate::state::{GUARD_LOOK_MS, Mode, Model, View};
pub(crate) use about::{AboutEdit, AboutEnd};

#[cfg(test)]
thread_local! {
    pub(crate) static GLIDES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn glide_ms(ms: u64) -> f64 {
    #[cfg(test)]
    if !GLIDES.get() {
        return 0.;
    }
    if motion::disabled() { 0. } else { ms as f64 }
}

pub enum Source {
    Fixture {
        saved: HashMap<WinId, Composer>,
        turn_times: HashMap<WinId, Vec<crate::chat::live::TurnTime>>,
    },
    Live(Box<Live>),
}

pub(crate) const ADD_ROWS: [ui::DrawerRow; 2] = [
    ui::DrawerRow::new("Chat", Icon::MessageSquare, false),
    ui::DrawerRow::new("View", Icon::ViewWindow, false),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldAt {
    Window,
    Section(NodeId),
    Crumb,
}

pub(crate) struct RenameField {
    pub(crate) r: Rename,
    pub(crate) at: FieldAt,
    pub(crate) key: crate::derive::TitleKey,
    pub(crate) input: Entity<TextInput>,
    _subs: [gpui::Subscription; 3],
}

pub(crate) struct PermReply {
    pub win: WinId,
    pub request_id: String,
    pub requested_at: Option<i64>,
    pub node: clerse_protocol::NodeId,
    pub question: Option<usize>,
    pub input: Entity<TextInput>,
    pub _sub: gpui::Subscription,
}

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
    pub input: Entity<NoteEditor>,
    pub(crate) add_open: bool,
    pub(crate) add_leaving: bool,
    pub(crate) views_menu: Option<crate::views::window::WinKey>,
    keys_fixture: bool,
    menu_was_shown: bool,
    pub(crate) logo_turn: u64,
    pub(crate) parts: parts::Parts,
    pub(crate) renaming: Option<RenameField>,
    pub(crate) about_edit: Option<AboutEdit>,
    pub(crate) msg_edit: Option<attempts::MsgEdit>,
    pub(crate) perm_reply: Option<PermReply>,
    pub(crate) in_box: bool,
    pub path_input: Entity<TextInput>,
    pub(crate) input_win: Option<WinId>,
    pub(crate) cut_lines: HashMap<WinId, f64>,
    pub(crate) drafts: HashMap<WinId, crate::chat::queue::Message>,
    pub(crate) composer_win: Option<WinId>,
    pub(crate) describing: describing::Describing,
    pub(crate) refused_words_back_at: Option<f64>,
    pub(crate) workspace: Option<clerse_protocol::ProjectId>,
    open_file_pickers: Vec<Rc<std::cell::Cell<BoxAt>>>,
    files_in_reading: Vec<Rc<text_box::Reading>>,
    pub(crate) newest_drop: u64,
    pub(crate) refused_drop: Option<crate::chat::RefusedDrop>,
    sends_after_look: Option<held::SendsAfterLook>,
    pub(crate) left: HashMap<clerse_protocol::ProjectId, Left>,
    pub(crate) kept: unsent::Kept,
    pub(crate) history: HashMap<WinId, crate::chat::SentHistory>,
    pub(crate) queue: crate::chat::queue::Queue,
    pub(crate) queue_slide: HashMap<WinId, u64>,
    pub hidden: HashSet<WinId>,
    pub cursor: Option<(WinId, usize)>,
    pub(crate) cursor_shown: bool,
    pub(crate) clicked: bool,
    pub(crate) drag: Option<Point<Pixels>>,
    pub(crate) win_hold: Option<crate::canvas::drag::Hold>,
    pub(crate) room: crate::canvas::room::Room,
    pub(crate) suppress_head_click: bool,
    pub(crate) came_by_click: bool,
    pub(crate) cam_pending: Option<(f32, f32, f32)>,
    pub(crate) camera_by_places: Option<((f32, f32), f32)>,
    pub(crate) chat_glides_home: bool,
    pub(crate) switcher: Option<usize>,
    pub(crate) switcher_closed: Vec<crate::state::away::AwayChat>,
    pub(crate) switcher_keyed: bool,
    pub(crate) switcher_opened_at: f64,
    pub(crate) carrying: Option<crate::canvas::carrying::Carrying>,
    pub(crate) tab_places: crate::views::window::TabPlaces,
    pub(crate) box_fade: Option<crate::canvas::carry::BoxFade>,
    pub(crate) arriving: Option<crate::canvas::carrying::Arriving>,
    pub(crate) mid_drag: Option<Point<Pixels>>,
    pub(crate) space_held: bool,
    pub(crate) grabbed: bool,
    pub(crate) stage_fade: clerse_theme::motion::Tween,
    pub(crate) key_pan: crate::canvas::camera::KeyPan,
    pub(crate) last_canvas: Option<Rect>,
    pub(crate) camera_auto: bool,
    pub menu_view: Option<Entity<crate::hub::view::MenuView>>,
    menu_fade: clerse_theme::motion::Tween,
    pub source: Source,
    pub controls: Controls,
    pub(crate) refocus_input: bool,
    keys_at: Option<(keys_at::Field, bool)>,
    pub(crate) slash: crate::chat::slash::SlashMenu,
    pub(crate) slash_rows_cache: Option<SlashRowsCache>,
    pub(crate) wipe_picked: HashSet<WinId>,
    pub(crate) map_drag: Option<chrome::MapProjection>,
    pub(crate) map_press: Option<Point<Pixels>>,
    pub(crate) see_all: Option<crate::canvas::see_all::SeeAll>,
    pub(crate) glide: Option<Glide>,
    pub(crate) sections_move: bool,
    pub(crate) zooming: Option<gpui::Task<()>>,
    pub(crate) section_fit: Option<crate::canvas::fit::SectionFit>,
    pub(crate) goes_to: Option<WinId>,
    pub(crate) keep_camera: bool,
    pub(crate) motion: crate::canvas::motion::Motion,
    pub(crate) stream: Stream,
    pub(crate) clock: std::time::Instant,
    #[cfg(test)]
    pub(crate) frozen_ms: Option<f64>,
    pub(crate) splash: Option<Splash>,
    splash_first: bool,
    splash_redraw: motion::Redraw,
    splash_keys: Option<gpui::Subscription>,
    pub(crate) _tasks: Vec<Task<()>>,
    pub(crate) looking_at_docked_files: Option<Task<()>>,
    pub(crate) read_docked_file: crate::views::docked::ReadFile,
    pub(crate) note_saves: crate::viewer::NoteSaves,
    pub(crate) typed_when_cleared: Option<String>,
    guard_watched: bool,
    _guard_keys: gpui::Subscription,
    pub(crate) note_timer: Option<Task<()>>,
    pub(crate) thumbs: Vec<crate::chat::thumbs::Thumb>,
    pub(crate) open_text: Option<crate::chat::thumbs::OpenText>,
    pub(crate) pictures: Entity<crate::chat::pictures::SentPictures>,
    pub(crate) files_timer: Option<Task<()>>,
    pub(crate) focus_note: Option<WinId>,
    pub(crate) btw: crate::btw::Btw,
    pub(crate) views: crate::popups::ViewsPopup,
    pub(crate) side_list: crate::popups::SideList,
    pub(crate) remote: crate::popups::RemotePopup,
    later: schedules::LaterMenu,
    pub(crate) tools: crate::popups::ToolsPopup,
    pub(crate) pending_flash: Option<PendingFlash>,
    pub(crate) radial: crate::popups::radial::Radial,
    pub(crate) words: crate::popups::WordsPopup,
    pub(crate) folder_picker: fn() -> Result<Option<String>, String>,
    pub(crate) expanded: Option<crate::canvas::expand::Expand>,
    pub(crate) expand_on_open: bool,
    pub(crate) sides_on_open: bool,
    pub(crate) side_view: Option<crate::popups::Slide>,
    pub(crate) side_rows:
        HashMap<crate::state::side_windows::SideKey, clerse_theme::components::TabRowPlace>,
    pub(crate) side_opened: Option<crate::state::side_windows::SideKey>,
    pub(crate) left_slide: Option<crate::popups::Slide>,
    pub(crate) in_front: bool,
    fixture_stats: Option<super::stats::FrameStats>,
}

impl Workbench {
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

    pub fn live(start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cwd = std::env::current_dir().map_or_default(|p| p.display().to_string());
        let mut model = Model::new(&cwd);
        match start {
            Start::Home => model.start_in_menu(),
            Start::Folder(folder) => model.start_in_folder(folder),
        }
        model.load_prefs(super::prefs::path());
        model.system_tz = true;
        model.tz = crate::hub::live::when::Tz::system();
        model.habits = super::later::Habits::system();
        let mut this = Self::with_model(model, window, cx);
        this._tasks.extend([
            connection::run_connection(window, cx),
            connection::run_ticker(window, cx),
        ]);
        this.keep_unsent_with(
            super::unsent::Keeper::start(super::unsent::dir()),
            window,
            cx,
        );
        this.show_splash(cx);
        this
    }

    pub fn show_splash_at(&mut self, at: Option<f32>, cx: &mut Context<Self>) {
        self.show_splash(cx);
        if let (Some(s), Some(at)) = (self.splash.as_mut(), at) {
            s.freeze(at);
        }
    }

    pub fn show_splash(&mut self, cx: &mut Context<Self>) {
        self.splash = Some(Splash::default());
        self.splash_first = true;
        let wb = cx.entity().downgrade();
        self.splash_keys = Some(cx.intercept_keystrokes(move |_, _, cx| {
            wb.update(cx, |t, cx| {
                t.skip_splash(cx);
            })
            .ok();
        }));
    }

    pub fn focus_first_note(&mut self) {
        self.focus_note = self
            .scene
            .windows
            .iter()
            .find(|w| matches!(w.body, Body::Note { .. }))
            .map(|w| w.id);
    }

    pub fn show_keys_sheet(&mut self) {
        self.keys_fixture = true;
    }

    pub fn show_add_menu(&mut self) {
        self.add_open = true;
    }

    pub fn with_model(model: Model, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut l = Live::new("");
        l.model = model;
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
            numbers: vec![],
            minimap: false,
            sample_data: false,
            focus: false,
            expanded: None,
        };
        let mut this = Self::build(empty, Source::Live(Box::new(l)), window, cx);
        this.work_for_docked_turns(window, cx);
        this.refresh(cx);
        this
    }

    fn build(scene: Scene, source: Source, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| NoteEditor::composer("", chat_box(), window, cx));
        let path_input = cx.new(|cx| TextInput::new("", window, cx));
        cx.subscribe_in(&input, window, |t, _, e: &Submitted, w, cx| {
            t.on_submit(e.0.clone(), w, cx);
        })
        .detach();
        cx.subscribe_in(&input, window, |t, _, e: &HistoryStep, w, cx| {
            t.recall(e.0, w, cx);
        })
        .detach();
        cx.subscribe_in(&input, window, |t, _, _: &PasteFiles, w, cx| {
            t.paste_attach(w, cx);
        })
        .detach();
        cx.subscribe_in(&input, window, |t, _, _: &CopyNothing, w, cx| {
            if t.composer_win
                .is_some_and(|win| t.running_reply(win).is_some())
            {
                t.model_key("ctrl-c", false, w, cx);
            }
        })
        .detach();
        cx.subscribe(&input, |t, input, e: &NoteEvent, cx| {
            let some = !input.read(cx).text().is_empty();
            if matches!(e, NoteEvent::Edited) {
                t.unsay_later(cx);
            }
            if matches!(e, NoteEvent::Edited)
                && let Some(l) = t.live_mut()
            {
                l.ask_elsewhere(|e, now| e.typed(some, now));
                if l.model.typing_brings_sign_back() {
                    t.sync(cx);
                }
            }
        })
        .detach();
        cx.observe_in(&input, window, |t, _, w, cx| {
            t.kept.changed = true;
            t.typing_ends_refused_drop(cx);
            t.slash_update(w, cx);
            let some = !t.input.read(cx).text().is_empty();
            if let Some(l) = t.live_mut() {
                l.model.elsewhere.box_holds(some);
            }
            if (t.live_ref()).is_some_and(|l| l.model.coming.typing().is_some()) {
                t.sync(cx);
            }
        })
        .detach();
        let input_focus = input.read(cx).focus.clone();
        // gpui: focus and blur come while a frame is drawn, when a notify reaches no observer
        // (`invalidate_view`).
        cx.on_focus(&input_focus, window, |_, w, cx| {
            cx.defer_in(w, |t, w, cx| {
                t.adopt_focus(w, cx);
                cx.notify();
            });
        })
        .detach();
        cx.on_blur(&input_focus, window, |_, w, cx| {
            cx.defer_in(w, Workbench::slash_update);
        })
        .detach();
        cx.subscribe_in(&path_input, window, |t, _, e: &Submitted, w, cx| {
            if let Some(l) = (t.live_mut()).filter(|l| l.model.mode == Mode::AddProject) {
                l.model.path_input.set(&e.0);
                t.model_key("enter", false, w, cx);
            }
        })
        .detach();
        let pictures = cx.new(|_| crate::chat::pictures::SentPictures::default());
        cx.subscribe(&pictures, |t, _, _: &crate::chat::pictures::Wanted, cx| {
            t.sync_pictures(cx);
        })
        .detach();
        // gpui: a notify during a draw reaches no observer and asks for no frame (`window.rs`,
        // `invalidate_view`), so the scene is derived before the frame, not in `render`.
        cx.observe_self(|t, cx| {
            t.kept.changed = true;
            t.refresh(cx);
        })
        .detach();
        cx.observe_window_activation(window, |t, w, cx| {
            t.in_front = w.is_window_active();
            if !t.in_front {
                t.carry_home(cx);
            } else if let Some(l) = t.live_mut() {
                l.ask_elsewhere(Elsewhere::ask);
            }
        })
        .detach();
        Self::hear_link_presses(cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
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
            cut_lines: HashMap::new(),
            drafts: HashMap::new(),
            queue: Default::default(),
            queue_slide: HashMap::new(),
            composer_win: None,
            describing: Default::default(),
            refused_words_back_at: None,
            workspace: None,
            open_file_pickers: vec![],
            files_in_reading: vec![],
            newest_drop: 0,
            refused_drop: None,
            sends_after_look: None,
            left: HashMap::new(),
            kept: Default::default(),
            history: HashMap::new(),
            hidden: HashSet::new(),
            cursor: None,
            cursor_shown: false,
            clicked: false,
            drag: None,
            win_hold: None,
            room: Default::default(),
            suppress_head_click: false,
            came_by_click: false,
            cam_pending: None,
            camera_by_places: None,
            chat_glides_home: false,
            switcher: None,
            switcher_closed: vec![],
            switcher_keyed: false,
            switcher_opened_at: 0.,
            carrying: None,
            tab_places: Default::default(),
            box_fade: None,
            arriving: None,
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
            wipe_picked: HashSet::new(),
            map_drag: None,
            map_press: None,
            see_all: None,
            glide: None,
            sections_move: false,
            zooming: None,
            section_fit: None,
            goes_to: None,
            keep_camera: false,
            motion: Default::default(),
            stream: Stream::default(),
            clock: clerse_theme::motion::now(),
            #[cfg(test)]
            frozen_ms: None,
            splash: None,
            splash_first: false,
            splash_redraw: motion::Redraw::default(),
            splash_keys: None,
            _tasks: vec![],
            looking_at_docked_files: None,
            read_docked_file: crate::views::docked::read_file,
            note_saves: Default::default(),
            typed_when_cleared: None,
            guard_watched: false,
            _guard_keys: Self::guard_hears_keys_before_bindings(cx),
            note_timer: None,
            thumbs: vec![],
            open_text: None,
            pictures,
            files_timer: None,
            focus_note: None,
            btw: Default::default(),
            views: Default::default(),
            side_list: Default::default(),
            remote: Default::default(),
            later: Default::default(),
            tools: Default::default(),
            pending_flash: None,
            radial: Default::default(),
            words: Default::default(),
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

    pub(crate) fn hear(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        said: impl IntoIterator<Item = crate::app::client::Incoming>,
    ) {
        self.adopt_focus(window, cx);
        if self.live_ref().is_none() {
            return;
        }
        let mut goes = None;
        for msg in said {
            goes = self.hear_one(msg).or(goes);
        }
        self.pump_queue(cx);
        self.follow_model(window, cx);
        if let Some(waited) = goes {
            self.send_if_unchanged(waited, window, cx);
        }
    }

    pub fn view(&self) -> View {
        self.live_ref().map_or(View::Canvas, |l| l.model.view)
    }
}

#[derive(Default)]
pub(crate) struct Left {
    pub(crate) picks: crate::app::ui_state::Picks,
    pub(crate) new_chat: crate::chat::queue::Message,
    pub(crate) wipe_picked: bool,
    edit: Option<attempts::MsgEdit>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct BoxAt {
    pub(crate) line: Option<WinId>,
    pub(crate) project: Option<clerse_protocol::ProjectId>,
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
mod describing;
mod held;
mod inbox;
mod jump;
mod keys_at;
pub(crate) use jump::{FlashAt, PendingFlash};
mod overlays;
mod parts;
mod release;
mod rename;
mod routing;
mod schedules;
mod side;
mod sync;
mod text_box;
pub(crate) use text_box::Dropped;
mod unsent;
mod versions;

impl Focusable for Workbench {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Workbench {
    pub(super) fn external_file_drop(
        on: gpui::WeakEntity<Self>,
    ) -> impl Fn(&gpui::ExternalPaths, &mut Window, &mut App) + 'static {
        move |paths, w, cx| {
            if let Some(workbench) = on.upgrade() {
                workbench.update(cx, |t, cx| t.attach_paths(paths.paths(), false, w, cx));
            }
        }
    }

    fn watch_card_keys(&mut self, cx: &mut Context<Self>) {
        let Some(l) = self.live_ref() else {
            return;
        };
        let blocked = l.guard_blocks();
        if gpui::marks_on() {
            super::ui_map::card_takes_keys(l.model.front_request().is_some() && !blocked);
        }
        if !blocked || self.guard_watched {
            return;
        }
        self.guard_watched = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(GUARD_LOOK_MS))
                    .await;
                let blocked = this.update(cx, |t, cx| {
                    t.guard_watched = t.live_mut().is_some_and(Live::watch_guard);
                    if !t.guard_watched && gpui::marks_on() {
                        cx.notify();
                    }
                    t.guard_watched
                });
                if !matches!(blocked, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    fn guard_hears_keys_before_bindings(cx: &mut Context<Self>) -> gpui::Subscription {
        let wb = cx.entity().downgrade();
        cx.intercept_keystrokes(move |e, window, cx| {
            wb.update(cx, |t, cx| {
                let at_the_card = t.on_canvas() && !t.typing_or_modal(window, cx);
                if let Some(l) = t.live_mut() {
                    l.key_pressed(&e.keystroke, at_the_card);
                }
            })
            .ok();
        })
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = (self.live_ref().is_some_and(|l| l.stats.is_some())
            || self.fixture_stats.is_some())
        .then(std::time::Instant::now);
        self.make_room(window);
        self.view_is(window);
        self.refresh(cx);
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
        if let Some(win) = self.focus_note {
            self.note_waits_for_keys(win, window, cx);
        }
        self.sync_views_popup(cx);
        self.sync_side_list(cx);
        self.sync_remote(cx);
        self.sync_btw_panel(cx);
        self.sync_tools_panel();
        self.sync_side_view();
        self.sync_left_slide();
        self.sync_window_flash(cx);
        self.sync_radial(cx);
        self.settle_keys(window, cx);
        self.watch_card_keys(cx);
        // gpui replays a cached window without painting its field again: the bounds of the
        // composer's stay.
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
        // gpui draws a new window once before its first frame is asked for (`App::open_window`).
        let alone = self.splash_first && splash.is_some();
        self.splash_first = alone;
        if alone {
            cx.on_next_frame(window, |_, window, cx| {
                cx.on_next_frame(window, |t, _, cx| {
                    t.splash_first = false;
                    if let Some(s) = t.splash.as_mut() {
                        s.start(cx.background_executor().now());
                    }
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
        let pan = if self.mid_drag.is_some() || (self.drag.is_some() && self.grabbed) {
            Some(CursorStyle::ClosedHand)
        } else {
            self.space_held.then_some(CursorStyle::OpenHand)
        };
        let hold_cursor = (self
            .win_hold
            .as_ref()
            .map(super::super::canvas::drag::Hold::cursor))
        .or(self.in_hand().then_some(CursorStyle::ClosedHand))
        .or(pan)
        .filter(|_| self.on_canvas())
        .map(crate::canvas::drag::hold_cursor);

        let root = div()
            .id("workbench")
            .key_context(
                if matches!(self.modal(), Some(m) if m != routing::Modal::ShellAsk) || help {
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
                    && !(t.live_ref())
                        .is_some_and(|l| l.model.mode == Mode::Modal && l.model.takes_several())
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
            .on_drop(Self::external_file_drop(cx.weak_entity()))
            .on_action(cx.listener(|t, _: &ToggleAttachment, _, cx| t.toggle_attachment(cx)))
            .on_action(cx.listener(|t, _: &PinFile, _, cx| t.pin_file(cx)))
            .on_key_down(cx.listener(Self::on_key))
            .on_scroll(cx.listener(Self::on_wheel))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|t, e: &MouseDownEvent, w, cx| {
                    t.key_pan.cancel();
                    t.drag = Some(e.position);
                    t.grabbed = false;
                    w.focus(&t.focus, cx);
                    if let Some(p) = t.stream_point(e.position, w) {
                        t.stream.splash(p, t.now_ms() / 1e3);
                        cx.notify();
                    }
                }),
            )
            .capture_any_mouse_down(cx.listener(|t, e: &MouseDownEvent, w, cx| {
                if !t.on_canvas() {
                    t.cancel_hold();
                    t.space_held = false;
                }
                t.suppress_head_click = false;
                if let Some(l) = t.live_mut() {
                    l.guard.clicked();
                }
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
                if t.about_edit
                    .as_ref()
                    .is_some_and(|f| !f.editor.read(cx).on_screen(w).contains(&e.position))
                {
                    w.focus(&t.focus, cx);
                }
            }))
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
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|t, e: &MouseDownEvent, _, cx| t.middle_pressed(e, cx)),
            )
            .on_mouse_move(cx.listener(|t, e: &MouseMoveEvent, w, cx| {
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
            .children(self.words_popup(cx))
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
