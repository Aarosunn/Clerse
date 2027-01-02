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
    ToolPermission, TurnOptions, TurnStarted, ViewId, preorder,
};
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::chat::queue::Message;
use crate::chat::slash::Said;
use crate::chat::text_pos::{ceil_boundary, next_boundary, prev_boundary};
use crate::derive::{Lack, lacks, plain_line, short};
use crate::hub::live::{self as menu_live, Action, Editing, Layer, MenuState};
use crate::undo::{Entry, Listed, Placements, Surface, Token, Undo};
pub use nav::ComesBy;
pub use picked_mode::Wrote;

pub type IdMap<K, V> = HashMap<K, V, rustc_hash::FxBuildHasher>;
pub type IdSet<K> = HashSet<K, rustc_hash::FxBuildHasher>;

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
pub enum Fetched {
    Data(String),
    Gone,
    Refused,
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftPopup {
    Views,
    Btw(BtwMode),
    Side(side_windows::SideKey),
    Remote(NodeId),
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
            k if k.chars().count() == 1 || !k.is_ascii() => self.insert(k),
            _ => return false,
        }
        true
    }
}

type Words = (NodeId, String);

pub type HalfGiven = (usize, Map<String, Value>, Ticks);

#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub question: String,
    pub header: String,
    pub options: Vec<(String, String)>,
    pub optional: bool,
    pub typed: bool,
    pub several: bool,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Ticks {
    pub options: std::collections::BTreeSet<usize>,
    pub words: Option<String>,
    pub none: bool,
}

pub fn chosen(answers: &Map<String, Value>, qs: &[Question]) -> String {
    let headed = qs.len() > 1;
    let mut all = vec![];
    for (question, said) in answers {
        let q = qs.iter().find(|q| q.question == *question);
        let own = |said: &str| q.is_some_and(|q| q.options.iter().all(|o| o.0 != said));
        let said = match said {
            Value::Array(several) => &several[..],
            one => std::slice::from_ref(one),
        };
        let said: Vec<_> = (said.iter().filter_map(Value::as_str))
            .map(|s| match own(s) {
                true => format!("\u{201c}{s}\u{201d}"),
                false => s.to_string(),
            })
            .collect();
        if said.is_empty() {
            continue;
        }
        let said = said.join(", ");
        let header = q.map(|q| &q.header).filter(|h| !h.trim().is_empty());
        all.push(match headed {
            true => format!("{}: {said}", heading(header.unwrap_or(question))),
            false => said,
        });
    }
    all.join(if headed { " \u{b7} " } else { ", " })
}

const HEADING_CHARS: usize = 40;

fn heading(text: &str) -> String {
    plain_line(&short(text, HEADING_CHARS))
}

pub(crate) const LEAVE_EMPTY: &str = "leave it empty";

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

/// The pause in the typing before a card at the front takes a key (ADR 0012, "a letter typed as text").
pub const MODAL_GRACE_MS: u64 = 600;

pub const GUARD_LOOK_MS: u64 = 100;

#[derive(Debug, Default)]
pub struct ModalGuard {
    front: Option<(String, usize)>,
    since_ms: u64,
    seen: Option<Instant>,
    key_swallowed: bool,
}

impl ModalGuard {
    pub fn is_for(&self, front: Option<(&str, usize)>) -> bool {
        self.front.as_ref().map(|(id, n)| (id.as_str(), *n)) == front
    }

    pub fn sync(&mut self, front: Option<(&str, usize)>, now_ms: u64) {
        if !self.is_for(front) {
            self.front = front.map(|(id, n)| (id.to_string(), n));
            self.begin(now_ms);
        }
    }

    pub fn restart(&mut self, now_ms: u64, at: Instant) {
        self.look(now_ms, at);
        self.begin(now_ms);
    }

    fn begin(&mut self, now_ms: u64) {
        self.key_swallowed &= !self.paused(now_ms);
        self.since_ms = now_ms;
    }

    pub fn look(&mut self, now_ms: u64, at: Instant) {
        let seen = self.seen.replace(at).unwrap_or(at);
        let unseen = at.saturating_duration_since(seen).as_millis() as u64;
        let held = now_ms.saturating_sub(self.since_ms);
        let hung = unseen.min(held).saturating_sub(2 * GUARD_LOOK_MS);
        if self.blocks(now_ms - hung) {
            self.since_ms += hung;
        }
    }

    pub fn blocks(&self, now_ms: u64) -> bool {
        self.front.is_some() && !self.paused(now_ms)
    }

    fn paused(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.since_ms) >= MODAL_GRACE_MS
    }

    pub fn swallowed(&mut self, key: &str) {
        self.key_swallowed |= key == "enter" || key.chars().count() == 1;
    }

    pub fn clicked(&mut self) {
        self.key_swallowed = false;
    }

    pub fn lets_into_the_box(&self) -> bool {
        !self.key_swallowed
    }
}

pub struct Model {
    pub projects: Vec<Project>,
    pub collections: Vec<Collection>,
    pub project: Option<ProjectId>,
    pub nodes: Vec<Node>,
    pub nodes_of: Option<ProjectId>,
    pub depth: Vec<usize>,
    places: RefCell<IdMap<NodeId, usize>>,
    threads: RefCell<Option<crate::derive::KeptThreads>>,
    pub selected: Option<NodeId>,
    pub followed: Option<NodeId>,
    pub named: Option<ComesBy>,
    pub wrote: Vec<Wrote>,
    pub opened_by_user: bool,
    pub left: Option<NodeId>,
    pub mode: Mode,
    pub view: View,
    view_before_menu: View,
    prev_mode: Mode,
    pub prompt: Input,
    pub path_input: Input,
    pub permissions: Vec<PermissionRequest>,
    picked_card: Option<String>,
    no_card: HashSet<String>,
    pub option_cursor: usize,
    pub own_words: bool,
    pub ticked: Ticks,
    answers: Map<String, Value>,
    answers_of: Option<String>,
    answers_kept: HashMap<String, HalfGiven>,
    picks: Option<(NodeId, Vec<usize>)>,
    pub status: String,
    pub model_name: Option<String>,
    pub turn_options: TurnOptions,
    pub context: std::collections::HashMap<NodeId, clerse_protocol::ContextUsage>,
    modes: std::collections::HashMap<NodeId, (clerse_protocol::PermissionMode, Option<Driver>)>,
    modes_asked: BTreeSet<NodeId>,
    remotes: remote::Remotes,
    chats_asked: HashSet<NodeId>,
    daemon_windows: std::collections::HashMap<NodeId, NodeId>,
    inboxes: inbox::Inboxes,
    pub(crate) schedules: schedules::Schedules,
    commands: HashMap<(NodeId, AccountId), Vec<clerse_protocol::SlashCommand>>,
    commands_asked: BTreeSet<(NodeId, AccountId)>,
    commands_rev: u64,
    heard: heard::Heard,
    pub listed: Vec<Call>,
    lists_again: Vec<Call>,
    lists_failed: Vec<Call>,
    agents: crate::chat::agents::Book,
    shells: crate::chat::shells::Book,
    pub running_shells: Vec<clerse_protocol::Shell>,
    pub shell_ask: Option<shells::ShellAsk>,
    agent_chats: agents::AgentChats,
    outputs: outputs::Outputs,
    pub asides: Vec<Aside>,
    pub views: Vec<clerse_protocol::View>,
    pub docked_files: crate::viewer::docked::DockedFiles,
    pub docked_turns: docked_turns::DockedTurns,
    unsaved: std::collections::BTreeMap<clerse_protocol::ViewId, notes::Unsaved>,
    cards_again: std::collections::BTreeMap<clerse_protocol::ViewId, u64>,
    other_texts: Vec<notes::Promised>,
    other_notes: Vec<unsent::Made>,
    typed_in_files: std::collections::BTreeMap<ViewId, files::Typed>,
    pub view_calls: Vec<Call>,
    not_linked: HashMap<ProjectId, Vec<(String, String)>>,
    again: Vec<lost::Again>,
    lost_clicks: Vec<lost::LostClick>,
    /// Those that were not done, and whether that is sure.
    lost_said: Vec<(&'static str, bool)>,
    not_arrived: Vec<&'static str>,
    /// Refused names, for their fields; whether it was the one in the tab.
    pub names_back: Vec<(NodeId, bool, String)>,
    /// Descriptions the daemon has not confirmed; whether each has to go again.
    abouts: std::collections::BTreeMap<NodeId, (String, bool)>,
    pub views_rev: u64,
    pub(super) closed_with: HashMap<u64, Vec<Call>>,
    pub plans: HashMap<NodeId, Vec<PlanTask>>,
    pub layout: Option<CanvasLayout>,
    pub(super) layout_old: bool,
    pub(super) layout_stored: Option<CanvasLayout>,
    pub(super) layout_refused: bool,
    pub(super) layout_derived: HashMap<NodeId, SectionLayout>,
    pub layout_came: bool,
    answered: Vec<PermissionRequest>,
    answered_elsewhere: HashSet<String>,
    pub left_popup: Option<LeftPopup>,
    pub undo: Undo,
    pub local_steps: Vec<crate::undo::Local>,
    pub refused_asks: Vec<(NodeId, Option<unsent::Card>, String)>,
    pub figure_asks: HashMap<AsideId, crate::figures::change::Ask>,
    pub figure_answers: HashMap<AsideId, crate::figures::change::Change>,
    pub(crate) figures_caught_up: HashSet<ProjectId>,
    lost_reasons: HashMap<String, Words>,
    sent_words: HashMap<String, Words>,
    lost_answers: HashMap<String, lost_answers::LostAnswer>,
    pub set_aside: Vec<unsent::Unsent>,
    pub(crate) card_replaced: bool,
    pub clear_busy: Option<(NodeId, Said)>,
    cleared: Vec<NodeId>,
    session_lines: Vec<(NodeId, Result<String, String>)>,
    pub(crate) resume: resume::Resume,
    files_answer: Option<(String, clerse_protocol::ProjectFiles)>,
    files_asked: Option<Call>,
    pub desc_armed: Option<NodeId>,
    pub elsewhere: elsewhere::Elsewhere,
    pub(crate) describing: BTreeSet<NodeId>,
    pub attachments: Vec<AttachmentInput>,
    pub fetched: Vec<(AttachmentId, Fetched)>,
    pub help: bool,
    pub connected: bool,
    pub loaded: bool,
    opening: Option<start::Opening>,
    writes_when_loaded: Option<ProjectId>,
    pending_g: bool,
    first_message: Option<picked_mode::FirstMessage>,
    first_returned: Vec<picked_mode::FirstMessage>,
    picked_mode: picked_mode::Picked,
    pub resend: Option<NodeId>,
    pub in_place: HashMap<NodeId, NodeId>,
    pub hidden: HashSet<NodeId>,
    turns_out: Vec<TurnOut>,
    pub(crate) asks_out: Vec<TurnOut>,
    lost_sends: Vec<(TurnOut, Call)>,
    fixes: fixes::Fixes,
    pub keys_to_box: bool,
    pub coming: coming::AllComing,
    pub(crate) canvas: canvas::Canvas,
    wipes: wipe::Wipes,
    erasing: erase::Erasing,
    repos: repos::Repos,
    copies: copies::Copies,
    copy_cards: copy_cards::CopyCards,
    shown_edits_out: Vec<(NodeId, String)>,
    pub shown_edits_back: Vec<(NodeId, String)>,
    cwd: String,
    pub home: Option<String>,
    pub daemon_paths: (String, String),
    of: machine::Of,
    error_status: Option<String>,
    pub(super) closed: Option<String>,
    unreachable: Option<NoDaemon>,
    unreachable_when_late: Option<NoDaemon>,
    pub pressed: Option<Press>,
    status_node: Option<(NodeId, String)>,
    stopping: Option<(stopping::Stoppable, String)>,
    pub menu: MenuState,
    prefs: Option<(std::path::PathBuf, crate::app::prefs::UiPrefs)>,
    pub menu_nodes: HashMap<ProjectId, Vec<Node>>,
    menu_agents: HashMap<ProjectId, Vec<Driver>>,
    left_selection: HashMap<ProjectId, NodeId>,
    pub timeout_secs: Option<u64>,
    select_after_load: Option<NodeId>,
    pub opened_at_chat: bool,
    pub opened_on: start::OpenedOn,
    menu_list_pending: bool,
    refused: Vec<Call>,
    pub(super) subscribed: Option<ProjectId>,
    pub updates: crate::app::client::updates::Updates,
    pub views_made: Vec<clerse_protocol::ViewId>,
    pub first_texts: Vec<(NodeId, String)>,
    pub reply_notes: Vec<(NodeId, String)>,
    pub clipboard: Option<String>,
    pub tz: crate::hub::live::when::Tz,
    pub system_tz: bool,
    pub clock: fn() -> i64,
    pub habits: crate::app::later::Habits,
    pub activity: HashMap<ProjectId, Option<i64>>,
    pub allow_rules: Vec<AllowRule>,
    pub folders: Vec<FolderAnswered>,
    folder_asks: BTreeMap<folder::AskedFolder, folder::FolderAsk>,
    folder_waits: Vec<clerse_protocol::Agent>,
    pub returned: Vec<(NodeId, Message)>,
    pub went_on: Vec<(NodeId, Message)>,
    pub questions_wait: Option<bool>,
    pub figures: Option<bool>,
    pub agent_talk: Option<crate::chat::agents::AgentTalk>,
    agent_settings: menu_live::AgentSettings,
    pub on_timeout: Option<String>,
    pub accounts: Vec<Account>,
    pub usage: Vec<AccountUsage>,
    pub cost_report: Option<CostReport>,
}

const UNREAD: &str = "Clerse could not read the daemon's answer";

const ON_TIMEOUT: &str = "permission_on_timeout";

const QUESTIONS_WAIT: &str = "questions_wait";

const FIGURES: &str = "figures";

pub(crate) const AGENT_TALK: &str = "agent_talk";

const MENU_SETTINGS: [&str; 6] = [
    "permission_timeout_secs",
    "model",
    ON_TIMEOUT,
    QUESTIONS_WAIT,
    FIGURES,
    AGENT_TALK,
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
            wrote: vec![],
            opened_by_user: false,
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
            inboxes: inbox::Inboxes::default(),
            schedules: Default::default(),
            chats_asked: HashSet::new(),
            heard: Default::default(),
            listed: vec![],
            lists_again: vec![],
            lists_failed: vec![],
            remotes: Default::default(),
            daemon_windows: HashMap::new(),
            commands: HashMap::new(),
            commands_asked: BTreeSet::new(),
            commands_rev: 0,
            agents: Default::default(),
            shells: Default::default(),
            running_shells: vec![],
            shell_ask: None,
            agent_chats: Default::default(),
            outputs: Default::default(),
            asides: vec![],
            views: vec![],
            docked_files: Default::default(),
            docked_turns: Default::default(),
            unsaved: Default::default(),
            cards_again: Default::default(),
            other_texts: vec![],
            other_notes: vec![],
            typed_in_files: Default::default(),
            view_calls: vec![],
            not_linked: HashMap::new(),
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
            answered_elsewhere: HashSet::new(),
            left_popup: None,
            undo: Undo::default(),
            local_steps: Vec::new(),
            refused_asks: vec![],
            figure_asks: Default::default(),
            figure_answers: Default::default(),
            figures_caught_up: Default::default(),
            lost_reasons: HashMap::new(),
            sent_words: HashMap::new(),
            lost_answers: HashMap::new(),
            set_aside: vec![],
            card_replaced: false,
            clear_busy: None,
            cleared: vec![],
            session_lines: vec![],
            again: vec![],
            lost_clicks: vec![],
            lost_said: vec![],
            not_arrived: vec![],
            names_back: vec![],
            resume: Default::default(),
            files_answer: None,
            files_asked: None,
            desc_armed: None,
            elsewhere: Default::default(),
            describing: BTreeSet::new(),
            attachments: vec![],
            fetched: vec![],
            turn_options: Default::default(),
            help: false,
            connected: false,
            loaded: false,
            opening: None,
            writes_when_loaded: None,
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
            unreachable_when_late: None,
            pressed: None,
            of: Default::default(),
            status_node: None,
            stopping: None,
            in_place: HashMap::new(),
            hidden: HashSet::new(),
            turns_out: Vec::new(),
            asks_out: Vec::new(),
            lost_sends: Vec::new(),
            fixes: Default::default(),
            keys_to_box: false,
            coming: Default::default(),
            canvas: Default::default(),
            wipes: Default::default(),
            erasing: Default::default(),
            repos: Default::default(),
            copies: Default::default(),
            copy_cards: Default::default(),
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
            updates: Default::default(),
            views_made: vec![],
            first_texts: vec![],
            reply_notes: Vec::new(),
            clipboard: None,
            tz: Default::default(),
            system_tz: false,
            clock: unix_ms,
            habits: Default::default(),
            activity: HashMap::new(),
            allow_rules: vec![],
            folders: vec![],
            folder_asks: BTreeMap::new(),
            folder_waits: vec![],
            returned: vec![],
            went_on: vec![],
            questions_wait: None,
            figures: None,
            agent_talk: None,
            agent_settings: Default::default(),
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

    pub(super) fn hub_refused(&mut self, call: &Call) {
        match call {
            Call::CollectionDelete { collection_id } => {
                menu_live::collection_refused(&mut self.menu, *collection_id);
            }
            Call::ProjectUpdateMany { .. } => menu_live::update_refused(&mut self.menu, call),
            _ => {}
        }
    }

    pub fn notice(&mut self, msg: String) {
        if self.view == View::Menu {
            self.menu.say(msg.clone());
        }
        self.set_error(msg);
    }

    fn refused(&mut self, call: &Call, e: &RpcError) {
        eprintln!("clerse: {}: {}", method_name(call), e.message);
        self.notice(sentence(&e.message));
        let formula = fixes::formula_asked(call).map(|(node, _)| node);
        let from = (unsent::says_from(call).or(formula)).filter(|id| self.own_line(*id).is_some());
        self.scope_status(from);
    }

    fn unread(&mut self, call: &Call) {
        eprintln!("clerse: {}: the answer does not read", method_name(call));
        self.notice(UNREAD.into());
    }

    pub fn scope_status(&mut self, node: Option<NodeId>) {
        self.status_node = node.map(|n| (n, self.status.clone()));
    }

    fn turn_ended(&mut self, node: NodeId) {
        if self.says_under(node) {
            self.status.clear();
        }
    }

    fn says_under(&self, node: NodeId) -> bool {
        let under = self.status_scope().or(self.selected);
        under.is_none_or(|at| self.same_window(node, at))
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

    pub fn known_mode(&self, head: NodeId) -> Option<clerse_protocol::PermissionMode> {
        self.modes.get(&head).map(|&(mode, _)| mode)
    }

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
            self.elsewhere.answered(head, false);
            self.status = "chat cleared: your next message starts a fresh session".into();
            self.scope_status(Some(head));
        }
    }

    pub fn files_request(&mut self, query: &str, chat: Option<NodeId>) -> Option<Call> {
        let call = Call::ProjectFiles {
            project_id: self.project?,
            node_id: chat.filter(|id| self.index_of(*id).is_some()),
            query: query.into(),
            limit: Some(crate::chat::mention::LIMIT),
        };
        self.files_asked = Some(call.clone());
        Some(call)
    }

    pub fn forget_files(&mut self) {
        (self.files_asked, self.files_answer) = (None, None);
    }

    pub fn take_files_answer(&mut self) -> Option<(String, clerse_protocol::ProjectFiles)> {
        self.files_answer.take()
    }

    pub fn take_cleared(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.cleared)
    }

    pub fn take_session_lines(&mut self) -> Vec<(NodeId, Result<String, String>)> {
        std::mem::take(&mut self.session_lines)
    }

    pub fn take_clear_busy(&mut self) -> Option<(NodeId, Said)> {
        self.clear_busy.take()
    }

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

    pub(super) fn listens(&self) -> bool {
        self.connected && self.subscribed == self.project
    }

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

    pub fn driver_of(&self, node: NodeId) -> Driver {
        driver_and_agent(self.account_of(node)).0
    }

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

    pub fn lacks(&self, node: NodeId, what: Lack) -> Option<String> {
        lacks(&self.accounts, self.account_of(node)?.id, what)
    }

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

    fn drawn_requests(&self) -> impl Iterator<Item = &PermissionRequest> {
        self.permissions.iter().filter(|p| {
            Some(p.project_id) == self.project
                && self.index_of(p.node_id).is_some()
                && !self.is_off_canvas(p.node_id)
                && !self.no_card.contains(&p.request_id)
        })
    }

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

#[derive(Debug, Clone, Copy)]
pub(crate) struct TurnOut {
    from: NodeId,
    pub(crate) view: Option<ViewId>,
    card: Option<unsent::Card>,
    stood: Option<NodeId>,
    newest: NodeId,
    request: u64,
}

impl TurnOut {
    fn made(&self, n: &Node) -> bool {
        n.content.send_id == Some(self.request)
    }
}

pub use answer::{Left, leaves_question};
pub use chats::root_of;
pub use no_daemon::{NoDaemon, Press};

pub use clerse_protocol::is_task_tool;

fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Option<T> {
    serde_json::from_value(v).ok()
}

pub fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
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
pub(crate) use agents::stops_alone_at;
mod answer;
pub mod away;
pub use about::DESCRIPTION_MAX;
pub(crate) mod canvas;
mod caught_up;
mod chat_read;
mod chats;
pub use chats::ADD_VIEWS_WINDOW;
pub mod coming;
mod copies;
pub mod copy;
pub mod copy_cards;
pub(crate) use copies::Worker;
mod daemon;
pub mod docked_turns;
pub mod elsewhere;
pub mod erase;
pub mod files;
mod fixes;
mod folder;
pub use folder::{AskedFolder, FolderWait};
pub use inbox::AskingChat;
mod heard;
mod inbox;
mod keys;
pub mod looks;
mod lost;
pub(crate) use lost::sets_a_value;
mod lost_answers;
pub(crate) use lost_answers::same_request;
mod machine;
pub use machine::{FarPath, MachineKey};
mod nav;
pub mod no_daemon;
mod notes;
mod outputs;
pub(crate) mod own_words;
mod picked_mode;
mod remote;
mod repos;
pub(crate) use repos::folder_of;
mod resume;
pub mod schedules;
mod send;
pub(crate) use send::{Answered, inherited_options};
pub mod shells;
pub mod side_windows;
mod start;
pub use start::OpenedOn;
mod stopping;
pub use stopping::Stoppable;
pub mod unsent;
pub mod wipe;
mod wiped_text;

#[cfg(test)]
pub(crate) mod tests;
