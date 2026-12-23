//! Everything the window shows, as plain data, plus the rules that change it. No gpui: keys, daemon
//! events and answers go through `Model` methods that return the calls to send.
//!
//! Key names (what `Model::key` receives): a printable character is itself (`"j"`, `"G"`, `" "`);
//! named keys are `"enter"`, `"escape"`, `"backspace"`, `"delete"`, `"left"`, `"right"`, `"up"`,
//! `"down"`, `"home"`, `"end"`; control chords are `"ctrl-n"` etc.

use clerse_protocol::{
    Account, AccountId, AccountUsage, AllowRule, Aside, AsideId, AttachmentId, AttachmentInput,
    Call, CanvasLayout, Collection, CostReport, Decision, Driver, EndReason, ErrorCode, Event,
    FolderAnswered, Inbox, Node, NodeId, NodeStatus, PermissionOutcome, PermissionRequest,
    PlanTask, Project, ProjectId, Role, RpcError, SectionLayout, Thinking, ToolCall, ToolKind,
    ToolPermission, TurnOptions, TurnStarted, preorder,
};
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};

use crate::chat::queue::Message;
use crate::chat::text_pos::{ceil_boundary, next_boundary, prev_boundary};
use crate::derive::{Lack, lacks};
use crate::hub::live::{self as menu_live, Action, Editing, Layer, MenuState};
use crate::undo::{Entry, Listed, Placements, Surface, Token, Undo};

/// The ids are the daemon's own small numbers, so the quick hash does.
pub type IdMap<K, V> = HashMap<K, V, rustc_hash::FxBuildHasher>;
pub type IdSet<K> = HashSet<K, rustc_hash::FxBuildHasher>;

/// An account that is not known (yet) is taken for Claude.
fn driver_and_agent(account: Option<&Account>) -> (Driver, &str) {
    match account {
        Some(a) if a.driver == Driver::Unknown => (a.driver, &a.name),
        a => {
            let driver = a.map_or(Driver::Claude, |a| a.driver);
            (driver, crate::derive::agent_name(driver))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Canvas,
    Menu,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fetched {
    /// A picture's base64, or a file's text.
    Data(String),
    Refused,
    Lost,
}

/// The popups that grow out of a chat's left edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftPopup {
    Views,
    Btw(BtwMode),
    /// It stays that chat's or branch's own when the selection moves.
    Side(side_windows::SideKey),
    Tools,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtwMode {
    Ask,
    History { open: Option<AsideId> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    Modal,
    AddProject,
}

/// `cursor`: a byte offset between two characters (`text_pos`).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Input {
    pub text: String,
    pub cursor: usize,
}

impl Input {
    pub fn set(&mut self, text: &str) {
        self.text = text.to_string();
        self.cursor = self.text.len();
    }

    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    pub fn insert(&mut self, s: &str) {
        let s = s.replace(['\n', '\r'], " ");
        self.text.insert_str(self.cursor, &s);
        self.cursor = ceil_boundary(&self.text, self.cursor + s.len());
    }

    /// False: `key` is not an editing key.
    fn edit(&mut self, key: &str) -> bool {
        match key {
            "backspace" => {
                let at = prev_boundary(&self.text, self.cursor);
                self.text.replace_range(at..self.cursor, "");
                self.cursor = ceil_boundary(&self.text, at);
            }
            "delete" => {
                let end = next_boundary(&self.text, self.cursor);
                self.text.replace_range(self.cursor..end, "");
                self.cursor = ceil_boundary(&self.text, self.cursor);
            }
            "left" => self.cursor = prev_boundary(&self.text, self.cursor),
            "right" => self.cursor = next_boundary(&self.text, self.cursor),
            "home" | "ctrl-a" => self.cursor = 0,
            "end" | "ctrl-e" => self.cursor = self.text.len(),
            "ctrl-u" => {
                self.text.replace_range(..self.cursor, "");
                self.cursor = 0;
            }
            // A cluster of several characters (emoji, combining marks): every key name is ASCII.
            k if k.chars().count() == 1 || !k.is_ascii() => self.insert(k),
            _ => return false,
        }
        true
    }
}

type Words = (NodeId, String);

/// The row of a card's cursor, its answers and its ticks.
pub type HalfGiven = (usize, Map<String, Value>, Ticks);

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub question: String,
    pub header: String,
    /// `(label, description)`
    pub options: Vec<(String, String)>,
    /// The last of `options` is [`LEAVE_EMPTY`], which gives no answer.
    pub optional: bool,
    pub typed: bool,
    pub several: bool,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Ticks {
    pub options: std::collections::BTreeSet<usize>,
    pub words: Option<String>,
    /// Enter came with nothing ticked: the card says why nothing went out.
    pub none: bool,
}

/// The user's own words stand in quotes: a comma in them does not begin another answer.
pub fn chosen(answers: &Map<String, Value>, qs: &[Question]) -> String {
    let mut all = vec![];
    for (question, said) in answers {
        let q = qs.iter().find(|q| q.question == *question);
        let own = |said: &str| q.is_some_and(|q| q.options.iter().all(|o| o.0 != said));
        let said = match said {
            Value::Array(several) => &several[..],
            one => std::slice::from_ref(one),
        };
        all.extend(said.iter().filter_map(Value::as_str).map(|s| match own(s) {
            true => format!("\u{201c}{s}\u{201d}"),
            false => s.to_string(),
        }));
    }
    all.join(", ")
}

const LEAVE_EMPTY: &str = "leave it empty";

pub fn questions(req: &PermissionRequest) -> Vec<Question> {
    let mut qs = questions_in(&req.input);
    if req.driver == Driver::Claude {
        qs.iter_mut().for_each(|q| q.typed = true);
    }
    qs
}

pub(crate) fn questions_in(input: &Value) -> Vec<Question> {
    let Some(list) = input.get("questions").and_then(Value::as_array) else {
        return vec![];
    };
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    list.iter()
        .map(|q| {
            let options = q.get("options").and_then(Value::as_array);
            let mut options: Vec<_> = (options.into_iter().flatten())
                .map(|o| (text(o, "label"), text(o, "description")))
                .collect();
            let optional = q.get("optional").and_then(Value::as_bool) == Some(true);
            options.extend(optional.then(|| (LEAVE_EMPTY.into(), String::new())));
            Question {
                question: text(q, "question"),
                header: text(q, "header"),
                options,
                optional,
                typed: q.get("typed").and_then(Value::as_bool) == Some(true),
                several: q.get("multiSelect").and_then(Value::as_bool) == Some(true),
            }
        })
        .collect()
}

const NO_CARD: &str =
    "a request waits at a message that is not shown: answer it in the Hub, Waiting";

/// A malformed AskUserQuestion is none: it gets the plain allow/deny card.
pub fn is_question(req: &PermissionRequest) -> bool {
    req.kind == ToolKind::Question && !questions(req).is_empty()
}

pub fn expand_tilde(path: &str, home: Option<&str>) -> String {
    match (home, path.strip_prefix('~')) {
        (Some(h), Some("")) => h.to_string(),
        (Some(h), Some(rest)) if rest.starts_with('/') => {
            format!("{}{rest}", h.trim_end_matches('/'))
        }
        _ => path.to_string(),
    }
}

/// For display. `clerse_protocol` panics when it has neither a home nor an override, so those cases
/// show nothing.
fn daemon_paths(home: Option<&str>) -> (String, String) {
    let set = |k| std::env::var_os(k).is_some();
    if home.is_none() && !(set("CLERSE_SOCKET") && set("CLERSE_DATA_DIR")) {
        return Default::default();
    }
    let shown = |p: std::path::PathBuf| tildify(&p.display().to_string(), home);
    (
        shown(clerse_protocol::socket_path()),
        shown(clerse_protocol::data_dir()),
    )
}

pub fn tildify(path: &str, home: Option<&str>) -> String {
    let Some(h) = home
        .map(|h| h.trim_end_matches('/'))
        .filter(|h| !h.is_empty())
    else {
        return path.to_string();
    };
    match path.strip_prefix(h) {
        Some("") => "~".to_string(),
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_string(),
    }
}

/// How long a card that comes to the front takes no key (ADR 0012, "a letter typed as text").
pub const MODAL_GRACE_MS: u64 = 600;

#[derive(Debug, Default)]
pub struct ModalGuard {
    /// The request, and how many of its questions have an answer.
    front: Option<(String, usize)>,
    since_ms: u64,
}

impl ModalGuard {
    pub fn sync(&mut self, front: Option<(&str, usize)>, now_ms: u64) {
        if self.front.as_ref().map(|(id, n)| (id.as_str(), *n)) != front {
            self.front = front.map(|(id, n)| (id.to_string(), n));
            self.since_ms = now_ms;
        }
    }

    pub fn restart(&mut self, now_ms: u64) {
        self.since_ms = now_ms;
    }

    pub fn blocks(&self, now_ms: u64) -> bool {
        self.front.is_some() && now_ms.saturating_sub(self.since_ms) < MODAL_GRACE_MS
    }
}

pub struct Model {
    /// Archived ones included.
    pub projects: Vec<Project>,
    /// In list order; empty until the Hub first shows.
    pub collections: Vec<Collection>,
    pub project: Option<ProjectId>,
    /// Of the current project, in tree preorder; `depth[i]` belongs to `nodes[i]`.
    pub nodes: Vec<Node>,
    /// The workspace whose nodes those are; `None` until the opened one's list has come.
    pub nodes_of: Option<ProjectId>,
    pub depth: Vec<usize>,
    places: RefCell<IdMap<NodeId, usize>>,
    threads: RefCell<Option<crate::derive::KeptThreads>>,
    pub selected: Option<NodeId>,
    /// The reply the selection just moved to because its turn started (`follow_turn`): the view
    /// takes it and follows that reply's stream. A user's move drops it.
    pub followed: Option<NodeId>,
    /// The message the selection was moved to by name (Up / Down, a card): the view takes it and
    /// scrolls there.
    pub named: Option<NodeId>,
    /// The chat closed last while the selection was in it: once it is gone the camera goes where
    /// the selection went.
    pub left: Option<NodeId>,
    pub mode: Mode,
    pub view: View,
    view_before_menu: View,
    prev_mode: Mode,
    pub prompt: Input,
    pub path_input: Input,
    /// Oldest first.
    pub permissions: Vec<PermissionRequest>,
    picked_card: Option<String>,
    /// The requests no window drew a card for ([`Model::cards_drawn`]).
    no_card: HashSet<String>,
    pub question_answers: HashMap<String, String>,
    pub option_cursor: usize,
    pub own_words: bool,
    pub ticked: Ticks,
    answers: Map<String, Value>,
    /// The request those two are for, and those of cards that gave way to another one meanwhile.
    answers_of: Option<String>,
    answers_kept: HashMap<String, HalfGiven>,
    picks: Option<(NodeId, Vec<usize>)>,
    pub status: String,
    pub model_name: Option<String>,
    /// Set by the view just before it submits. Empty: the daemon's defaults.
    pub turn_options: TurnOptions,
    pub context: std::collections::HashMap<NodeId, clerse_protocol::ContextUsage>,
    /// By window head node. Absent: not read yet.
    modes: std::collections::HashMap<NodeId, (clerse_protocol::PermissionMode, Option<Driver>)>,
    modes_asked: BTreeSet<NodeId>,
    /// The head of the daemon window each node belongs to, as the daemon named it (ADR 0013).
    daemon_windows: std::collections::HashMap<NodeId, NodeId>,
    commands: HashMap<(NodeId, AccountId), Vec<clerse_protocol::SlashCommand>>,
    commands_asked: BTreeSet<(NodeId, AccountId)>,
    /// Bumped whenever `commands` changes.
    commands_rev: u64,
    heard: heard::Heard,
    /// The lists the daemon has answered on this connection.
    listed: Vec<Call>,
    lists_again: Vec<Call>,
    /// The lists that could not be read, the second time neither: `u` asks for them.
    lists_failed: Vec<Call>,
    agents: crate::chat::agents::Book,
    shells: crate::chat::shells::Book,
    pub running_shells: Vec<clerse_protocol::Shell>,
    pub shell_ask: Option<shells::ShellAsk>,
    agent_chats: agents::AgentChats,
    pub asides: Vec<Aside>,
    pub views: Vec<clerse_protocol::View>,
    /// Texts of cards that the daemon has not confirmed (`state::notes`).
    unsaved: std::collections::BTreeMap<clerse_protocol::ViewId, notes::Unsaved>,
    /// The `view.create`s of texts by another window that ours went over; whether each is on its
    /// way.
    other_texts: Vec<(Call, bool)>,
    /// What has to go out for `unsaved`, `other_texts` and `again`.
    pub(crate) view_calls: Vec<Call>,
    /// Values the user set that did not get to the daemon, or nobody knows (`state::lost`).
    again: Vec<lost::Again>,
    /// Other calls that got no answer, until a list tells whether they were done.
    lost_clicks: Vec<lost::LostClick>,
    /// Those that were not done, and whether that is sure.
    lost_said: Vec<(&'static str, bool)>,
    /// Refused names, for their fields; whether it was the one in the tab.
    pub(crate) names_back: Vec<(NodeId, bool, String)>,
    /// Descriptions the daemon has not confirmed; whether each has to go again.
    abouts: std::collections::BTreeMap<NodeId, (String, bool)>,
    /// Bumped each time View content comes into `views`: while it is unchanged, so is each image
    /// (`viewer::ImageCache`).
    pub views_rev: u64,
    /// Per undone "add a Views window" (its undo entry): what opens its cards again.
    pub(super) closed_with: HashMap<u64, Vec<Call>>,
    /// By the node they are stored at; read with `plan_at`.
    pub plans: HashMap<NodeId, Vec<PlanTask>>,
    /// `None` until `canvas.get` answers. `set_layout` changes it at once and saves it.
    pub layout: Option<CanvasLayout>,
    /// `layout` is from before a `canvas.get` that has not answered: it shows, and nothing is saved
    /// over what the daemon has.
    pub(super) layout_old: bool,
    /// The layout as the daemon has it, as far as this window knows.
    pub(super) layout_stored: Option<CanvasLayout>,
    /// Another window had stored the canvas when this one's change came: the change goes on top of
    /// what the next `canvas.get` brings.
    pub(super) layout_refused: bool,
    /// Sections this window changed by itself, until the daemon has them: they never go on top of
    /// another window's.
    pub(super) layout_derived: HashMap<NodeId, SectionLayout>,
    /// `canvas.get` brought another layout than the one shown: a drag that began on that one ends
    /// unsaved.
    pub layout_came: bool,
    /// Answered here, `permission_resolved` still to come.
    answered: Vec<PermissionRequest>,
    pub left_popup: Option<LeftPopup>,
    pub undo: Undo,
    /// Until the workbench applies them.
    pub local_steps: Vec<crate::undo::Local>,
    pub btw_armed: bool,
    /// Refused or unsent `aside.ask`s (node, question), until the UI puts them back.
    pub refused_asks: Vec<(NodeId, String)>,
    /// Why a request was denied, by its id, where the denial did not arrive.
    lost_reasons: HashMap<String, Words>,
    /// What the user wrote in an answer on its way, by the request's id. Empty for an answer
    /// without words.
    sent_words: HashMap<String, Words>,
    /// Answers that did not arrive as far as anybody knows, by the request's id.
    lost_answers: HashMap<String, lost_answers::LostAnswer>,
    /// Those to requests of another database.
    pub(crate) set_aside: Vec<unsent::Unsent>,
    /// Another request has come under the id of one that was shown.
    pub(crate) card_replaced: bool,
    pub clear_busy: bool,
    cleared: Vec<NodeId>,
    files_answer: Option<(String, Vec<String>)>,
    /// The letters of the newest `project.files`: the daemon answers in parallel, so an older one's
    /// answer can come last.
    files_asked: Option<String>,
    /// `E`: the next Enter saves the composer text as this chat's description (its root node).
    pub desc_armed: Option<NodeId>,
    pub(crate) describing: BTreeSet<NodeId>,
    pub attachments: Vec<AttachmentInput>,
    pub(crate) fetched: Vec<(AttachmentId, Fetched)>,
    pub help: bool,
    pub connected: bool,
    pub loaded: bool,
    opening: Option<start::Opening>,
    pending_g: bool,
    first_message: Option<picked_mode::FirstMessage>,
    first_returned: Vec<picked_mode::FirstMessage>,
    picked_mode: picked_mode::Picked,
    /// The next send is `turn.resend` of this message.
    pub resend: Option<NodeId>,
    /// Lines (by their window ids) that go on in a docked branch shown in place, and which.
    pub in_place: HashMap<NodeId, NodeId>,
    /// Each turn call written and not answered yet.
    turns_out: Vec<TurnOut>,
    asks_out: Vec<TurnOut>,
    /// Turn calls and questions whose answer died with the connection, until a list tells.
    lost_sends: Vec<(TurnOut, Call)>,
    pub(crate) keys_to_box: bool,
    pub(crate) coming: coming::AllComing,
    shown_edits_out: Vec<(NodeId, String)>,
    pub(crate) shown_edits_back: Vec<(NodeId, String)>,
    cwd: String,
    pub home: Option<String>,
    /// Resolved once at start; empty where they cannot be resolved.
    pub daemon_paths: (String, String),
    error_status: Option<String>,
    /// Why the connection closed, for at most a second ([`Self::on_closed`]).
    pub(super) closed: Option<String>,
    unreachable: Option<NoDaemon>,
    pub pressed: Option<Press>,
    status_node: Option<(NodeId, String)>,
    pub menu: MenuState,
    /// `None` until the app calls `load_prefs`: tests never touch the data dir.
    prefs: Option<(std::path::PathBuf, crate::app::prefs::UiPrefs)>,
    /// The last `node.list` of every other project: events arrive for the current one only.
    pub menu_nodes: HashMap<ProjectId, Vec<Node>>,
    menu_agents: HashMap<ProjectId, Vec<Driver>>,
    /// The selection each workspace had when it was left.
    left_selection: HashMap<ProjectId, NodeId>,
    pub timeout_secs: Option<u64>,
    select_after_load: Option<NodeId>,
    pub opened_at_chat: bool,
    pub(crate) opened_on: start::OpenedOn,
    /// `menu_refresh` sent a `project.list` whose answer loads the other projects instead of
    /// opening the current one.
    menu_list_pending: bool,
    refused: Vec<Call>,
    pub(super) subscribed: Option<ProjectId>,
    pub pick_folder: bool,
    /// The Views that answered `view.create` calls. The daemon may have handed back one that stood
    /// already.
    pub views_made: Vec<clerse_protocol::ViewId>,
    pub first_texts: Vec<(NodeId, String)>,
    /// Replies moved into a note View whose `view.create` has not answered.
    pub reply_notes: Vec<(NodeId, String)>,
    pub clipboard: Option<String>,
    pub tz: crate::hub::live::when::Tz,
    pub system_tz: bool,
    /// `project_activity` per workspace on this connection.
    pub activity: HashMap<ProjectId, Option<i64>>,
    pub allow_rules: Vec<AllowRule>,
    pub folders: Vec<FolderAnswered>,
    folder_asks: HashMap<(ProjectId, Driver), folder::FolderAsk>,
    /// The agents that wait for the answer about their folder, of every workspace.
    folder_waits: Vec<clerse_protocol::Agent>,
    /// Messages that were not sent, each for the text box of the line its node is on: the workbench
    /// takes them.
    pub returned: Vec<(NodeId, Message)>,
    /// `global/questions_wait`, read when the Hub opens; None = the daemon default.
    pub questions_wait: Option<bool>,
    pub on_timeout: Option<String>,
    pub accounts: Vec<Account>,
    pub usage: Vec<AccountUsage>,
    pub cost_report: Option<CostReport>,
}

const ON_TIMEOUT: &str = "permission_on_timeout";

/// Whether a question of a CLI waits until the user answers.
const QUESTIONS_WAIT: &str = "questions_wait";

const MENU_SETTINGS: [&str; 4] = [
    "permission_timeout_secs",
    "model",
    ON_TIMEOUT,
    QUESTIONS_WAIT,
];

impl Model {
    pub fn new(cwd: &str) -> Self {
        let home = directories::BaseDirs::new().map(|d| d.home_dir().display().to_string());
        let daemon_paths = daemon_paths(home.as_deref());
        Model {
            projects: vec![],
            collections: vec![],
            project: None,
            nodes: vec![],
            nodes_of: None,
            depth: vec![],
            threads: Default::default(),
            places: RefCell::default(),
            selected: None,
            followed: None,
            named: None,
            left: None,
            mode: Mode::Normal,
            view: View::Canvas,
            view_before_menu: View::Canvas,
            prev_mode: Mode::Normal,
            prompt: Input::default(),
            path_input: Input::default(),
            permissions: vec![],
            picked_card: None,
            no_card: HashSet::new(),
            question_answers: HashMap::new(),
            option_cursor: 0,
            own_words: false,
            ticked: Ticks::default(),
            answers: Map::new(),
            answers_of: None,
            answers_kept: HashMap::new(),
            picks: None,
            status: "connecting to daemon…".into(),
            model_name: None,
            context: Default::default(),
            modes: HashMap::new(),
            modes_asked: BTreeSet::new(),
            heard: Default::default(),
            listed: vec![],
            lists_again: vec![],
            lists_failed: vec![],
            daemon_windows: HashMap::new(),
            commands: HashMap::new(),
            commands_asked: BTreeSet::new(),
            commands_rev: 0,
            agents: Default::default(),
            shells: Default::default(),
            running_shells: vec![],
            shell_ask: None,
            agent_chats: Default::default(),
            asides: vec![],
            views: vec![],
            unsaved: Default::default(),
            other_texts: vec![],
            view_calls: vec![],
            abouts: Default::default(),
            views_rev: 0,
            closed_with: HashMap::new(),
            plans: HashMap::new(),
            layout: None,
            layout_old: false,
            layout_stored: None,
            layout_refused: false,
            layout_derived: HashMap::new(),
            layout_came: false,
            answered: vec![],
            left_popup: None,
            undo: Undo::default(),
            local_steps: Vec::new(),
            btw_armed: false,
            refused_asks: vec![],
            lost_reasons: HashMap::new(),
            sent_words: HashMap::new(),
            lost_answers: HashMap::new(),
            set_aside: vec![],
            card_replaced: false,
            clear_busy: false,
            cleared: vec![],
            again: vec![],
            lost_clicks: vec![],
            lost_said: vec![],
            names_back: vec![],
            files_answer: None,
            files_asked: None,
            desc_armed: None,
            describing: BTreeSet::new(),
            attachments: vec![],
            fetched: vec![],
            turn_options: Default::default(),
            help: false,
            connected: false,
            loaded: false,
            opening: None,
            pending_g: false,
            first_message: None,
            first_returned: vec![],
            picked_mode: Default::default(),
            resend: None,
            cwd: cwd.to_string(),
            home,
            daemon_paths,
            error_status: None,
            closed: None,
            unreachable: None,
            pressed: None,
            status_node: None,
            in_place: HashMap::new(),
            turns_out: Vec::new(),
            asks_out: Vec::new(),
            lost_sends: Vec::new(),
            keys_to_box: false,
            coming: Default::default(),
            shown_edits_out: vec![],
            shown_edits_back: vec![],
            menu: MenuState::default(),
            prefs: None,
            menu_nodes: HashMap::new(),
            menu_agents: HashMap::new(),
            left_selection: HashMap::new(),
            timeout_secs: None,
            select_after_load: None,
            opened_at_chat: false,
            opened_on: Default::default(),
            menu_list_pending: false,
            refused: vec![],
            subscribed: None,
            pick_folder: false,
            views_made: vec![],
            first_texts: vec![],
            reply_notes: Vec::new(),
            clipboard: None,
            tz: Default::default(),
            system_tz: false,
            activity: HashMap::new(),
            allow_rules: vec![],
            folders: vec![],
            folder_asks: HashMap::new(),
            folder_waits: vec![],
            returned: vec![],
            questions_wait: None,
            on_timeout: None,
            accounts: vec![],
            usage: vec![],
            cost_report: None,
        }
    }

    pub fn set_error(&mut self, msg: String) {
        self.status = msg.clone();
        self.error_status = Some(msg);
    }

    /// `call` did not happen: puts back what the Hub moved for it ahead of the answer.
    pub(super) fn hub_refused(&mut self, call: &Call) {
        match call {
            Call::CollectionDelete { collection_id } => {
                menu_live::collection_refused(&mut self.menu, *collection_id)
            }
            Call::ProjectUpdateMany { .. } => menu_live::update_refused(&mut self.menu, call),
            _ => {}
        }
    }

    /// On the canvas status line and, while the Hub shows, in its toast.
    pub fn notice(&mut self, msg: String) {
        if self.view == View::Menu {
            self.menu.say(msg.clone());
        }
        self.set_error(msg);
    }

    fn refused(&mut self, call: &Call, e: &RpcError) {
        eprintln!("clerse: {}: {}", method_name(call), e.message);
        self.notice(sentence(&e.message));
    }

    fn unread(&mut self, call: &Call) {
        eprintln!("clerse: {}: the answer does not read", method_name(call));
        self.notice("Clerse could not read the daemon's answer".into());
    }

    fn scope_status(&mut self, node: NodeId) {
        self.status_node = Some((node, self.status.clone()));
    }

    pub fn status_scope(&self) -> Option<NodeId> {
        self.status_node
            .as_ref()
            .filter(|(_, s)| *s == self.status)
            .map(|(n, _)| *n)
    }

    pub fn status_is_error(&self) -> bool {
        self.error_status.as_deref() == Some(self.status.as_str())
    }

    /// `None`: not read yet.
    pub fn known_mode(&self, head: NodeId) -> Option<clerse_protocol::PermissionMode> {
        self.modes.get(&head).map(|&(mode, _)| mode)
    }

    /// True when this moved the window on: a `chat.clear` answer and its `chat_cleared` event say
    /// the same, and either can be first.
    fn remember_epoch(&mut self, head: NodeId, epoch: u32) -> bool {
        let Some(i) = self.index_of(head) else {
            return false;
        };
        let content = &mut self.nodes[i].content;
        let moved = epoch
            > content
                .window_session_epoch
                .unwrap_or(content.session_epoch);
        if moved {
            content.window_session_epoch = Some(epoch);
        }
        moved
    }

    fn on_cleared(&mut self, head: NodeId, epoch: u32) {
        if self.remember_epoch(head, epoch) {
            self.cleared.push(head);
            self.status = "chat cleared: your next message starts a fresh session".into();
            self.scope_status(head);
        }
    }

    /// Only the answer to the newest `query` is kept (`take_files_answer`).
    pub fn files_request(&mut self, query: &str) -> Option<Call> {
        let call = Call::ProjectFiles {
            project_id: self.project?,
            query: query.into(),
            limit: Some(crate::chat::mention::LIMIT),
        };
        self.files_asked = Some(query.into());
        Some(call)
    }

    /// Taken once.
    pub fn take_files_answer(&mut self) -> Option<(String, Vec<String>)> {
        self.files_answer.take()
    }

    /// Taken once.
    pub fn take_cleared(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.cleared)
    }

    pub fn take_clear_busy(&mut self) -> bool {
        std::mem::take(&mut self.clear_busy)
    }

    /// `cli`: the one a Bypass is for.
    fn remember_mode(
        &mut self,
        head: NodeId,
        mode: clerse_protocol::PermissionMode,
        cli: Option<Driver>,
    ) {
        self.modes.insert(head, (mode, cli));
    }

    fn remember_window(&mut self, node: NodeId, head: NodeId) {
        self.daemon_windows.insert(node, head);
    }

    pub fn daemon_window(&self, node: NodeId) -> Option<NodeId> {
        self.daemon_windows.get(&node).copied()
    }

    /// What is read of the chats before their events were asked for could change unheard, so it is
    /// read after.
    pub(super) fn listens(&self) -> bool {
        self.connected && self.subscribed == self.project
    }

    /// Once per tip and connection: a mode set while this client was away only reaches it this way.
    pub fn mode_request(&mut self, tip: NodeId) -> Option<Call> {
        if !self.listens() || !self.modes_asked.insert(tip) {
            return None;
        }
        Some(Call::ChatGetMode { node_id: tip })
    }

    pub fn slash_commands(
        &self,
        win: NodeId,
        account: AccountId,
    ) -> &[clerse_protocol::SlashCommand] {
        (self.root_of(win))
            .and_then(|root| self.commands.get(&(root, account)))
            .map_or(&[], Vec::as_slice)
    }

    /// Once per chat, account and connection.
    pub fn commands_request(&mut self, win: NodeId, account: AccountId) -> Option<Call> {
        let root = self.root_of(win)?;
        if !self.listens() || !self.commands_asked.insert((root, account)) {
            return None;
        }
        Some(Call::ChatCommands {
            node_id: root,
            account_id: Some(account),
        })
    }

    /// Until the accounts are known it is taken for Claude.
    pub fn driver_of(&self, node: NodeId) -> Driver {
        driver_and_agent(self.account_of(node)).0
    }

    /// "Claude", "Codex", else the account's own name.
    pub fn agent_of(&self, node: NodeId) -> &str {
        driver_and_agent(self.account_of(node)).1
    }

    pub fn cli_of(&self, account: AccountId) -> (Driver, &str) {
        driver_and_agent(self.accounts.iter().find(|a| a.id == account))
    }

    fn account_of(&self, node: NodeId) -> Option<&Account> {
        let own = || self.agent_chats.nodes().find(|n| n.id == node);
        let n = self.index_of(node).map(|i| &self.nodes[i]).or_else(own);
        let id = n?.account_id;
        self.accounts.iter().find(|a| a.id == id)
    }

    /// `None`: it has.
    pub fn lacks(&self, node: NodeId, what: Lack) -> Option<String> {
        lacks(&self.accounts, self.account_of(node)?.id, what)
    }

    /// True until the accounts are known.
    pub fn has_agents(&self, node: NodeId) -> bool {
        self.account_of(node).is_none_or(|a| a.capabilities.agents)
    }

    pub fn ask_models(&self) -> Vec<Call> {
        let known = |a: &&Account| self.connected && a.driver != Driver::Unknown;
        let ask = |a: &Account| Call::AccountModels { account_id: a.id };
        self.accounts.iter().filter(known).map(ask).collect()
    }

    pub fn commands_rev(&self) -> u64 {
        self.commands_rev
    }

    fn remember_commands(
        &mut self,
        of: (NodeId, AccountId),
        commands: Vec<clerse_protocol::SlashCommand>,
    ) {
        self.commands_asked.insert(of);
        if self.commands.get(&of) == Some(&commands) {
            return;
        }
        self.commands.insert(of, commands);
        self.commands_rev = self.commands_rev.wrapping_add(1);
    }

    /// The requests whose cards are drawn, oldest first. Those of other projects, of closed chats,
    /// or at a message no window shows are answered in the Hub.
    fn drawn_requests(&self) -> impl Iterator<Item = &PermissionRequest> {
        self.permissions.iter().filter(|p| {
            Some(p.project_id) == self.project
                && self.index_of(p.node_id).is_some()
                && !self.is_off_canvas(p.node_id)
                && !self.no_card.contains(&p.request_id)
        })
    }

    /// The canvas was made anew, with cards for the requests `drawn`: who has the keys follows.
    /// True: it has to be made once more.
    pub fn cards_drawn(&mut self, drawn: &HashSet<&str>) -> bool {
        let was = std::mem::take(&mut self.no_card);
        let without = self.drawn_requests().map(|p| p.request_id.as_str());
        let without = without.filter(|id| !drawn.contains(id)).map(String::from);
        self.no_card = without.collect();
        if self.no_card == was {
            return false;
        }
        if self.no_card.iter().any(|id| !was.contains(id)) {
            self.status = NO_CARD.into();
        }
        self.sync_modal();
        true
    }

    pub fn oldest_request(&self) -> Option<&PermissionRequest> {
        self.drawn_requests().next()
    }

    pub fn front_request(&self) -> Option<&str> {
        self.front().map(|p| p.request_id.as_str())
    }

    pub fn given(&self, id: &str) -> usize {
        self.half_given(id).1.len()
    }

    /// The request the keys answer: of the selected chat, the one whose card was clicked into, else
    /// the oldest. `None`: no key answers.
    pub fn front(&self) -> Option<&PermissionRequest> {
        let at = self.live_selected()?;
        let here = |p: &&PermissionRequest| p.node_id == at || self.same_window(at, p.node_id);
        let mut waits = self.drawn_requests().filter(here);
        let oldest = waits.next()?;
        let picked = |p: &&PermissionRequest| self.picked_card.as_ref() == Some(&p.request_id);
        if picked(&oldest) {
            return Some(oldest);
        }
        Some(waits.find(picked).unwrap_or(oldest))
    }

    /// The row of its cursor, its answers and its ticks.
    pub fn half_given(&self, id: &str) -> (usize, &Map<String, Value>, &Ticks) {
        static NONE: std::sync::LazyLock<(Map<String, Value>, Ticks)> =
            std::sync::LazyLock::new(Default::default);
        if self.answers_of.as_deref() == Some(id) {
            return (self.option_cursor, &self.answers, &self.ticked);
        }
        match self.answers_kept.get(id) {
            Some((cursor, answers, ticks)) => (*cursor, answers, ticks),
            None => (0, &NONE.0, &NONE.1),
        }
    }

    pub fn messages(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().chain(self.agent_chats.nodes())
    }

    pub fn message(&self, id: NodeId) -> Option<&Node> {
        (self.kept_place(id).map(|i| &self.nodes[i]))
            .or_else(|| self.agent_chats.nodes().find(|n| n.id == id))
            .or_else(|| self.index_of(id).map(|i| &self.nodes[i]))
    }

    /// Each window asks on each derive, so the places are kept.
    pub fn index_of(&self, id: NodeId) -> Option<usize> {
        self.kept_place(id).or_else(|| {
            let at = self.nodes.iter().position(|n| n.id == id)?;
            let places = self.nodes.iter().enumerate().map(|(i, n)| (n.id, i));
            *self.places.borrow_mut() = places.collect();
            Some(at)
        })
    }

    fn kept_place(&self, id: NodeId) -> Option<usize> {
        let stands = |i: &usize| self.nodes.get(*i).is_some_and(|n| n.id == id);
        self.places.borrow().get(&id).copied().filter(stands)
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.selected.and_then(|id| self.index_of(id))
    }

    pub fn current_project(&self) -> Option<&Project> {
        self.projects.iter().find(|p| Some(p.id) == self.project)
    }
}

/// A turn call or an `aside.ask` on its way ([`Model::batch_tokens`]).
#[derive(Debug, Clone, Copy)]
struct TurnOut {
    from: NodeId,
    /// A `turn.resend`: the attempt that stood when it was written.
    stood: Option<NodeId>,
    /// The newest node (or aside) there was then.
    newest: NodeId,
    /// Once it is lost: the request it was.
    request: u64,
}

impl TurnOut {
    /// Whether `n` is the message that `call`, which went from node `from`, made.
    fn made(&self, from: &Node, call: &Call, n: &Node) -> bool {
        if let Some(id) = n.content.send_id {
            return id == self.request;
        }
        let says = |prompt: &str| n.content.text.trim() == prompt.trim();
        let new = n.id > self.newest;
        n.role == Role::User
            && n.status != NodeStatus::Draft
            && match call {
                Call::TurnSend { prompt, .. } => {
                    (new && n.parent_id == Some(from.id) || n.id == from.id) && says(prompt)
                }
                Call::TurnResend { prompt, .. } => {
                    new && n.content.resend_of == Some(from.content.resend_of.unwrap_or(from.id))
                        && prompt.as_deref().is_none_or(says)
                }
                _ => false,
            }
    }
}

pub use answer::{Left, leaves_question};
pub use no_daemon::{NoDaemon, Press};

pub use clerse_protocol::is_task_tool;

fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Option<T> {
    serde_json::from_value(v).ok()
}

fn first_line_of(text: &str) -> &str {
    text.trim().lines().next().unwrap_or("")
}

pub(crate) fn sentence(why: &str) -> String {
    let mut rest = why.chars();
    match rest.next() {
        Some(first) => first.to_uppercase().chain(rest).collect(),
        None => String::new(),
    }
}

fn method_name(call: &Call) -> String {
    serde_json::to_value(call)
        .ok()
        .and_then(|v| v.get("method").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| "request".into())
}

mod about;
mod agents;
mod answer;
pub use about::{DESCRIPTION_MAX, edited};
mod chats;
pub(crate) use chats::ADD_VIEWS_WINDOW;
pub(crate) mod coming;
mod daemon;
mod folder;
mod heard;
mod keys;
pub mod looks;
mod lost;
mod lost_answers;
mod nav;
pub mod no_daemon;
mod notes;
mod picked_mode;
mod send;
pub(crate) use send::inherited_options;
pub mod shells;
pub mod side_windows;
mod start;
pub(crate) use start::OpenedOn;
pub mod unsent;

#[cfg(test)]
pub(crate) mod tests;
