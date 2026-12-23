//! Everything the window shows, as plain data, plus the rules that change it.
//!
//! No gpui in here on purpose: keys, daemon events and daemon responses all go
//! through `Model` methods that return the protocol calls to send, so the whole
//! UI behaviour is unit-testable without a window or a socket.
//!
//! Key names (what `Model::key` receives): a printable character is itself
//! (`"j"`, `"G"`, `"+"`, `" "`); named keys are `"enter"`, `"escape"`,
//! `"backspace"`, `"delete"`, `"left"`, `"right"`, `"up"`, `"down"`, `"home"`,
//! `"end"`; control chords are `"ctrl-n"` etc.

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
use crate::derive::{Lack, lacks};
use crate::hub::live::{self as menu_live, Action, Editing, Layer, MenuState};
use crate::terminal_text::shown;
use crate::undo::{Entry, Placements, Surface, Token, Undo};

/// A map by the daemon's ids, for what is built or read once per message on each frame of a reply:
/// small whole numbers of our own, so the quick hash does.
pub type IdMap<K, V> = HashMap<K, V, rustc_hash::FxBuildHasher>;
pub type IdSet<K> = HashSet<K, rustc_hash::FxBuildHasher>;

/// The CLI of an account and what the user calls who answers there. One that is not known (yet) is
/// taken for Claude.
fn driver_and_agent(account: Option<&Account>) -> (Driver, &str) {
    match account {
        Some(a) if a.driver == Driver::Unknown => (a.driver, &a.name),
        a => {
            let driver = a.map_or(Driver::Claude, |a| a.driver);
            (driver, crate::derive::agent_name(driver))
        }
    }
}

/// The top-level view in live mode (`c`, `tab`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Canvas,
    Menu,
}

/// What came of asking the daemon for an attachment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fetched {
    /// Its `data`: a picture's base64.
    Data(String),
    /// The daemon does not have it.
    Refused,
    /// No answer will come: the connection went.
    Lost,
}

/// The popups that grow out of a chat's left edge (artifact `.vlib`, `.cside`, `.tpanel`): only
/// one is open at a time, so it is one field of the model, not a flag each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftPopup {
    /// The chat's Views list (`a`, the left radial's Views button).
    Views,
    /// The btw panel (`+` > btw, `B`, the left radial's clock): one panel, two modes.
    Btw(BtwMode),
    /// The agents or shells of one chat or branch, which stays its own when the selection moves
    /// (the chip in a head, the left radial).
    Side(side_windows::SideKey),
    /// The tool panel of a finished group of reads or searches (a click on its line).
    Tools,
}

/// What the btw panel shows (`#side-q`: its `data-hv` attribute).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BtwMode {
    /// The box and the answer to what was asked.
    Ask,
    /// The window's past btws as a list, `open` the one shown in full (one at a time).
    History { open: Option<AsideId> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Insert,
    /// A permission request is on screen; only its keys work.
    Modal,
    /// The one-line "add project path" input (ctrl-n).
    AddProject,
}

/// A one-line text field: the text and a cursor (a byte offset on a char boundary).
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
        // ponytail: one-line field; pasted newlines become spaces. Multi-line prompts
        // need a real editor element.
        let s = s.replace(['\n', '\r'], " ");
        self.text.insert_str(self.cursor, &s);
        self.cursor += s.len();
    }

    fn prev_boundary(&self) -> usize {
        self.text[..self.cursor]
            .char_indices()
            .last()
            .map_or(0, |(i, _)| i)
    }

    fn next_boundary(&self) -> usize {
        self.text[self.cursor..]
            .chars()
            .next()
            .map_or(self.cursor, |c| self.cursor + c.len_utf8())
    }

    /// Handles an editing key; returns false if the key is not an editing key.
    fn edit(&mut self, key: &str) -> bool {
        match key {
            "backspace" => {
                let at = self.prev_boundary();
                self.text.replace_range(at..self.cursor, "");
                self.cursor = at;
            }
            "delete" => {
                let end = self.next_boundary();
                self.text.replace_range(self.cursor..end, "");
            }
            "left" => self.cursor = self.prev_boundary(),
            "right" => self.cursor = self.next_boundary(),
            "home" | "ctrl-a" => self.cursor = 0,
            "end" | "ctrl-e" => self.cursor = self.text.len(),
            "ctrl-u" => {
                self.text.replace_range(..self.cursor, "");
                self.cursor = 0;
            }
            // A single char, or a multi-codepoint cluster (emoji, combining marks):
            // every key name is ASCII, so non-ASCII text can't be one.
            k if k.chars().count() == 1 || !k.is_ascii() => self.insert(k),
            _ => return false,
        }
        true
    }
}

/// What the user wrote for a request, and the message that asked.
type Words = (NodeId, String);

/// One question of an `AskUserQuestion` request, pulled out of its JSON input.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub question: String,
    pub header: String,
    /// `(label, description)`
    pub options: Vec<(String, String)>,
    /// It needs no answer: the last of `options` is [`LEAVE_EMPTY`], which gives none.
    pub optional: bool,
    /// It may be answered in the user's own words.
    pub typed: bool,
    /// It takes several answers: its rows are ticked, and "Done" sends them.
    pub several: bool,
}

/// What is ticked for a question that takes several answers, until it is sent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ticks {
    /// By place in [`Question::options`].
    pub options: std::collections::BTreeSet<usize>,
    /// The user's own words, "Other\u{2026}".
    pub words: Option<String>,
    /// Enter came with nothing ticked: the card says why nothing went out.
    pub none: bool,
}

/// `answers` to `qs` as one reads them. The user's own words stand in quotes: a comma in them does not
/// begin another answer.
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
        // Claude Code offers "Other" with every question, without saying so.
        qs.iter_mut().for_each(|q| q.typed = true);
    }
    qs
}

/// The questions in a `question` call's input.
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

/// A request waits at a message that no window shows.
const NO_CARD: &str =
    "a request waits at a message that is not shown: answer it in the Hub, Waiting";

/// An AskUserQuestion with at least one question; anything else (including a
/// malformed one) gets the plain allow/deny modal.
pub fn is_question(req: &PermissionRequest) -> bool {
    req.kind == ToolKind::Question && !questions(req).is_empty()
}

/// `~` / `~/x` → home directory; anything else unchanged.
pub fn expand_tilde(path: &str, home: Option<&str>) -> String {
    match (home, path.strip_prefix('~')) {
        (Some(h), Some("")) => h.to_string(),
        (Some(h), Some(rest)) if rest.starts_with('/') => {
            format!("{}{rest}", h.trim_end_matches('/'))
        }
        _ => path.to_string(),
    }
}

/// The socket and data paths for display. `clerse_protocol` panics when it has neither a home
/// nor an override, so those cases show nothing.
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

/// The inverse of [`expand_tilde`] for display: a path under `home` starts with `~`; anything
/// else is unchanged.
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

/// Ignores keys right after a permission modal's front request changes, so a
/// keystroke aimed at something else can't answer it. Clock is injected.
pub const MODAL_GRACE_MS: u64 = 600;

#[derive(Debug, Default)]
pub struct ModalGuard {
    /// The request, and how many of its questions have an answer: the next one is as new as a card.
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

    /// A key was dropped: the pause starts again, so a text typed on without looking never gets
    /// to the card, however long it is.
    pub fn restart(&mut self, now_ms: u64) {
        self.since_ms = now_ms;
    }

    pub fn blocks(&self, now_ms: u64) -> bool {
        self.front.is_some() && now_ms.saturating_sub(self.since_ms) < MODAL_GRACE_MS
    }
}

pub struct Model {
    /// Every workspace, archived ones included (the lists filter them).
    pub projects: Vec<Project>,
    /// The collections workspaces are in (`collection.list`, then `collections_updated`), in list
    /// order. Loaded for the Hub: empty until it first shows.
    pub collections: Vec<Collection>,
    pub project: Option<ProjectId>,
    /// Current project's nodes in tree preorder; `depth[i]` belongs to `nodes[i]`.
    pub nodes: Vec<Node>,
    /// The workspace whose nodes those are; `None` until the opened one's list has come.
    pub nodes_of: Option<ProjectId>,
    pub depth: Vec<usize>,
    /// Where messages were found in `nodes` ([`Model::index_of`]).
    places: RefCell<IdMap<NodeId, usize>>,
    /// The threads of `nodes` when they were last asked for ([`Model::line_of`]).
    threads: RefCell<Option<crate::derive::KeptThreads>>,
    pub selected: Option<NodeId>,
    /// The reply the selection just moved to by itself because its turn started (`follow_turn`):
    /// the view takes it (`Workbench::refresh`) and follows that reply's stream. A user move
    /// (`select`: j/k, a click) drops it, and moving onto a streaming reply never sets it, so
    /// that move only scrolls to the reply.
    pub followed: Option<NodeId>,
    /// The selection was moved to this message because it was asked for: Up / Down, a card. The view
    /// takes it and scrolls there. Any other move to another window only goes to that chat, which
    /// stands as it was left.
    pub named: Option<NodeId>,
    /// The chat closed last while the selection was in it: once it is gone the camera goes to the
    /// chat the selection went to. Closing any other chat leaves the camera where it is.
    pub left: Option<NodeId>,
    pub mode: Mode,
    pub view: View,
    /// Where `tab` in the menu goes back to.
    view_before_menu: View,
    /// Where Esc/answering a modal returns to.
    prev_mode: Mode,
    pub prompt: Input,
    pub path_input: Input,
    /// Pending permission requests, oldest first ([`Model::front`]: the one the keys answer).
    pub permissions: Vec<PermissionRequest>,
    /// The request whose card was clicked into: it has the keys of its chat until it is gone.
    picked_card: Option<String>,
    /// The requests no window drew a card for when the canvas was last made ([`Model::cards_drawn`]).
    no_card: HashSet<String>,
    /// Answered AskUserQuestion choice labels by `tool_use_id` (M38: "You chose: X").
    pub question_answers: HashMap<String, String>,
    /// AskUserQuestion: highlighted option, and answers so far (question → label).
    pub option_cursor: usize,
    /// "Other…" of the front question was picked: the workbench takes this and opens its text field.
    pub own_words: bool,
    /// The ticks of the front request's question, when it takes several answers.
    pub ticked: Ticks,
    answers: Map<String, Value>,
    /// The request those two are for, and those of cards that gave way to another one meanwhile.
    answers_of: Option<String>,
    answers_kept: HashMap<String, (usize, Map<String, Value>, Ticks)>,
    /// The options picked so far on the card of a question a reply left (`answer`).
    picks: Option<(NodeId, Vec<usize>)>,
    pub status: String,
    /// The configured model (`settings.get global/model`), if any.
    pub model_name: Option<String>,
    /// The composer's model / effort / permission choices for the next send, set by the view from
    /// its per-thread controls just before it submits. Empty = send nothing, daemon defaults.
    pub turn_options: TurnOptions,
    /// Context snapshots by assistant node: the breakdown fetched with `context.usage` after the
    /// daemon's `context_usage` event. Absent = the daemon has none (header-only meter).
    pub context: std::collections::HashMap<NodeId, clerse_protocol::ContextUsage>,
    /// The daemon's stored permission mode by window head node (`chat.get_mode` / `chat.set_mode`
    /// answers, then `chat_mode_updated`). Absent = not read yet, shown as the default `ask`.
    /// The pill shows this and nothing optimistic.
    modes: std::collections::HashMap<NodeId, (clerse_protocol::PermissionMode, Option<Driver>)>,
    /// Shown chains' tips whose window this connection has read (asked once per tip; forgotten on
    /// a lost socket so every shown window is read again).
    modes_asked: BTreeSet<NodeId>,
    /// The head of the daemon window each node belongs to, as the daemon named it in a
    /// `chat.get_mode` / `chat.set_mode` / `chat.clear` answer for that node (ADR 0013). Kept
    /// across a lost socket (shown meanwhile); the next read replaces it.
    daemon_windows: std::collections::HashMap<NodeId, NodeId>,
    /// The slash commands an account's CLI reported in a chat, by chat root and account
    /// (`chat.commands`, then `chat_commands_updated`): the composer's `/` list. Absent = not read
    /// yet.
    commands: HashMap<(NodeId, AccountId), Vec<clerse_protocol::SlashCommand>>,
    /// The lists this connection has asked for (once each; forgotten on a lost socket).
    commands_asked: BTreeSet<(NodeId, AccountId)>,
    /// Bumped whenever `commands` changes (answer, event, or project switch), so the composer's
    /// `/` list only rebuilds and re-filters when the commands actually changed.
    commands_rev: u64,
    heard: heard::Heard,
    /// The lists the daemon has answered since it was connected ([`Model::settle_lost_steps`]).
    listed: Vec<Call>,
    /// Lists that were refused and asked once more, until they come.
    lists_again: Vec<Call>,
    /// Each chat's subagents (`agent.list`, then `agent_updated`) and its strip's state.
    agents: crate::chat::agents::Book,
    /// Each chat's background shells, and the output of those whose tab is open.
    shells: crate::chat::shells::Book,
    /// The shells that run in any project, as the daemon last said (`shell.running`): for the Hub.
    pub running_shells: Vec<clerse_protocol::Shell>,
    /// A step waits for the user's word about shells that run in what it deletes.
    pub shell_ask: Option<shells::ShellAsk>,
    /// What the agents whose windows are open did and said (`agent.nodes`, then the node events).
    agent_chats: agents::AgentChats,
    /// Side questions of the open project, newest first (`aside.list`, then events). The daemon
    /// keeps them across restarts; they are not nodes.
    pub asides: Vec<Aside>,
    /// Daemon Views of the open project, oldest first (`view.list`, then `view_updated` /
    /// `view_deleted` and the answers to this client's own `view.*` calls).
    pub views: Vec<clerse_protocol::View>,
    /// Texts of cards that the daemon has not confirmed (`state::notes`).
    unsaved: std::collections::BTreeMap<clerse_protocol::ViewId, notes::Unsaved>,
    /// The `view.create`s of texts by another window that ours went over, until each is made;
    /// whether it is on its way.
    other_texts: Vec<(Call, bool)>,
    /// What has to go out for those two, and for `again`.
    pub(crate) view_calls: Vec<Call>,
    /// Values the user set that did not get to the daemon, or nobody knows (`state::lost`).
    again: Vec<lost::Again>,
    /// Other calls that got no answer, until a list tells whether they were done.
    lost_clicks: Vec<lost::LostClick>,
    /// Those that were not since the connection broke, and whether that is sure.
    lost_said: Vec<(&'static str, bool)>,
    /// Names of chats and branches the daemon refused, for their fields; whether it was the one in
    /// the tab.
    pub(crate) names_back: Vec<(NodeId, bool, String)>,
    /// Descriptions the owner wrote that the daemon has not confirmed; whether it has to go again.
    abouts: std::collections::BTreeMap<NodeId, (String, bool)>,
    /// Bumped each time View content comes into `views` (a list, an update, an answer): every
    /// image string there arrived that way, so while it is unchanged each is still the string
    /// the image cache decoded (`viewer::ImageCache`).
    pub views_rev: u64,
    /// Per undone "add a Views window" (its undo entry): what opens the cards again that closed
    /// with the window, for its redo.
    pub(super) closed_with: HashMap<u64, Vec<Call>>,
    /// Plans by the node they are stored at: `plan.get` of each thread tip that used a Task tool
    /// (on load), then `plan_updated`. Read them with `plan_at` (nearest ancestor, as the daemon).
    pub plans: HashMap<NodeId, Vec<PlanTask>>,
    /// The open project's saved canvas (`canvas.get`); `None` until it answers. `set_layout`
    /// changes it here at once and saves it.
    pub layout: Option<CanvasLayout>,
    /// `layout` is from before the last `canvas.get`, whose answer is still to come: it shows,
    /// and nothing is saved over what the daemon has ([`Model::saved_layout`]).
    pub(super) layout_old: bool,
    /// The layout as the daemon has it, as far as this window knows: `layout` differs from it by
    /// what is on its way.
    pub(super) layout_stored: Option<CanvasLayout>,
    /// Another window had stored the canvas when this one's change came: the change goes on top of
    /// what the next `canvas.get` brings.
    pub(super) layout_refused: bool,
    /// Sections this window changed by itself (a tile opened), as it did, until the daemon has them.
    /// Made from its copy of the layout: they never go on top of another window's.
    pub(super) layout_derived: HashMap<NodeId, SectionLayout>,
    /// `canvas.get` brought another layout than the one shown: a drag that began on that one
    /// ends unsaved (taken by the workbench's refresh).
    pub layout_came: bool,
    /// Requests this client answered whose `permission_resolved` has not arrived yet.
    answered: Vec<PermissionRequest>,
    /// The popup out of the selected chat's left edge, if one is open (canvas). One at a time:
    /// opening one replaces the other.
    pub left_popup: Option<LeftPopup>,
    /// Undo / redo stacks, one per surface (`u` / `ctrl-r`; `act` records an action).
    pub undo: Undo,
    /// UI-only steps an undo / redo took or did, until the workbench applies them.
    pub local_steps: Vec<crate::undo::Local>,
    /// The next Enter asks a side question (`b`, or the attach menu) instead of sending a turn.
    pub btw_armed: bool,
    /// Refused or unsent `aside.ask`s (node, question), until the UI puts them back.
    pub refused_asks: Vec<(NodeId, String)>,
    /// Why a request was denied, by its id, where the denial did not arrive: for its card's box.
    lost_reasons: HashMap<String, Words>,
    /// What the user wrote in an answer that is on its way, by the request's id: until the daemon
    /// says that it has it. Empty for an answer without words.
    sent_words: HashMap<String, Words>,
    /// The daemon refused a `chat.clear` because a turn is running, until the UI says so.
    pub clear_busy: bool,
    /// Windows just cleared, by their heads, until the workbench closed what hung from them.
    cleared: Vec<NodeId>,
    /// The files of the last `project.files` answer, with the letters it was asked for, until
    /// the composer's `@` list takes it.
    files_answer: Option<(String, Vec<String>)>,
    /// The letters of the newest `project.files` asked: answers run in parallel in the daemon,
    /// so an older query's answer can come last and must not replace this one's.
    files_asked: Option<String>,
    /// `E`: the next Enter saves the composer text as this chat's description (its root node id).
    pub desc_armed: Option<NodeId>,
    /// Chats (root ids) with a `chat.describe` out: their row says "Claude will rewrite".
    pub(crate) describing: BTreeSet<NodeId>,
    /// Chips above the text box: what the next turn carries (`attach`).
    pub attachments: Vec<AttachmentInput>,
    /// What came of each `attachment.get`, until the workbench takes it (`chat::pictures`).
    pub(crate) fetched: Vec<(AttachmentId, Fetched)>,
    pub help: bool,
    pub connected: bool,
    /// The daemon has answered the first `project.list` of this run ([`Self::ready`]).
    pub loaded: bool,
    opening: Option<start::Opening>,
    /// First `g` of `g g` seen.
    pending_g: bool,
    first_message: Option<picked_mode::FirstMessage>,
    /// Those that were not sent while another workspace was open: back in the box with theirs.
    first_returned: Vec<picked_mode::FirstMessage>,
    picked_mode: picked_mode::Picked,
    /// Editing a sent user message: the next send is `turn.resend` of it, not a continuation.
    /// Dropped when the editor closes (back to Normal).
    pub resend: Option<NodeId>,
    /// Lines (by their window ids) that go on in a docked branch shown in place, and which: what is
    /// typed at a message of theirs goes to its end (`Derived::in_place`, from the last derive).
    pub in_place: HashMap<NodeId, NodeId>,
    /// Each `turn.send` / `turn.resend` written to the daemon and not answered yet: the turn has no
    /// node of its own to see until the answer comes.
    turns_out: Vec<TurnOut>,
    /// Each `aside.ask` on its way in the same sense. Its aside's first event can come before the answer.
    asks_out: Vec<TurnOut>,
    /// Turns and side questions whose answer died with the connection: the next `node.list` or
    /// `aside.list` tells whether the daemon has them.
    lost_sends: Vec<(TurnOut, Call)>,
    /// The user did something whose next words go in the text box: it takes the keys from any other
    /// field.
    pub(crate) keys_to_box: bool,
    /// Windows on their way, one of which may have the text box already.
    pub(crate) coming: coming::AllComing,
    /// Edits of a reply's shown text on their way, and those that did not arrive: for their editor
    /// ([`Model::shown_edit_back`]).
    shown_edits_out: Vec<(NodeId, String)>,
    pub(crate) shown_edits_back: Vec<(NodeId, String)>,
    cwd: String,
    /// For expanding `~` in the add-project path.
    pub home: Option<String>,
    /// The daemon's socket and data directory as the Hub's Daemon page shows them (home as `~`),
    /// resolved once at start (`CLERSE_SOCKET` is set by then). Empty where they cannot be
    /// resolved (no home and no override). Tests set them.
    pub daemon_paths: (String, String),
    /// The status text that is an error, if the current status is one.
    error_status: Option<String>,
    /// Why the connection closed, for at most a second after that and until the workspace is read
    /// again ([`Self::on_closed`]).
    pub(super) closed: Option<String>,
    /// Why no daemon answers ([`Self::on_unreachable`]); None once connected.
    unreachable: Option<NoDaemon>,
    /// The button beside that reason was pressed: the connection loop takes this before its next try.
    pub pressed: Option<Press>,
    /// The status text that belongs to one node's window (a turn's "streaming…"), with it.
    status_node: Option<(NodeId, String)>,
    /// The menu's cursor, screen and text fields (`hub::live`).
    pub menu: MenuState,
    /// UI prefs and the file they persist to; `None` until the real app calls `load_prefs`
    /// (tests never touch the data dir).
    prefs: Option<(std::path::PathBuf, crate::app::prefs::UiPrefs)>,
    /// The last `node.list` of every other project, for the menu; refreshed each time it opens
    /// (events arrive for the current project only).
    pub menu_nodes: HashMap<ProjectId, Vec<Node>>,
    /// Which agents each project's replies came from (`hub::live::Live::agents`): read when its
    /// nodes or the accounts come in and when the menu opens, not when it is drawn.
    menu_agents: HashMap<ProjectId, Vec<Driver>>,
    /// The selection each workspace had when it was left: put back on return, with its camera,
    /// so actions on "the selected message" never land on a chat off screen.
    left_selection: HashMap<ProjectId, NodeId>,
    /// `global/permission_timeout_secs`, read when the menu opens.
    pub timeout_secs: Option<u64>,
    /// The node a menu Open asked for, selected once its project has loaded.
    select_after_load: Option<NodeId>,
    /// The project was opened at a chat, which is on screen wherever its camera was left.
    pub opened_at_chat: bool,
    /// Why the chat that is selected is, as long as the user picked none.
    pub(crate) opened_on: start::OpenedOn,
    /// `menu_refresh` sent a `project.list` whose answer should load the other projects instead
    /// of (re)opening the current one. Cleared on disconnect: a reconnect's list must subscribe.
    menu_list_pending: bool,
    /// The workspace this connection asked the events of. Each connection starts without any.
    pub(super) subscribed: Option<ProjectId>,
    /// The New button asked for the folder picker: the view takes this after each key or click
    /// and opens the system dialog (a view action, so the pure model only flags it).
    pub pick_folder: bool,
    /// `view.create` calls the daemon refused since the view last took this count: each one's
    /// View will never arrive, so the spot waiting for it is dropped (`views::PendingViews`).
    pub views_refused: usize,
    /// The Views that answered `view.create` calls since the view last took them. The daemon may
    /// have handed back one that stood already, out of sight (`views::window::reveal`).
    pub views_made: Vec<clerse_protocol::ViewId>,
    /// What the box of a branch just made starts with, by its head: the message it was made from,
    /// ready to change and send. The workbench takes it.
    pub first_texts: Vec<(NodeId, String)>,
    /// Replies moved into a note View whose `view.create` has not answered: the reply and the
    /// note's text. The answer gives the View its id, which the one undo step needs (M23).
    pub reply_notes: Vec<(NodeId, String)>,
    /// Waiting's `c` asked to copy this text: the view takes it after each key or click and puts
    /// it on the clipboard (a view action, like `pick_folder`).
    pub clipboard: Option<String>,
    /// The time zone the Hub's "Last active" and day groups read in: UTC (tests, fixtures)
    /// until the live app sets the system's.
    pub tz: crate::hub::live::when::Tz,
    /// The live app's: [`Self::tz`] is the system zone, read again each time the Hub opens
    /// ([`Self::menu_refresh`]), so a changed zone shows without a restart.
    pub system_tz: bool,
    /// `project_activity` per workspace since connecting (`hub::live::Live::activity`);
    /// cleared on disconnect.
    pub activity: HashMap<ProjectId, Option<i64>>,
    /// The always-allowed tools (`allow_rule.list` when the Hub opens, then
    /// `allow_rules_updated`), newest first. Empty until the Hub first shows.
    pub allow_rules: Vec<AllowRule>,
    /// The answers about what each folder brings along for a CLI, by workspace: `folder.list` when the Hub
    /// opens, then `folder_answered`.
    pub folders: Vec<FolderAnswered>,
    /// The folders, each with the CLI, whose question waits for the user, with the sends it holds back.
    folder_asks: HashMap<(ProjectId, Driver), folder::FolderAsk>,
    /// Messages that were not sent, each for the text box of the line its node is on, whichever chat
    /// is selected by now: the workbench takes them.
    pub returned: Vec<(NodeId, Message)>,
    /// `global/permission_on_timeout`, read when the Hub opens; None = the daemon default.
    pub on_timeout: Option<String>,
    /// Every account, by id: `account.list`, asked on every connect, then `accounts_updated`.
    /// Empty until the daemon first answers; kept while disconnected.
    pub accounts: Vec<Account>,
    /// The limits of each account that has reported any: `usage.limits`, read when the Hub opens,
    /// each account's updated live by `usage_updated`.
    pub usage: Vec<AccountUsage>,
    /// `usage.cost`, read when the Hub opens.
    pub cost_report: Option<CostReport>,
}

/// What a timed-out request does besides being denied ("continue" or "stop").
const ON_TIMEOUT: &str = "permission_on_timeout";

/// The settings the menu may write; `global/claude_bin` never.
const MENU_SETTINGS: [&str; 3] = ["permission_timeout_secs", "model", ON_TIMEOUT];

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
            subscribed: None,
            pick_folder: false,
            views_refused: 0,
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
            returned: vec![],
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

    /// `call` did not happen (refused, or offline so never sent): put back what the Hub moved for
    /// it ahead of the answer (a collection delete's sidebar focus, the marks and the cut a move
    /// or an archive took).
    pub(super) fn hub_refused(&mut self, call: &Call) {
        match call {
            Call::CollectionDelete { collection_id } => {
                menu_live::collection_refused(&mut self.menu, *collection_id)
            }
            Call::ProjectUpdateMany { .. } => menu_live::update_refused(&mut self.menu, call),
            _ => {}
        }
    }

    /// An error the user must see wherever they are: the canvas status line and, while the Hub
    /// shows, its toast (the Hub does not draw the canvas status).
    pub fn notice(&mut self, msg: String) {
        if self.view == View::Menu {
            self.menu.say(msg.clone());
        }
        self.set_error(msg);
    }

    /// The daemon refused `call`. The user reads why; which call it was is for the log.
    fn refused(&mut self, call: &Call, e: &RpcError) {
        eprintln!("clerse: {}: {}", method_name(call), e.message);
        self.notice(sentence(&e.message));
    }

    /// The daemon's answer to `call` is not what this app knows: a list keeps what it had.
    fn unread(&mut self, call: &Call) {
        eprintln!("clerse: {}: the answer does not read", method_name(call));
        self.notice("Clerse could not read the daemon's answer".into());
    }

    /// Pin the current status to `node`: only the composer of that node's window shows it.
    fn scope_status(&mut self, node: NodeId) {
        self.status_node = Some((node, self.status.clone()));
    }

    /// The node whose window alone shows the current status (None: every composer shows it).
    pub fn status_scope(&self) -> Option<NodeId> {
        self.status_node
            .as_ref()
            .filter(|(_, s)| *s == self.status)
            .map(|(n, _)| *n)
    }

    pub fn status_is_error(&self) -> bool {
        self.error_status.as_deref() == Some(self.status.as_str())
    }

    /// Window `head`'s stored permission mode, once the daemon has said it.
    pub fn known_mode(&self, head: NodeId) -> Option<clerse_protocol::PermissionMode> {
        self.modes.get(&head).map(|&(mode, _)| mode)
    }

    /// Window `head` is now in `epoch` (`chat.clear` answer or `chat_cleared`): its head node
    /// carries it, as `node.list` does after a reconnect, so the divider is derived from nodes
    /// alone. True when this moved the window on (an answer repeating an event does not).
    fn remember_epoch(&mut self, head: NodeId, epoch: u32) -> bool {
        let Some(i) = self.index_of(head) else {
            return false;
        };
        let content = &mut self.nodes[i].content;
        // A window with no clear yet is in the epoch its head was made in (a branch made after
        // a clear starts above 0).
        let moved = epoch
            > content
                .window_session_epoch
                .unwrap_or(content.session_epoch);
        if moved {
            content.window_session_epoch = Some(epoch);
        }
        moved
    }

    /// A `chat.clear` answer or `chat_cleared` event: whichever arrives first moves the window's
    /// epoch and says so; the other repeats it and says nothing (no-op clears say nothing).
    fn on_cleared(&mut self, head: NodeId, epoch: u32) {
        if self.remember_epoch(head, epoch) {
            self.cleared.push(head);
            self.status = "chat cleared: your next message starts a fresh session".into();
            self.scope_status(head);
        }
    }

    /// The read of the current workspace's files matching `query` (the composer's `@word`).
    /// Remembers `query` as the newest asked: only its answer is kept (`take_files_answer`).
    pub fn files_request(&mut self, query: &str) -> Option<Call> {
        let call = Call::ProjectFiles {
            project_id: self.project?,
            query: query.into(),
            limit: Some(crate::chat::mention::LIMIT),
        };
        self.files_asked = Some(query.into());
        Some(call)
    }

    /// The newest `project.files` answer, once: the letters it was asked for and the paths, in
    /// the daemon's order.
    pub fn take_files_answer(&mut self) -> Option<(String, Vec<String>)> {
        self.files_answer.take()
    }

    /// The windows cleared since the last call, each clear once.
    pub fn take_cleared(&mut self) -> Vec<NodeId> {
        std::mem::take(&mut self.cleared)
    }

    /// The refusal of a `chat.clear` (a turn is running), once, for the composer to show.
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

    /// An answer about `node`'s window named its head.
    fn remember_window(&mut self, node: NodeId, head: NodeId) {
        self.daemon_windows.insert(node, head);
    }

    /// The head of the daemon window `node` belongs to, once an answer about `node` named it.
    pub fn daemon_window(&self, node: NodeId) -> Option<NodeId> {
        self.daemon_windows.get(&node).copied()
    }

    /// The events of the open workspace come. What is read of its chats before that was asked for
    /// could change unheard, so it is read after.
    pub(super) fn listens(&self) -> bool {
        self.connected && self.subscribed == self.project
    }

    /// The read of the window a shown chain's `tip` belongs to: its head ([`Model::daemon_window`])
    /// and stored mode. Once per tip and connection: a mode set while this client was away (or
    /// before it started) only reaches it this way.
    pub fn mode_request(&mut self, tip: NodeId) -> Option<Call> {
        if !self.listens() || !self.modes_asked.insert(tip) {
            return None;
        }
        Some(Call::ChatGetMode { node_id: tip })
    }

    /// The slash commands `account` has in the chat window `win` belongs to (empty until its CLI
    /// ran there once and the daemon told this client).
    pub fn slash_commands(
        &self,
        win: NodeId,
        account: AccountId,
    ) -> &[clerse_protocol::SlashCommand] {
        (self.root_of(win))
            .and_then(|root| self.commands.get(&(root, account)))
            .map_or(&[], Vec::as_slice)
    }

    /// The read of `account`'s slash commands in window `win`'s chat, once per chat, account and
    /// connection (when the composer first needs them); `chat_commands_updated` keeps them fresh after that. Those
    /// stored show meanwhile, and after a lost socket until the new read answers.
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

    /// The CLI the chat of `node` runs on. Until the accounts are known it is taken for Claude.
    pub fn driver_of(&self, node: NodeId) -> Driver {
        driver_and_agent(self.account_of(node)).0
    }

    /// What the user calls who answers in the chat of `node`: "Claude", "Codex", else the
    /// account's own name.
    pub fn agent_of(&self, node: NodeId) -> &str {
        driver_and_agent(self.account_of(node)).1
    }

    /// [`Self::driver_of`] and [`Self::agent_of`] of an account.
    pub fn cli_of(&self, account: AccountId) -> (Driver, &str) {
        driver_and_agent(self.accounts.iter().find(|a| a.id == account))
    }

    fn account_of(&self, node: NodeId) -> Option<&Account> {
        let own = || self.agent_chats.nodes().find(|n| n.id == node);
        let n = self.index_of(node).map(|i| &self.nodes[i]).or_else(own);
        let id = n?.account_id;
        self.accounts.iter().find(|a| a.id == id)
    }

    /// Why the chat of `node` has no `what`; `None`: it has.
    pub fn lacks(&self, node: NodeId, what: Lack) -> Option<String> {
        lacks(&self.accounts, self.account_of(node)?.id, what)
    }

    /// The CLI of `node`'s chat starts agents. True until the accounts are known.
    pub fn has_agents(&self, node: NodeId) -> bool {
        self.account_of(node).is_none_or(|a| a.capabilities.agents)
    }

    /// The model picker opened: every account's CLI may have other models now. The daemon knows whether
    /// it has to ask it; `accounts_updated` brings them.
    pub fn ask_models(&self) -> Vec<Call> {
        let known = |a: &&Account| self.connected && a.driver != Driver::Unknown;
        let ask = |a: &Account| Call::AccountModels { account_id: a.id };
        self.accounts.iter().filter(known).map(ask).collect()
    }

    /// Revision of `commands`: unchanged while no chat's command list changed.
    pub fn commands_rev(&self) -> u64 {
        self.commands_rev
    }

    /// The commands `of` a chat's root and an account, as the daemon answered or announced them.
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

    /// The requests whose cards are drawn, the oldest first: in the current project, on a loaded
    /// node, in a chat on the canvas. Those for other projects, closed chats or nodes not loaded only
    /// count in the inbox badge and are answered in the Hub (review-p4 high 1). So do those at a
    /// message no window shows: an agent may work on behind one that was sent again or cleared away.
    fn drawn_requests(&self) -> impl Iterator<Item = &PermissionRequest> {
        self.permissions.iter().filter(|p| {
            Some(p.project_id) == self.project
                && self.index_of(p.node_id).is_some()
                && !self.is_off_canvas(p.node_id)
                && !self.no_card.contains(&p.request_id)
        })
    }

    /// The canvas was made anew, with cards for the requests `drawn`: who has the keys follows. True
    /// when that is not as it was, so the canvas has to be made once more.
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

    /// The request that waits longest of those with a card, in whichever chat.
    pub fn oldest_request(&self) -> Option<&PermissionRequest> {
        self.drawn_requests().next()
    }

    pub fn front_request(&self) -> Option<&str> {
        self.front().map(|p| p.request_id.as_str())
    }

    /// How many questions of request `id` have an answer: which one its card shows.
    pub fn given(&self, id: &str) -> usize {
        self.half_given(id).1.len()
    }

    /// The request the keys answer, whose card is drawn so: of the selected chat, the one whose card
    /// was clicked into, else the oldest. `None`: that chat waits for nothing, and no key answers.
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

    /// How far the card of request `id` is: the row of its cursor, its answers and its ticks.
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

    // ---------- reading ----------

    /// Every message that is known: of the chats, and of the agents whose windows are open.
    pub fn messages(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().chain(self.agent_chats.nodes())
    }

    /// Message `id`, of a chat or of an agent's own.
    pub fn message(&self, id: NodeId) -> Option<&Node> {
        // (The place looked up, not found: an agent's message is not searched for among the others.)
        (self.kept_place(id).map(|i| &self.nodes[i]))
            .or_else(|| self.agent_chats.nodes().find(|n| n.id == id))
            .or_else(|| self.index_of(id).map(|i| &self.nodes[i]))
    }

    /// Where message `id` is in `nodes`. Each window asks on each derive, so the places are kept; one
    /// counts only while that message still stands there.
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

/// A turn call on its way ([`Model::batch_tokens`]), or an `aside.ask`.
#[derive(Debug, Clone, Copy)]
struct TurnOut {
    /// The node it goes from (its `node_id`).
    from: NodeId,
    /// A `turn.resend`: the attempt that stood in the message's place when it was written.
    stood: Option<NodeId>,
    /// The newest node (or aside) there was then: a later one can be the message it made.
    newest: NodeId,
    /// Once it is lost: the request it was.
    request: u64,
}

impl TurnOut {
    /// Whether `n` is the message that `call`, which went from node `from`, made.
    fn made(&self, from: &Node, call: &Call, n: &Node) -> bool {
        // An older daemon does not say which request sent it: then the same words from the same place
        // are it.
        if let Some(id) = n.content.send_id {
            return id == self.request;
        }
        let says = |prompt: &str| n.content.text.trim() == prompt.trim();
        let new = n.id > self.newest;
        n.role == Role::User
            && n.status != NodeStatus::Draft
            && match call {
                // A node of its own, or the draft it was typed in.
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

/// Claude's plan tools: the daemon builds the plan from them; the plan card stands
/// in for their tool lines.
pub use clerse_protocol::is_task_tool;

/// `text` on one line, at most `max` characters, "…" when cut.
fn one_line(text: &str, max: usize) -> String {
    let flat = shown(text).split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &flat[..i]),
        None => flat,
    }
}

fn parse<T: serde::de::DeserializeOwned>(v: Value) -> Option<T> {
    serde_json::from_value(v).ok()
}

fn first_line_of(text: &str) -> &str {
    text.trim().lines().next().unwrap_or("")
}

/// `why` with a capital first letter: the daemon's reasons are written to stand after a colon.
pub(crate) fn sentence(why: &str) -> String {
    let mut rest = why.chars();
    match rest.next() {
        Some(first) => first.to_uppercase().chain(rest).collect(),
        None => String::new(),
    }
}

fn method_name(call: &Call) -> String {
    // The serialized `method` tag is the name in PROTOCOL.md (e.g. "turn.send").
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
