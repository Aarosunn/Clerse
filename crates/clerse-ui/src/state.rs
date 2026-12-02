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
    Aside, AsideId, AttachmentInput, Call, CanvasLayout, DecidedPermission, Decision, EndReason,
    Event, Inbox, Node, NodeId, NodeStatus, PermissionOutcome, PermissionRequest, PlanTask,
    Project, ProjectId, Role, RpcError, ToolCall, ToolPermission, TurnStarted, ViewId, preorder,
};
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap};

use crate::menu_live::{self, Action, Editing, Layer, MenuState};
use crate::undo::{Entry, Surface, Undo};

/// One h/l/arrow press, in screen pixels.
const PAN_STEP: f32 = 120.0;

/// The top-level view in live mode (SPEC §7.3: `c`, `r`, `tab`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Canvas,
    Reader,
    Menu,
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

/// One question of an `AskUserQuestion` request, pulled out of its JSON input.
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub question: String,
    pub header: String,
    /// `(label, description)`
    pub options: Vec<(String, String)>,
}

pub fn questions(req: &PermissionRequest) -> Vec<Question> {
    let Some(list) = req.input.get("questions").and_then(Value::as_array) else {
        return vec![];
    };
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    list.iter()
        .map(|q| Question {
            question: text(q, "question"),
            header: text(q, "header"),
            options: q
                .get("options")
                .and_then(Value::as_array)
                .map(|opts| {
                    opts.iter()
                        .map(|o| (text(o, "label"), text(o, "description")))
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect()
}

/// An AskUserQuestion with at least one question; anything else (including a
/// malformed one) gets the plain allow/deny modal.
pub fn is_question(req: &PermissionRequest) -> bool {
    req.tool_name == "AskUserQuestion" && !questions(req).is_empty()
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

/// Ignores keys right after a permission modal's front request changes, so a
/// keystroke aimed at something else can't answer it. Clock is injected.
pub const MODAL_GRACE_MS: u64 = 600;

#[derive(Debug, Default)]
pub struct ModalGuard {
    front: Option<String>,
    since_ms: u64,
}

impl ModalGuard {
    pub fn sync(&mut self, front: Option<&str>, now_ms: u64) {
        if self.front.as_deref() != front {
            self.front = front.map(str::to_string);
            self.since_ms = now_ms;
        }
    }

    pub fn blocks(&self, now_ms: u64) -> bool {
        self.front.is_some() && now_ms.saturating_sub(self.since_ms) < MODAL_GRACE_MS
    }
}

pub struct Model {
    /// Workspaces not in the trash (archived ones included: the lists filter them).
    pub projects: Vec<Project>,
    /// Trashed workspaces (the Trash view); `project.list { include_trashed }` brings them.
    pub trashed_projects: Vec<Project>,
    pub project: Option<ProjectId>,
    /// Current project's nodes in tree preorder; `depth[i]` belongs to `nodes[i]`.
    pub nodes: Vec<Node>,
    pub depth: Vec<usize>,
    pub selected: Option<NodeId>,
    pub mode: Mode,
    pub view: View,
    /// Where `tab` in the menu goes back to.
    view_before_menu: View,
    /// Where Esc/answering a modal returns to.
    prev_mode: Mode,
    pub prompt: Input,
    pub path_input: Input,
    /// Pending permission requests, oldest first; the front one is on screen.
    pub permissions: Vec<PermissionRequest>,
    /// AskUserQuestion: highlighted option, and answers so far (question → label).
    pub option_cursor: usize,
    answers: Map<String, Value>,
    pub status: String,
    /// The configured model (`settings.get global/model`), if any.
    pub model_name: Option<String>,
    /// The composer's model / effort / permission choices for the next send, set by the view from
    /// its per-thread controls just before it submits. Empty = send nothing, daemon defaults.
    pub turn_options: clerse_protocol::TurnOptions,
    /// Context snapshots by assistant node: the breakdown fetched with `context.usage` after the
    /// daemon's `context_usage` event. Absent = the daemon has none (header-only meter).
    pub context: std::collections::HashMap<NodeId, clerse_protocol::ContextUsage>,
    /// Side questions of the open project, newest first (`aside.list`, then events). The daemon
    /// keeps them across restarts; they are not nodes.
    pub asides: Vec<Aside>,
    /// Daemon Views of the open project, oldest first (`view.list`, then `view_updated` /
    /// `view_deleted` and the answers to this client's own `view.*` calls).
    pub views: Vec<clerse_protocol::View>,
    /// Plans by the node they are stored at: `plan.get` of each thread tip that used a Task tool
    /// (on load), then `plan_updated`. Read them with `plan_at` (nearest ancestor, as the daemon).
    pub plans: HashMap<NodeId, Vec<PlanTask>>,
    /// The open project's saved canvas (`canvas.get`); `None` until it answers. `set_layout`
    /// changes it here at once and saves it.
    pub layout: Option<CanvasLayout>,
    /// The Hub inbox's decided requests, newest first: `inbox.list` (when the Hub opens), then
    /// `permission_resolved` while running. `since` is 0: the Hub picks "today" itself.
    pub decided: Vec<DecidedPermission>,
    /// A branch this client just made (`branch.create` answer): the camera shows it with the
    /// window it forks from when both fit (review-p4 rec. 3). Taken by the canvas.
    pub new_branch: Option<NodeId>,
    /// Requests this client answered whose `permission_resolved` has not arrived yet.
    answered: Vec<PermissionRequest>,
    /// `a`: the selected chat's collection panel is open (canvas and Read mode).
    pub collection_open: bool,
    /// Undo / redo stacks, one per surface (`u` / `ctrl-r`; `act` records an action).
    pub undo: Undo,
    /// The next Enter asks a side question (`b`, or the attach menu) instead of sending a turn.
    pub btw_armed: bool,
    /// A refused or unsent `aside.ask` (node, question), until the UI puts it back.
    pub refused_ask: Option<(NodeId, String)>,
    /// `E`: the next Enter saves the composer text as this chat's description (its root node id).
    pub desc_armed: Option<NodeId>,
    /// Chips above the text box: what the next turn carries (`attach`).
    pub attachments: Vec<AttachmentInput>,
    queued_attachments: Vec<AttachmentInput>,
    /// Canvas camera, screen pixels; set by panning and by `follow`.
    pub camera: (f32, f32),
    pub zoom: f32,
    /// Set when selection changes; the view scrolls the card into view and clears it.
    pub follow_pending: bool,
    pub help: bool,
    pub connected: bool,
    /// First `g` of `g g` seen.
    pending_g: bool,
    /// Prompt typed in an empty project: sent once `branch.create` answers.
    queued_prompt: Option<String>,
    /// Editing a sent user message: the next send is `turn.resend` of it, not a continuation.
    /// Dropped when the editor closes (back to Normal).
    pub resend: Option<NodeId>,
    cwd: String,
    /// For expanding `~` in the add-project path.
    pub home: Option<String>,
    /// The status text that is an error, if the current status is one.
    error_status: Option<String>,
    /// The status text that belongs to one node's window (a turn's "streaming…"), with it.
    status_node: Option<(NodeId, String)>,
    /// Nodes made with `f` (ADR 0004 D6): each starts its own thread window. Persisted per project
    /// with `settings.set project:<id> ui.fork_heads`.
    pub fork_heads: BTreeSet<NodeId>,
    /// The menu's cursor, screen and text fields (`menu_live`).
    pub menu: MenuState,
    /// UI prefs and the file they persist to; `None` until the real app calls `load_prefs`
    /// (tests never touch the data dir).
    prefs: Option<(std::path::PathBuf, crate::prefs::UiPrefs)>,
    /// The last `node.list` of every other project and their fork heads, for the menu; refreshed
    /// each time it opens (events arrive for the current project only).
    pub menu_nodes: HashMap<ProjectId, Vec<Node>>,
    menu_forks: HashMap<ProjectId, BTreeSet<NodeId>>,
    /// `global/permission_timeout_secs`, read when the menu opens.
    pub timeout_secs: Option<u64>,
    /// The node a menu Open asked for, selected once its project has loaded.
    select_after_load: Option<NodeId>,
    /// `menu_refresh` sent a `project.list` whose answer should load the other projects instead
    /// of (re)opening the current one. Cleared on disconnect: a reconnect's list must subscribe.
    menu_list_pending: bool,
    /// Palette commands the view runs itself (camera, minimap, park, attachments): the view
    /// drains this after each key, as if the key had been pressed on the canvas.
    pub replay: Vec<&'static str>,
}

/// Canvas keys that are view actions, not model keys (`views::bind_keys`).
const VIEW_KEYS: [&str; 8] = ["m", "z", "p", "o", "+", "-", "0", "ctrl-o"];

/// The two settings the menu may write (SPEC §7.7); `global/claude_bin` never.
const MENU_SETTINGS: [&str; 2] = ["permission_timeout_secs", "model"];

impl Model {
    pub fn new(cwd: &str) -> Self {
        Model {
            projects: vec![],
            trashed_projects: vec![],
            project: None,
            nodes: vec![],
            depth: vec![],
            selected: None,
            mode: Mode::Normal,
            view: View::Canvas,
            view_before_menu: View::Canvas,
            prev_mode: Mode::Normal,
            prompt: Input::default(),
            path_input: Input::default(),
            permissions: vec![],
            option_cursor: 0,
            answers: Map::new(),
            status: "connecting to daemon…".into(),
            model_name: None,
            context: Default::default(),
            asides: vec![],
            views: vec![],
            plans: HashMap::new(),
            layout: None,
            decided: vec![],
            answered: vec![],
            new_branch: None,
            collection_open: false,
            undo: Undo::default(),
            btw_armed: false,
            refused_ask: None,
            desc_armed: None,
            attachments: vec![],
            queued_attachments: vec![],
            turn_options: Default::default(),
            camera: (-40.0, -40.0),
            zoom: 1.0,
            follow_pending: false,
            help: false,
            connected: false,
            pending_g: false,
            queued_prompt: None,
            resend: None,
            cwd: cwd.to_string(),
            home: directories::BaseDirs::new().map(|d| d.home_dir().display().to_string()),
            error_status: None,
            status_node: None,
            fork_heads: BTreeSet::new(),
            menu: MenuState::default(),
            prefs: None,
            menu_nodes: HashMap::new(),
            menu_forks: HashMap::new(),
            timeout_secs: None,
            select_after_load: None,
            menu_list_pending: false,
            replay: vec![],
        }
    }

    pub fn set_error(&mut self, msg: String) {
        self.status = msg.clone();
        self.error_status = Some(msg);
    }

    /// An error the user must see wherever they are: the canvas status line and, while the Hub
    /// shows, its footer toast (the Hub does not draw the canvas status).
    pub fn notice(&mut self, msg: String) {
        if self.view == View::Menu {
            self.menu.toast = Some(msg.clone());
        }
        self.set_error(msg);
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

    /// Nodes that start a window of their own: the persisted fork heads plus every btw's branch
    /// (a btw turned into a branch at the newest reply is that reply's only child, and must
    /// still draw as a branch). UI-only: nothing is written back (review-p4).
    pub fn window_heads(&self) -> BTreeSet<NodeId> {
        let mut heads = self.fork_heads.clone();
        heads.extend(self.asides.iter().filter_map(|a| a.branch_node_id));
        heads
    }

    /// Request id of the permission on screen: the oldest one whose card is drawn, i.e. in the
    /// current project, on a loaded node, in a chat on the canvas. Only this one takes keys.
    /// Requests for other projects, closed chats or nodes not loaded only count in the inbox
    /// badge and are answered in the Hub (SPEC §7.7, review-p4 high 1).
    pub fn front_request(&self) -> Option<&str> {
        self.front().map(|p| p.request_id.as_str())
    }

    fn front(&self) -> Option<&PermissionRequest> {
        self.permissions.iter().find(|p| {
            Some(p.project_id) == self.project
                && self.index_of(p.node_id).is_some()
                && !self.is_off_canvas(p.node_id)
        })
    }

    // ---------- reading ----------

    pub fn index_of(&self, id: NodeId) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.selected.and_then(|id| self.index_of(id))
    }

    pub fn current_project(&self) -> Option<&Project> {
        self.projects.iter().find(|p| Some(p.id) == self.project)
    }

    /// Model label for the status line: the setting, else the latest one claude reported.
    pub fn model_label(&self) -> Option<String> {
        self.model_name.clone().or_else(|| {
            self.nodes
                .iter()
                .rev()
                .find_map(|n| n.content.model.clone())
        })
    }

    /// "main" while the selection is on the first-child chain from its root,
    /// else "fork of #N" for the nearest ancestor where a later child was taken.
    pub fn branch_label(&self) -> String {
        let mut at = self.selected_index();
        while let Some(i) = at {
            let Some(parent) = self.nodes[i].parent_id.and_then(|p| self.index_of(p)) else {
                break;
            };
            if parent + 1 != i {
                return format!("fork of #{}", self.nodes[parent].id);
            }
            at = Some(parent);
        }
        "main".into()
    }

    // ---------- connection ----------

    /// The live app's first screen is the menu's Home (launch → Home → a project): the first
    /// connection then loads every project for it, not only the current one.
    pub fn start_in_menu(&mut self) {
        self.view = View::Menu;
    }

    /// Called after (re)connecting: start from the project list. With the menu on screen the
    /// list's answer also loads the other projects (see `on_response`).
    pub fn on_connected(&mut self) -> Vec<Call> {
        self.connected = true;
        self.status = "connected".into();
        let mut calls = vec![
            Call::ProjectList {
                include_trashed: true,
            },
            Call::SettingsGet {
                scope: "global".into(),
                key: "model".into(),
            },
        ];
        if self.view == View::Menu {
            calls.push(Call::SettingsGet {
                scope: "global".into(),
                key: MENU_SETTINGS[0].into(),
            });
        }
        calls
    }

    pub fn on_disconnected(&mut self, why: &str) {
        self.connected = false;
        self.status = format!("daemon disconnected ({why}); reconnecting…");
        // Requests in flight died with the socket; the daemon re-sends pending
        // permissions on the next events.subscribe.
        self.permissions.clear();
        self.leave_modal();
        self.menu_list_pending = false;
        // A prompt waiting for its root node must not auto-send after reconnect.
        if let Some(p) = self.queued_prompt.take() {
            self.restore_prompt(&p);
            self.attachments = std::mem::take(&mut self.queued_attachments);
        }
    }

    /// A call never reached the daemon (write failed, or the socket closed with
    /// the call in flight): give a prompt back.
    pub fn on_send_failed(&mut self, call: &Call) {
        match call {
            Call::TurnSend {
                prompt,
                attachments,
                ..
            } => {
                self.restore_prompt(prompt);
                if self.attachments.is_empty() {
                    self.attachments = attachments.clone();
                }
            }
            // The btw panel (or the composer, if no panel asked it) takes it back:
            // `views::btw::return_refused_ask`. Never straight into the chat's composer.
            Call::AsideAsk { node_id, prompt } => {
                self.refused_ask = Some((*node_id, prompt.clone()));
            }
            // An edit the daemon refused (`busy`) or never got stays an edit: the next Enter must
            // resend it, not send it as a follow-up at the end of the thread.
            Call::TurnResend {
                node_id,
                prompt: Some(prompt),
            } => {
                self.restore_prompt(prompt);
                self.resend = Some(*node_id);
                self.enter_mode(Mode::Insert);
            }
            Call::BranchCreate { .. } => {
                if let Some(p) = self.queued_prompt.take() {
                    self.restore_prompt(&p);
                }
            }
            _ => {}
        }
    }

    /// Put a refused prompt back, unless the user already typed a newer draft.
    pub fn restore_prompt(&mut self, prompt: &str) {
        if self.prompt.text.is_empty() {
            self.prompt.set(prompt);
        }
    }

    /// Subscribe to and load project `id`.
    fn open_project(&mut self, id: ProjectId) -> Vec<Call> {
        if self.project != Some(id) {
            // The menu keeps the project we leave as a snapshot.
            if let Some(old) = self.project {
                // Its status (e.g. "redid delete branch") said something about that workspace.
                self.status.clear();
                self.menu_nodes.insert(old, std::mem::take(&mut self.nodes));
                self.menu_forks
                    .insert(old, std::mem::take(&mut self.fork_heads));
            }
            self.nodes.clear();
            self.asides.clear();
            self.views.clear();
            self.plans.clear();
            self.layout = None;
            self.collection_open = false;
            self.depth.clear();
            self.selected = None;
            self.camera = (-40.0, -40.0);
            self.fork_heads.clear();
        }
        // A pending menu Open for another project is void once a different one opens.
        self.select_after_load = None;
        self.project = Some(id);
        // A request already pending for this project takes the keys now that its card shows.
        if self.front().is_some() {
            self.enter_modal();
        } else {
            self.leave_modal();
        }
        vec![
            Call::EventsSubscribe { project_id: id },
            Call::NodeList { project_id: id },
            Call::AsideList { project_id: id },
            Call::SettingsGet {
                scope: format!("project:{id}"),
                key: FORK_HEADS_KEY.into(),
            },
            Call::ViewList { project_id: id },
            Call::CanvasGet { project_id: id },
        ]
    }

    /// Load every project but `cur` for the menu (its nodes and fork heads); forget snapshots of
    /// projects that are gone.
    fn load_others(&mut self, cur: ProjectId) -> Vec<Call> {
        let ids: Vec<ProjectId> = self.projects.iter().map(|p| p.id).collect();
        self.menu_nodes.retain(|id, _| ids.contains(id));
        ids.into_iter()
            .filter(|&id| id != cur)
            .flat_map(|id| {
                [
                    Call::NodeList { project_id: id },
                    Call::SettingsGet {
                        scope: format!("project:{id}"),
                        key: FORK_HEADS_KEY.into(),
                    },
                ]
            })
            .collect()
    }

    // ---------- daemon responses ----------

    /// The daemon answered `call`. Returns follow-up calls.
    pub fn on_response(&mut self, call: &Call, result: Result<Value, RpcError>) -> Vec<Call> {
        let value = match result {
            Ok(v) => v,
            Err(e) => {
                self.set_error(format!("{}: {}", method_name(call), e.message));
                // A refused delete / close / move did not happen: `u` must not take it back.
                self.undo.forget(call);
                // Don't lose a prompt the daemon refused (e.g. `busy`).
                self.on_send_failed(call);
                match call {
                    // Gone already (timed out, another window answered): same as resolved.
                    Call::PermissionRespond { request_id, .. } if e.code == "not_found" => {
                        self.drop_permission(request_id);
                    }
                    Call::ProjectAdd { path } => {
                        self.path_input.set(path);
                        self.enter_mode(Mode::AddProject);
                    }
                    _ => {}
                }
                return vec![];
            }
        };
        match call {
            Call::ProjectList { .. } => {
                let all: Vec<Project> = parse(value).unwrap_or_default();
                (self.trashed_projects, self.projects) = all
                    .into_iter()
                    .partition(|p| p.state == clerse_protocol::ItemState::Trashed);
                let keep = self
                    .project
                    .filter(|id| self.projects.iter().any(|p| p.id == *id));
                let for_menu = std::mem::take(&mut self.menu_list_pending);
                if for_menu && let Some(cur) = keep {
                    // The menu opened: the current project is live already; load the others.
                    return self.load_others(cur);
                }
                match keep.or(self.projects.first().map(|p| p.id)) {
                    Some(id) => {
                        self.status = "ready — ? for keys".into();
                        let mut calls = self.open_project(id);
                        if for_menu || self.view == View::Menu {
                            // (Re)connected on the menu: it shows every project, not just this one.
                            calls.extend(self.load_others(id));
                        }
                        calls
                    }
                    None => {
                        self.status = "no projects yet — ctrl-n to add one".into();
                        // At launch an empty Home has nothing to open: start on the canvas. A Hub
                        // the user opened stays: its New button is the mouse way to add the first.
                        if self.view == View::Menu && !for_menu {
                            self.view = View::Canvas;
                        }
                        vec![]
                    }
                }
            }
            // The updated chat root: shown at once (current project) or in the menu's snapshot.
            Call::ChatUpdate { .. } => {
                if let Some(node) = parse::<Node>(value) {
                    if Some(node.project_id) == self.project {
                        self.upsert(node);
                    } else if let Some(list) = self.menu_nodes.get_mut(&node.project_id)
                        && let Some(n) = list.iter_mut().find(|n| n.id == node.id)
                    {
                        *n = node;
                    }
                }
                vec![]
            }
            Call::ProjectAdd { .. } => {
                let Some(project) = parse::<Project>(value) else {
                    return vec![];
                };
                let status = format!("project {} — Enter to write a prompt", project.name);
                let id = project.id;
                if !self.projects.iter().any(|p| p.id == id) {
                    self.projects.push(project);
                }
                let calls = self.open_project(id);
                self.status = status;
                calls
            }
            Call::NodeList { project_id } if Some(*project_id) == self.project => {
                self.nodes = parse(value).unwrap_or_default();
                self.reorder();
                let mut calls = vec![];
                if let Some(n) = self.select_after_load.take() {
                    calls = self.open_node(n);
                    // If a card has the keys, it is the one on screen (y / a / n answer it).
                    self.show_front();
                }
                if self.selected_index().is_none() {
                    // Land on the newest node on the canvas: that is where work continues.
                    let newest = self.shown().iter().map(|&i| self.nodes[i].id).max();
                    self.select(newest);
                }
                calls.extend(self.plan_calls());
                calls
            }
            Call::AsideList { project_id } if Some(*project_id) == self.project => {
                self.asides = parse(value).unwrap_or_default();
                vec![]
            }
            Call::AsideAsk { .. } => {
                if let Some(a) = parse::<Aside>(value) {
                    self.upsert_aside(a);
                    self.status = "side question asked".into();
                }
                vec![]
            }
            Call::AsideDelete { aside_id } => {
                self.asides.retain(|a| a.id != *aside_id);
                vec![]
            }
            Call::AsideRestore { .. } => {
                if let Some(a) = parse::<Aside>(value)
                    && Some(a.project_id) == self.project
                {
                    self.upsert_aside(a);
                }
                vec![]
            }
            // The btw is a branch now (or already was): jump to it. Its nodes arrive as events.
            Call::AsideBranch { .. } => {
                if let Some(a) = parse::<Aside>(value)
                    && Some(a.project_id) == self.project
                {
                    if let Some(id) = a.branch_node_id {
                        self.select(Some(id));
                        self.status = "btw turned into a branch".into();
                    }
                    self.upsert_aside(a);
                }
                vec![]
            }
            Call::ChatCanvas { .. } => {
                if let Some(node) = parse::<Node>(value)
                    && Some(node.project_id) == self.project
                {
                    self.upsert(node);
                }
                vec![]
            }
            Call::NodeRestore { .. } => {
                for node in parse::<Vec<Node>>(value).unwrap_or_default() {
                    if Some(node.project_id) == self.project {
                        self.upsert(node);
                    }
                }
                vec![]
            }
            Call::ViewList { project_id } if Some(*project_id) == self.project => {
                self.views = parse(value).unwrap_or_default();
                vec![]
            }
            Call::ViewCreate { .. } | Call::ViewUpdate { .. } | Call::ViewRestore { .. } => {
                if let Some(v) = parse(value) {
                    self.upsert_view(v);
                }
                vec![]
            }
            Call::ViewDelete { view_id } => {
                self.views.retain(|v| v.id != *view_id);
                vec![]
            }
            Call::PlanGet { node_id } => {
                let tasks: Vec<PlanTask> = parse(value).unwrap_or_default();
                if !tasks.is_empty() && self.index_of(*node_id).is_some() {
                    self.plans.insert(*node_id, tasks);
                }
                vec![]
            }
            Call::CanvasGet { project_id } if Some(*project_id) == self.project => {
                self.layout = Some(parse(value).unwrap_or_default());
                vec![]
            }
            Call::InboxList { .. } => {
                if let Some(inbox) = parse::<Inbox>(value) {
                    for req in inbox.pending {
                        self.push_permission(req);
                    }
                    self.decided = inbox.decided;
                }
                vec![]
            }
            Call::EventsSubscribe { .. } => {
                for req in parse::<Vec<PermissionRequest>>(value).unwrap_or_default() {
                    self.push_permission(req);
                }
                vec![]
            }
            // The daemon writes this answer before the `permission_resolved` broadcast: keep the
            // request aside so that event can still add it to "Decided today".
            Call::PermissionRespond { request_id, .. } => {
                if let Some(req) = self.drop_permission(request_id) {
                    self.answered.push(req);
                }
                vec![]
            }
            Call::BranchCreate {
                project_id,
                parent_id,
            } => {
                let Some(node) = parse::<Node>(value) else {
                    return vec![];
                };
                if Some(node.project_id) != self.project {
                    return vec![]; // the workspace changed meanwhile
                }
                let id = node.id;
                self.upsert(node);
                self.select(Some(id));
                let mut calls = vec![];
                // A fork starts its own window; remember that across restarts (ADR 0004 D6).
                if parent_id.is_some() && Some(*project_id) == self.project {
                    self.new_branch = Some(id);
                    self.fork_heads.insert(id);
                    calls.push(Call::SettingsSet {
                        scope: format!("project:{project_id}"),
                        key: FORK_HEADS_KEY.into(),
                        value: Value::from(self.fork_heads.iter().copied().collect::<Vec<_>>()),
                    });
                }
                if let Some(prompt) = self.queued_prompt.take() {
                    calls.push(Call::TurnSend {
                        node_id: id,
                        prompt,
                        options: self.turn_options.clone(),
                        attachments: std::mem::take(&mut self.queued_attachments),
                    });
                } else {
                    self.enter_mode(Mode::Insert);
                    // A root (no parent) is a chat, not a branch (Verify A 05).
                    let what = if parent_id.is_some() {
                        "branch"
                    } else {
                        "chat"
                    };
                    self.status = format!("new {what} #{id} — type a prompt, Enter sends");
                    self.scope_status(id);
                }
                calls
            }
            Call::TurnSend { .. } | Call::TurnResend { .. } => {
                if let Some(t) = parse::<TurnStarted>(value)
                    && Some(t.user_node.project_id) == self.project
                {
                    let id = t.assistant_node.id;
                    // Where the turn continues from (a resend's is the re-asked message's parent).
                    let from = t.user_node.parent_id.unwrap_or(t.user_node.id);
                    self.upsert(t.user_node);
                    self.upsert(t.assistant_node);
                    // Follow the reply only from the window it was sent from: a held message the
                    // queue sent for another chat must not move the user (review-p4 high 2).
                    let here = self
                        .live_selected()
                        .is_none_or(|s| self.on_one_chain(s, from));
                    if here {
                        self.select(Some(id));
                        self.status = "streaming…".into();
                        self.scope_status(id);
                    }
                }
                vec![]
            }
            Call::ContextUsage { .. } => {
                if let Some(u) = parse::<clerse_protocol::ContextUsage>(value) {
                    self.context.insert(u.node_id, u);
                }
                vec![]
            }
            Call::SettingsGet { key, .. } if key == "model" => {
                self.model_name = value.as_str().map(str::to_string);
                vec![]
            }
            Call::SettingsGet { scope, key }
                if key == FORK_HEADS_KEY
                    && self.project.map(|p| format!("project:{p}")).as_ref() == Some(scope) =>
            {
                // Keep forks made while the answer was in flight.
                let stored: Vec<NodeId> = parse(value).unwrap_or_default();
                self.fork_heads.extend(stored);
                vec![]
            }
            // Another project's snapshot, for the menu.
            Call::NodeList { project_id } => {
                self.menu_nodes
                    .insert(*project_id, parse(value).unwrap_or_default());
                vec![]
            }
            Call::SettingsGet { scope, key } if key == FORK_HEADS_KEY => {
                if let Some(id) = scope
                    .strip_prefix("project:")
                    .and_then(|i| i.parse::<ProjectId>().ok())
                {
                    let stored: Vec<NodeId> = parse(value).unwrap_or_default();
                    self.menu_forks.insert(id, stored.into_iter().collect());
                }
                vec![]
            }
            Call::SettingsGet { scope, key } if scope == "global" && key == MENU_SETTINGS[0] => {
                self.timeout_secs = value.as_u64();
                vec![]
            }
            // The daemon stored a menu setting: show it.
            Call::SettingsSet { scope, key, value } if scope == "global" => {
                match key.as_str() {
                    "permission_timeout_secs" => self.timeout_secs = value.as_u64(),
                    "model" => self.model_name = value.as_str().map(str::to_string),
                    _ => {}
                }
                vec![]
            }
            _ => vec![],
        }
    }

    // ---------- daemon events ----------

    pub fn apply(&mut self, event: Event) {
        match event {
            Event::NodeCreated { node } | Event::NodeUpdated { node } => {
                if Some(node.project_id) == self.project {
                    let id = node.id;
                    // A turn starting (its streaming reply appears): follow it, but only in
                    // Normal mode: not under the user's cursor while typing, nor away from a
                    // request card they are answering.
                    let starts = node.role == Role::Assistant
                        && node.status == NodeStatus::Streaming
                        && self.index_of(id).is_none()
                        && self.mode == Mode::Normal;
                    self.upsert(node);
                    // Or nothing selected (an empty project filled from elsewhere): land on it.
                    if starts || self.selected.is_none() {
                        self.select(Some(id));
                    }
                }
            }
            Event::AssistantDelta { node_id, text } => {
                if let Some(n) = self.node_mut(node_id) {
                    n.content.text.push_str(&text);
                    n.status = NodeStatus::Streaming;
                }
            }
            Event::ToolUse {
                node_id,
                id,
                name,
                input,
                started_at,
            } => {
                if let Some(n) = self.node_mut(node_id) {
                    n.content.tools.push(ToolCall {
                        id,
                        name,
                        input,
                        started_at,
                        ..Default::default()
                    });
                }
            }
            Event::ToolResult {
                node_id,
                tool_use_id,
                content,
                is_error,
                finished_at,
            } => {
                let tool = self
                    .node_mut(node_id)
                    .and_then(|n| n.content.tools.iter_mut().find(|t| t.id == tool_use_id));
                if let Some(t) = tool {
                    t.result = Some(content);
                    t.is_error = is_error;
                    t.finished_at = finished_at;
                }
            }
            Event::ControlRequest(req) => {
                // Any project: the daemon routes these to every connection.
                self.push_permission(req);
            }
            Event::PermissionResolved {
                request_id,
                allowed,
                reason,
                tool_use_id,
                outcome,
                resolved_at,
            } => {
                // The node learns the typed outcome now; `node_updated` at turn end says the same.
                if let (Some(tid), Some(outcome), Some(at)) = (&tool_use_id, outcome, resolved_at)
                    && let Some(t) = self
                        .nodes
                        .iter_mut()
                        .flat_map(|n| n.content.tools.iter_mut())
                        .find(|t| &t.id == tid)
                {
                    let requested_at = t.permission.as_ref().map_or(at, |p| p.requested_at);
                    t.permission = Some(ToolPermission {
                        outcome,
                        requested_at,
                        resolved_at: Some(at),
                    });
                }
                let answered = self
                    .answered
                    .iter()
                    .position(|r| r.request_id == request_id)
                    .map(|i| self.answered.remove(i));
                let Some(req) = self.drop_permission(&request_id).or(answered) else {
                    return;
                };
                // The Hub's "Decided today" (cancelled requests never waited on a decision).
                if let (
                    Some(
                        o @ (PermissionOutcome::Allowed
                        | PermissionOutcome::Denied
                        | PermissionOutcome::TimedOut),
                    ),
                    Some(at),
                ) = (outcome, resolved_at)
                {
                    self.decided.insert(
                        0,
                        DecidedPermission {
                            request: req.clone(),
                            outcome: o,
                            reason: reason.clone(),
                            resolved_at: at,
                        },
                    );
                }
                let verdict = if allowed { "allowed" } else { "denied" };
                self.status = if reason.is_empty() {
                    format!("{} {verdict}", req.tool_name)
                } else {
                    format!("{} {verdict}: {reason}", req.tool_name)
                };
            }
            Event::Result {
                node_id,
                text,
                cost_usd,
                is_error,
                reason,
                ..
            } => {
                let text_for_status = text.clone();
                if let Some(n) = self.node_mut(node_id) {
                    n.content.end = reason.or(n.content.end);
                    if n.content.text.is_empty() {
                        n.content.text = text;
                    }
                    n.content.cost_usd = cost_usd.or(n.content.cost_usd);
                    n.status = if is_error {
                        NodeStatus::Error
                    } else {
                        NodeStatus::Done
                    };
                }
                if is_error {
                    let why = first_line_of(&text_for_status);
                    self.set_error(if why.is_empty() {
                        "turn failed".into()
                    } else {
                        format!("turn failed: {why}")
                    });
                } else {
                    self.status = match cost_usd {
                        Some(c) => format!("turn done · ${c:.4}"),
                        None => "turn done".into(),
                    };
                }
                self.scope_status(node_id);
            }
            // The breakdown is fetched by the view layer (`live.rs`) with `context.usage`.
            Event::ContextUsage { .. } => {}
            Event::PlanUpdated { node_id, tasks } => {
                self.plans.insert(node_id, tasks);
            }
            Event::AsideUpdated { aside } => {
                if Some(aside.project_id) == self.project {
                    // The canvas has no Reader pane for btw: a finished answer shows on the
                    // status line (review-5 #11). Only the streaming -> finished step says it.
                    let was_streaming = self
                        .asides
                        .iter()
                        .any(|a| a.id == aside.id && a.status == NodeStatus::Streaming);
                    if was_streaming && aside.status != NodeStatus::Streaming {
                        self.status = match (&aside.status, &aside.content.error) {
                            (NodeStatus::Error, Some(e)) => format!("side question failed: {e}"),
                            _ => format!("btw: {}", one_line(&aside.content.text, 160)),
                        };
                    }
                    self.upsert_aside(aside);
                }
            }
            Event::ProjectUpdated { project } => {
                // A workspace moves between the lists (trash) or changes in place (star, ...).
                self.projects.retain(|p| p.id != project.id);
                self.trashed_projects.retain(|p| p.id != project.id);
                let list = if project.state == clerse_protocol::ItemState::Trashed {
                    &mut self.trashed_projects
                } else {
                    &mut self.projects
                };
                list.push(project);
                list.sort_by_key(|p| p.id);
            }
            Event::AsideDeleted { aside_id } => self.asides.retain(|a| a.id != aside_id),
            Event::NodeDeleted { node_id } => self.drop_subtree(node_id),
            Event::ViewUpdated { view } => self.upsert_view(view),
            Event::ViewDeleted { view_id } => self.views.retain(|v| v.id != view_id),
            Event::AsideDelta { aside_id, text } => {
                if let Some(a) = self.asides.iter_mut().find(|a| a.id == aside_id) {
                    a.content.text.push_str(&text);
                }
            }
            Event::Error {
                node_id,
                message,
                reason,
            } => {
                if let Some(n) = node_id.and_then(|id| self.node_mut(id)) {
                    n.status = NodeStatus::Error;
                    n.content.error = Some(message.clone());
                    n.content.end = reason.or(n.content.end);
                }
                if reason == Some(EndReason::Cancelled) {
                    self.status = "turn cancelled".into();
                } else {
                    self.set_error(format!("error: {message}"));
                }
            }
        }
    }

    // ---------- keys ----------

    /// Handle one key press; returns the calls to send to the daemon.
    pub fn key(&mut self, key: &str) -> Vec<Call> {
        if self.help {
            self.help = false; // any key closes help
            return vec![];
        }
        // The menu owns every key while it shows; request keys act only through the inbox's own
        // actions (SPEC §7.7).
        if self.view == View::Menu {
            return self.menu_key(key);
        }
        if self.switch_view(key) {
            return vec![];
        }
        match self.mode {
            Mode::Normal => self.key_normal(key),
            Mode::Insert => self.key_insert(key),
            Mode::Modal => self.key_modal(key),
            Mode::AddProject => self.key_add_project(key),
        }
    }

    /// `r` Reader, `c` Canvas, `tab` menu and back (SPEC §7.3). Never while typing; a request card
    /// on screen (Modal) does not block them, none of them is a request key.
    fn switch_view(&mut self, key: &str) -> bool {
        if !matches!(self.mode, Mode::Normal | Mode::Modal) {
            return false;
        }
        let to = match (key, self.view) {
            ("tab", View::Menu) => self.view_before_menu,
            ("tab", v) => {
                self.view_before_menu = v;
                // A fresh menu: no half-typed filter, palette or reason from last time.
                self.menu.layer = Layer::None;
                self.menu.editing = Editing::None;
                self.menu.filter.clear();
                View::Menu
            }
            ("r", _) => View::Reader,
            ("c", _) => View::Canvas,
            _ => return false,
        };
        self.pending_g = false;
        self.view = to;
        // While a card has the keys it must be the one on screen: show its thread.
        self.show_front();
        true
    }

    /// Calls that refresh the menu's data; the view sends them when the menu opens. The
    /// `project.list` answer asks for the other projects' nodes (see `on_response`).
    pub fn menu_refresh(&mut self) -> Vec<Call> {
        self.menu_list_pending = true;
        vec![
            Call::ProjectList {
                include_trashed: true,
            },
            Call::SettingsGet {
                scope: "global".into(),
                key: MENU_SETTINGS[0].into(),
            },
            Call::InboxList { since: 0 },
        ]
    }

    /// What the menu shows, as `menu_live` takes it.
    // ponytail: copies every loaded node per call (one per menu key, one per menu frame while it
    // shows): O(all nodes) each time, fine for thousands of nodes. Ceiling: workspaces with tens
    // of thousands of nodes. Upgrade: make `menu_live::Live` borrow (`Live<'a>` over slices).
    pub fn menu_live(&self, now_ms: i64) -> menu_live::Live {
        let mut nodes = self.menu_nodes.clone();
        let mut fork_heads = self.menu_forks.clone();
        if let Some(p) = self.project {
            nodes.insert(p, self.nodes.clone());
            fork_heads.insert(p, self.window_heads());
        }
        menu_live::Live {
            projects: self
                .projects
                .iter()
                .chain(&self.trashed_projects)
                .cloned()
                .collect(),
            nodes,
            fork_heads,
            pending: self.permissions.clone(),
            timeout_secs: self.timeout_secs,
            model: self.model_name.clone(),
            connected: self.connected,
            now_ms,
            current: self.project,
            decided: self.decided.clone(),
        }
    }

    fn menu_key(&mut self, key: &str) -> Vec<Call> {
        let live = self.menu_live(0);
        let calls = match menu_live::key(&mut self.menu, &live, key) {
            Some(a) => self.perform(a),
            None => vec![],
        };
        self.save_prefs();
        calls
    }

    /// The real app's start: restore the UI prefs from `path` (missing or broken = defaults) and
    /// write them back there when the menu changes one.
    pub fn load_prefs(&mut self, path: std::path::PathBuf) {
        let p = crate::prefs::UiPrefs::load(&path);
        self.menu.sidebar_collapsed = p.sidebar_collapsed;
        self.menu.details_collapsed = p.details_collapsed;
        self.menu.suggested_collapsed = p.suggested_collapsed;
        self.prefs = Some((path, p));
    }

    fn save_prefs(&mut self) {
        let now = crate::prefs::UiPrefs {
            sidebar_collapsed: self.menu.sidebar_collapsed,
            details_collapsed: self.menu.details_collapsed,
            suggested_collapsed: self.menu.suggested_collapsed,
        };
        if let Some((path, saved)) = &mut self.prefs
            && now != *saved
        {
            now.save(path);
            *saved = now;
        }
    }

    /// A mouse click in the menu: the same state changes and `Action`s the keys make.
    pub fn menu_click(&mut self, click: menu_live::Click) -> Vec<Call> {
        let live = self.menu_live(0);
        let calls = match menu_live::click(&mut self.menu, &live, click) {
            Some(a) => self.perform(a),
            None => vec![],
        };
        self.save_prefs();
        calls
    }

    /// Carry out a menu `Action`; returns the calls to send.
    pub fn perform(&mut self, action: Action) -> Vec<Call> {
        match action {
            Action::Close => {
                self.leave_menu(self.view_before_menu);
                vec![]
            }
            Action::Run(keys) => {
                self.leave_menu(self.view_before_menu);
                let (view, model): (Vec<&str>, Vec<&str>) =
                    keys.iter().partition(|k| VIEW_KEYS.contains(k));
                self.replay.extend(view);
                model.iter().flat_map(|k| self.key(k)).collect()
            }
            Action::PickFolder => {
                self.replay.push("ctrl-o");
                vec![]
            }
            Action::Open {
                project,
                node,
                reader,
            } => {
                let mut calls = menu_live::restore_on_open(&self.menu_live(0), project, node);
                calls.extend(if Some(project) == self.project {
                    node.map_or_else(Vec::new, |n| self.open_node(n))
                } else {
                    let calls = self.open_project(project);
                    self.select_after_load = node;
                    calls
                });
                self.leave_menu(if reader { View::Reader } else { View::Canvas });
                calls
            }
            // V010-SPEC 3: the Hub's own undo stack (`act` / `undo` / `redo` land on
            // `Surface::Hub` while the Hub shows); the status says what was taken back.
            Action::Do { label, undo, redo } => self.act(&label, undo, redo),
            Action::Undo | Action::Redo => {
                let calls = if action == Action::Undo {
                    self.undo()
                } else {
                    self.redo()
                };
                self.menu.toast = Some(self.status.clone());
                calls
            }
            Action::Send(call) => match &call {
                Call::PermissionRespond { .. } => vec![call],
                // Star, collection, archive, trash: the owner's own writes (never the agent's).
                Call::ProjectUpdate { .. } => vec![call],
                Call::ChatUpdate {
                    by: clerse_protocol::Author::Owner,
                    ..
                } => vec![call],
                Call::SettingsSet { scope, key, .. }
                    if scope == "global" && MENU_SETTINGS.contains(&key.as_str()) =>
                {
                    vec![call]
                }
                _ => vec![],
            },
        }
    }

    fn leave_menu(&mut self, to: View) {
        self.menu.layer = Layer::None;
        self.menu.editing = Editing::None;
        self.view = to;
        self.pending_g = false;
        // A card that has the keys must be the one on screen.
        self.show_front();
    }

    fn key_normal(&mut self, key: &str) -> Vec<Call> {
        // `g g`: remember the first g; any other key cancels it.
        let was_g = std::mem::take(&mut self.pending_g);
        match key {
            "j" => self.step(1),
            "k" => self.step(-1),
            "g" if was_g => self.select(self.shown().first().map(|&i| self.nodes[i].id)),
            "g" => self.pending_g = true,
            "G" => self.select(self.shown().last().map(|&i| self.nodes[i].id)),
            "h" | "left" => self.camera.0 -= PAN_STEP,
            "l" | "right" => self.camera.0 += PAN_STEP,
            "up" => self.camera.1 -= PAN_STEP,
            "down" => self.camera.1 += PAN_STEP,
            "+" | "=" | "-" | "0" => {
                self.zoom = match key {
                    "-" => (self.zoom / 1.25).max(0.4),
                    "0" => 1.0,
                    _ => (self.zoom * 1.25).min(2.5),
                };
                self.follow_pending = true; // keep the selection on screen
            }
            // V010-SPEC 6: `b` branches from the selected message (btw opens from `+` / the radial).
            "b" => return self.branch(),
            "E" => self.arm_description(),
            // V010-SPEC 3 / 4: undo / redo on the focused surface, `a` the collection panel.
            "u" => return self.undo(),
            "ctrl-r" => return self.redo(),
            "a" => self.toggle_collection(),
            "enter" | "i" => {
                if self.project.is_none() {
                    self.status = "add a project first: ctrl-n".into();
                } else {
                    self.set_mode(Mode::Insert);
                }
            }
            "ctrl-n" => {
                self.path_input.set(&self.cwd.clone());
                self.set_mode(Mode::AddProject);
            }
            // V010-SPEC 2: cycle the chats; workspaces switch in the Hub.
            "[" => self.cycle_chat(-1),
            "]" => self.cycle_chat(1),
            ":" => self.status = "command palette: not in v0".into(),
            "ctrl-c" => {
                // Stops the selected chat's turn (several chats may run at once, ADR 0008). With
                // nothing selected it sends nothing: `turn.cancel {}` stops every turn in every
                // workspace and window (the daemon keeps that for old clients; review-6 #6). The
                // daemon's cancel is idempotent, and the turn may be one this window hasn't seen
                // stream yet.
                let Some(node_id) = self.live_selected() else {
                    self.status = "no chat selected".into();
                    return vec![];
                };
                self.status = "cancelling turn…".into();
                return vec![Call::TurnCancel {
                    node_id: Some(node_id),
                }];
            }
            "?" => self.help = true,
            _ => {}
        }
        vec![]
    }

    /// The composer's text input owns editing (ADR 0004 "UI layers"): here only Esc and Enter matter.
    fn key_insert(&mut self, key: &str) -> Vec<Call> {
        match key {
            "escape" => self.set_mode(Mode::Normal),
            "enter" => return self.send(),
            _ => {}
        }
        vec![]
    }

    /// The model, effort and permission mode the nearest user turn at or above `from` asked for,
    /// per field: what a thread (a fork head especially) shows and resends (ADR 0006).
    pub fn inherited_options(&self, from: NodeId) -> clerse_protocol::TurnOptions {
        let mut out = clerse_protocol::TurnOptions::default();
        let mut cur = Some(from);
        while let Some(id) = cur {
            let Some(n) = self.nodes.iter().find(|n| n.id == id) else {
                break;
            };
            if n.role == Role::User {
                let c = &n.content;
                out.model = out.model.or_else(|| c.model.clone());
                out.effort = out.effort.or(c.effort);
                out.permission_mode = out.permission_mode.or(c.permission_mode);
            }
            cur = n.parent_id;
        }
        out
    }

    // ---------- run 7 hooks (G0 hand-off: the UI groups call these) ----------

    /// The surface `u` / `ctrl-r` act on: the Hub while it shows, else this workspace's canvas.
    pub fn surface(&self) -> Option<Surface> {
        if self.view == View::Menu {
            Some(Surface::Hub)
        } else {
            self.project.map(Surface::Canvas)
        }
    }

    /// Record an undoable action on the focused surface; returns `redo` (the action) to send.
    /// Offline nothing is recorded or sent.
    pub fn act(&mut self, label: &str, undo: Vec<Call>, redo: Vec<Call>) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        if let Some(s) = self.surface() {
            self.undo.push(s, Entry::new(label, undo, redo.clone()));
        }
        redo
    }

    /// `u`: take back the focused surface's newest action.
    pub fn undo(&mut self) -> Vec<Call> {
        self.undo_step(true)
    }

    /// `ctrl-r`: do the newest undone action again.
    pub fn redo(&mut self) -> Vec<Call> {
        self.undo_step(false)
    }

    fn undo_step(&mut self, back: bool) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        let Some(s) = self.surface() else {
            return vec![];
        };
        let e = if back {
            self.undo.undo(s)
        } else {
            self.undo.redo(s)
        };
        let Some(e) = e else {
            self.status = if back {
                "nothing to undo"
            } else {
                "nothing to redo"
            }
            .into();
            return vec![];
        };
        let (word, calls) = if back {
            ("undid", e.undo.clone())
        } else {
            ("redid", e.redo.clone())
        };
        self.status = format!("{word} {}", e.label);
        let calls = crate::viewer::rebase_tabs(self, calls);
        // `canvas.set` has no event: the layout it puts back shows at once.
        for c in &calls {
            if let Call::CanvasSet { project_id, layout } = c
                && Some(*project_id) == self.project
            {
                self.layout = Some(layout.clone());
            }
        }
        calls
    }

    /// Delete a branch (the node it starts at and everything under it). No confirm; `u` restores.
    pub fn delete_branch(&mut self, node_id: NodeId) -> Vec<Call> {
        self.act(
            "delete branch",
            vec![Call::NodeRestore { node_id }],
            vec![Call::NodeDelete { node_id }],
        )
    }

    /// Delete a btw. No confirm; `u` restores.
    pub fn delete_aside(&mut self, aside_id: AsideId) -> Vec<Call> {
        self.act(
            "delete btw",
            vec![Call::AsideRestore { aside_id }],
            vec![Call::AsideDelete { aside_id }],
        )
    }

    /// Delete a View (a note is one). `u` restores.
    pub fn delete_view(&mut self, view_id: ViewId) -> Vec<Call> {
        self.act(
            "delete view",
            vec![Call::ViewRestore { view_id }],
            vec![Call::ViewDelete { view_id }],
        )
    }

    /// Close a chat: it leaves the canvas, stays in the Hub, a running turn keeps running.
    /// No confirm; `u` reopens it.
    pub fn close_chat(&mut self, root: NodeId) -> Vec<Call> {
        let canvas = |off_canvas| Call::ChatCanvas {
            node_id: root,
            off_canvas,
        };
        self.act("close chat", vec![canvas(false)], vec![canvas(true)])
    }

    /// Put a closed chat back on the canvas (from the Hub; not an undo entry).
    pub fn reopen_chat(&mut self, root: NodeId) -> Vec<Call> {
        vec![Call::ChatCanvas {
            node_id: root,
            off_canvas: false,
        }]
    }

    /// Save the canvas layout (the caller debounces: after a move or Tidy, not per frame). It
    /// shows at once. With `label` it is undoable: `u` puts the layout before it back.
    pub fn set_layout(&mut self, layout: CanvasLayout, label: Option<&str>) -> Vec<Call> {
        let Some(project_id) = self.project else {
            return vec![];
        };
        let before = self.layout.replace(layout.clone()).unwrap_or_default();
        let set = |layout| Call::CanvasSet { project_id, layout };
        match label {
            Some(l) => self.act(l, vec![set(before)], vec![set(layout)]),
            None => vec![set(layout)],
        }
    }

    /// Turn a btw into a branch (the branch resumes the btw's session). One that already has a
    /// branch jumps to it instead of making a second.
    pub fn aside_branch(&mut self, aside_id: AsideId) -> Vec<Call> {
        let existing = self
            .asides
            .iter()
            .find(|a| a.id == aside_id)
            .and_then(|a| a.branch_node_id)
            // A deleted branch is gone from `nodes`: the daemon makes a new one (aside.rs).
            .filter(|&id| self.index_of(id).is_some());
        match existing {
            Some(id) => {
                self.select(Some(id));
                vec![]
            }
            None => vec![Call::AsideBranch { aside_id }],
        }
    }

    /// `a` and the left hover radial: open / close the selected chat's collection panel.
    pub fn toggle_collection(&mut self) {
        self.collection_open = !self.collection_open;
    }

    /// The chats on the canvas: roots without `off_canvas`, oldest first.
    pub fn chat_roots(&self) -> Vec<&Node> {
        self.nodes
            .iter()
            .filter(|n| n.parent_id.is_none() && !n.content.off_canvas)
            .collect()
    }

    /// The chat `id` belongs to was closed (`chat.canvas`): it is not drawn on the canvas.
    pub fn is_off_canvas(&self, id: NodeId) -> bool {
        self.root_of(id)
            .and_then(|r| self.nodes.iter().find(|n| n.id == r))
            .is_some_and(|r| r.content.off_canvas)
    }

    /// `[` `]`: select the previous / next chat on the canvas (its newest node), wrapping.
    pub fn cycle_chat(&mut self, delta: i64) {
        let roots: Vec<NodeId> = self.chat_roots().iter().map(|n| n.id).collect();
        if roots.is_empty() {
            return;
        }
        let n = roots.len() as i64;
        let cur = self
            .selected
            .and_then(|id| self.root_of(id))
            .and_then(|r| roots.iter().position(|&x| x == r));
        let at = match cur {
            Some(i) => (i as i64 + delta).rem_euclid(n),
            None if delta < 0 => n - 1,
            None => 0,
        };
        self.select(self.chat_newest(roots[at as usize]));
    }

    /// The newest node of chat `root`, branches included. One pass over the chat's nodes:
    /// preorder puts them right after the root, until the next depth-0 node.
    pub fn chat_newest(&self, root: NodeId) -> Option<NodeId> {
        let start = self.index_of(root)?;
        self.nodes[start..]
            .iter()
            .zip(&self.depth[start..])
            .enumerate()
            .take_while(|(i, (_, d))| *i == 0 || **d > 0)
            .map(|(_, (node, _))| node.id)
            .max()
    }

    /// The plan of the branch at `id`: the plan stored there or at its nearest ancestor (what
    /// `plan.get` answers). `None` = no plan.
    pub fn plan_at(&self, mut id: NodeId) -> Option<&[PlanTask]> {
        loop {
            if let Some(p) = self.plans.get(&id) {
                return Some(p);
            }
            id = self.nodes.iter().find(|n| n.id == id)?.parent_id?;
        }
    }

    /// After a load: `plan.get` for every thread tip (a node with no children) at or below a
    /// Task tool call. Answers are stored at the tip, so `plan_at` finds them.
    fn plan_calls(&self) -> Vec<Call> {
        let parents: BTreeSet<NodeId> = self.nodes.iter().filter_map(|n| n.parent_id).collect();
        self.nodes
            .iter()
            .filter(|n| !parents.contains(&n.id))
            .filter(|n| {
                let mut cur = Some(n.id);
                while let Some(id) = cur {
                    let Some(node) = self.nodes.iter().find(|x| x.id == id) else {
                        break;
                    };
                    if node.content.tools.iter().any(|t| is_task_tool(&t.name)) {
                        return true;
                    }
                    cur = node.parent_id;
                }
                false
            })
            .map(|n| Call::PlanGet { node_id: n.id })
            .collect()
    }

    fn upsert_view(&mut self, v: clerse_protocol::View) {
        if Some(v.project_id) != self.project {
            return;
        }
        match self.views.iter_mut().find(|x| x.id == v.id) {
            Some(x) => *x = v,
            None => {
                self.views.push(v);
                self.views.sort_by_key(|x| x.id);
            }
        }
    }

    /// `node_deleted`: drop the node and its subtree; a selection inside moves to its parent.
    fn drop_subtree(&mut self, id: NodeId) {
        let Some(i) = self.index_of(id) else {
            return;
        };
        let parent = self.nodes[i].parent_id;
        // Preorder: every parent comes before its children, so one pass finds the subtree.
        let mut gone = BTreeSet::from([id]);
        for n in &self.nodes[i..] {
            if n.parent_id.is_some_and(|p| gone.contains(&p)) {
                gone.insert(n.id);
            }
        }
        self.nodes.retain(|n| !gone.contains(&n.id));
        self.reorder();
        self.plans.retain(|k, _| !gone.contains(k));
        self.context.retain(|k, _| !gone.contains(k));
        if self.selected.is_some_and(|s| gone.contains(&s)) {
            self.selected = None;
            self.select(parent);
        }
    }

    // ---------- side questions and attachments ----------

    fn upsert_aside(&mut self, a: Aside) {
        match self.asides.iter_mut().find(|x| x.id == a.id) {
            Some(x) => *x = a,
            None => {
                self.asides.push(a);
                self.asides.sort_by_key(|x| std::cmp::Reverse(x.id));
            }
        }
    }

    /// "Side question" in the attach menu: the next Enter asks about the selected message.
    pub fn arm_btw(&mut self) {
        if self.project.is_none() || self.selected.is_none() {
            self.status = "select a message to ask about".into();
        } else {
            self.set_mode(Mode::Insert);
            self.btw_armed = true;
            self.status = "side question: type it, Enter asks, Esc cancels".into();
        }
    }

    /// The root of the chat `id` belongs to.
    fn root_of(&self, mut id: NodeId) -> Option<NodeId> {
        loop {
            let n = self.nodes.iter().find(|n| n.id == id)?;
            match n.parent_id {
                Some(p) => id = p,
                None => return Some(id),
            }
        }
    }

    /// `E`: edit the selected chat's description in the composer (one line; Enter saves, Esc
    /// cancels, an empty text clears it).
    pub fn arm_description(&mut self) {
        let Some(root) = self.live_selected().and_then(|id| self.root_of(id)) else {
            self.status = "select a chat to describe".into();
            return;
        };
        let current = self
            .nodes
            .iter()
            .find(|n| n.id == root)
            .and_then(|n| n.content.description.clone())
            .unwrap_or_default();
        self.set_mode(Mode::Insert);
        self.prompt.set(&current);
        self.desc_armed = Some(root);
        self.status = "description: Enter saves, Esc cancels".into();
    }

    /// The side questions asked from the selected message or anything above it, oldest first.
    pub fn thread_asides(&self) -> Vec<&Aside> {
        let mut chain = BTreeSet::new();
        let mut cur = self.selected;
        while let Some(id) = cur {
            chain.insert(id);
            cur = self
                .nodes
                .iter()
                .find(|n| n.id == id)
                .and_then(|n| n.parent_id);
        }
        let mut v: Vec<&Aside> = self
            .asides
            .iter()
            .filter(|a| a.node_id.is_some_and(|n| chain.contains(&n)))
            .collect();
        v.sort_by_key(|a| a.id);
        v
    }

    /// Put one more chip above the text box; the next turn carries it.
    pub fn attach(&mut self, a: AttachmentInput) {
        let name = a.name.clone();
        match crate::attach::push(&mut self.attachments, a) {
            Ok(()) => self.status = format!("attached {name}"),
            Err(e) => self.set_error(e),
        }
    }

    pub fn attach_path(&mut self, path: &std::path::Path) {
        match crate::attach::read_file(path) {
            Ok(a) => self.attach(a),
            Err(e) => self.set_error(e),
        }
    }

    pub fn remove_attachment(&mut self, i: usize) {
        if i < self.attachments.len() {
            self.attachments.remove(i);
        }
    }

    /// The composer's Enter: send `text` to the selected thread (Continue), or start a root in an
    /// empty project. A refused prompt stays in `prompt` for the view to put back.
    pub fn submit(&mut self, text: &str) -> Vec<Call> {
        self.prompt.set(text);
        self.send()
    }

    /// Send `text` as a turn on `node`, not on the selection (a held message, once the reply
    /// it waited for is done). Offline, the text comes back as the prompt.
    pub fn submit_to(&mut self, node: NodeId, text: &str) -> Vec<Call> {
        if !self.connected {
            self.restore_prompt(text);
            return vec![];
        }
        vec![Call::TurnSend {
            node_id: node,
            prompt: text.into(),
            options: self.turn_options.clone(),
            attachments: vec![],
        }]
    }

    fn key_add_project(&mut self, key: &str) -> Vec<Call> {
        match key {
            "escape" => self.set_mode(Mode::Normal),
            "enter" => {
                let path = expand_tilde(self.path_input.text.trim(), self.home.as_deref());
                if path.is_empty() {
                    self.status = "path is empty".into();
                    return vec![];
                }
                self.path_input.take();
                self.set_mode(Mode::Normal);
                return vec![Call::ProjectAdd { path }];
            }
            k => {
                self.path_input.edit(k);
            }
        }
        vec![]
    }

    fn key_modal(&mut self, key: &str) -> Vec<Call> {
        let Some(req) = self.front().cloned() else {
            self.leave_modal();
            return vec![];
        };
        // Only the card on screen answers (SPEC §7.7). The selection can be elsewhere (the request
        // arrived while typing in another thread, then a click left the composer): bring the
        // card on screen and let this key do nothing else.
        if self.selected != Some(req.node_id) {
            if key == "escape" {
                self.prev_mode = Mode::Normal;
                self.disarm(); // Esc cancels an armed edit, as it does in the composer
            }
            self.show_front();
            return vec![];
        }
        if is_question(&req) {
            return self.key_question(&req, key);
        }
        if key == "escape" {
            // Esc leaves the composer: once the card is answered, stay on the canvas. The card
            // may belong to another thread than the one typed in: bring it on screen. An armed
            // edit (description, resend) is cancelled, as Esc does in the composer.
            self.prev_mode = Mode::Normal;
            self.disarm();
            self.show_front();
            return vec![];
        }
        let decision = match key {
            "y" => Decision::Allow,
            "n" => Decision::Deny,
            "a" => Decision::AllowAlways,
            "d" => Decision::Defer,
            _ => return vec![],
        };
        let message = match decision {
            Decision::Deny => Some("denied by user".to_string()),
            Decision::Defer => Some("deferred by user (v0: treated as deny)".to_string()),
            _ => None,
        };
        // The request leaves the queue on `permission_resolved`, which every
        // client receives — so two windows stay in sync.
        self.status = format!("{} → {:?}…", req.tool_name, decision);
        vec![Call::PermissionRespond {
            request_id: req.request_id,
            decision,
            updated_input: None,
            message,
        }]
    }

    fn key_question(&mut self, req: &PermissionRequest, key: &str) -> Vec<Call> {
        // Declining must work whatever the question data looks like.
        if matches!(key, "n" | "escape") {
            self.status = "question declined".into();
            return vec![Call::PermissionRespond {
                request_id: req.request_id.clone(),
                decision: Decision::Deny,
                updated_input: None,
                message: Some("user declined to answer".into()),
            }];
        }
        let qs = questions(req);
        let Some(q) = qs.get(self.answers.len()) else {
            return vec![];
        };
        let count = q.options.len();
        let pick = match key {
            "j" | "down" => {
                self.option_cursor = (self.option_cursor + 1).min(count.saturating_sub(1));
                None
            }
            "k" | "up" => {
                self.option_cursor = self.option_cursor.saturating_sub(1);
                None
            }
            "enter" => Some(self.option_cursor),
            k => k
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=count).contains(n))
                .map(|n| n - 1),
        };
        let Some(i) = pick.filter(|&i| i < count) else {
            return vec![];
        };
        // ponytail: multiSelect questions take one option; add toggling if claude
        // starts asking multi-select ones in practice.
        self.answers
            .insert(q.question.clone(), Value::String(q.options[i].0.clone()));
        self.option_cursor = 0;
        if self.answers.len() < qs.len() {
            return vec![]; // next question
        }
        let mut input = req.input.clone();
        if let Some(obj) = input.as_object_mut() {
            obj.insert("answers".into(), Value::Object(self.answers.clone()));
        }
        self.status = "answer sent".into();
        vec![Call::PermissionRespond {
            request_id: req.request_id.clone(),
            decision: Decision::Allow,
            updated_input: Some(input),
            message: None,
        }]
    }

    /// Index of the question the modal is showing (AskUserQuestion only).
    pub fn question_index(&self) -> usize {
        self.answers.len()
    }

    /// Text typed while not in a text mode is ignored; in Insert/AddProject it
    /// lands at the cursor (clipboard paste).
    pub fn paste(&mut self, text: &str) {
        match self.mode {
            Mode::Insert => self.prompt.insert(text),
            Mode::AddProject => self.path_input.insert(text),
            _ => {}
        }
    }

    // ---------- actions ----------

    fn send(&mut self) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected — prompt kept".into();
            return vec![];
        }
        // A description: the composer text, possibly empty (clears it), saved as the owner's.
        if let Some(node_id) = self.desc_armed.take() {
            let text = self.prompt.take();
            self.enter_mode(Mode::Normal);
            return vec![Call::ChatUpdate {
                node_id,
                title: None,
                description: Some(text.trim().to_owned()),
                by: clerse_protocol::Author::Owner,
                starred: None,
                collection: None,
                state: None,
            }];
        }
        if self.prompt.text.trim().is_empty() {
            self.status = "empty prompt — type something, or Esc".into();
            return vec![];
        }
        // A side question: not a turn, not in the chat (ADR 0007).
        if self.btw_armed {
            let Some(node_id) = self.live_selected() else {
                self.status = "select a message to ask about".into();
                return vec![];
            };
            let prompt = self.prompt.take();
            self.enter_mode(Mode::Normal);
            return vec![Call::AsideAsk { node_id, prompt }];
        }
        // Editing a sent message: the text goes as a new sibling turn of it (ADR 0005).
        if let Some(node_id) = self.resend.take() {
            let prompt = Some(self.prompt.take());
            self.enter_mode(Mode::Normal);
            return vec![Call::TurnResend { node_id, prompt }];
        }
        // The daemon only continues from an assistant node or fills a draft.
        let target = self.live_selected().map(|id| self.send_target(id));
        if let Some(None) = target {
            self.status = "this prompt has no reply yet — select its reply, or b to branch".into();
            return vec![];
        }
        let prompt = self.prompt.take();
        self.enter_mode(Mode::Normal);
        match target.flatten() {
            Some(node_id) => vec![Call::TurnSend {
                node_id,
                prompt,
                options: self.turn_options.clone(),
                attachments: std::mem::take(&mut self.attachments),
            }],
            None => {
                // Empty project: make a root first, send when it exists.
                let Some(project_id) = self.project else {
                    self.prompt.set(&prompt);
                    self.status = "add a project first: ctrl-n".into();
                    return vec![];
                };
                self.queued_prompt = Some(prompt);
                self.queued_attachments = std::mem::take(&mut self.attachments);
                vec![Call::BranchCreate {
                    project_id,
                    parent_id: None,
                }]
            }
        }
    }

    /// Where a prompt typed on `id` goes: drafts and assistant nodes take it
    /// directly; an answered user node continues from its newest reply, if any.
    fn send_target(&self, id: NodeId) -> Option<NodeId> {
        let node = self.nodes.iter().find(|n| n.id == id)?;
        if node.role == Role::Assistant || node.status == NodeStatus::Draft {
            return Some(id);
        }
        self.nodes
            .iter()
            .filter(|n| n.parent_id == Some(id) && n.role == Role::Assistant)
            .map(|n| n.id)
            .max()
    }

    /// Retry: ask the sent user message `user_node` again, unchanged, as a new sibling turn.
    pub fn retry(&mut self, user_node: NodeId) -> Vec<Call> {
        if !self.connected {
            self.status = "not connected".into();
            return vec![];
        }
        self.status = "retrying…".into();
        vec![Call::TurnResend {
            node_id: user_node,
            prompt: None,
        }]
    }

    /// Edit-and-resend: returns the sent message's text for the box and arms `resend`, so the
    /// next Enter sends the edited text as a new sibling turn (the original stays). Esc drops it.
    /// None (and nothing armed) unless `id` is a sent user message.
    pub fn edit_resend(&mut self, id: NodeId) -> Option<String> {
        let n = self.nodes.iter().find(|n| n.id == id)?;
        if n.role != Role::User || n.status == NodeStatus::Draft {
            return None;
        }
        let text = n.content.text.clone();
        self.resend = Some(id);
        self.enter_mode(Mode::Insert);
        self.status = "editing: Enter sends it as a new branch, Esc cancels".into();
        Some(text)
    }

    /// A new root chat in this project (the bar's "New chat"): a root draft, then Insert mode.
    pub fn new_root_chat(&mut self) -> Vec<Call> {
        let Some(project_id) = self.project else {
            self.status = "add a project first: ctrl-n".into();
            return vec![];
        };
        vec![Call::BranchCreate {
            project_id,
            parent_id: None,
        }]
    }

    /// `b`: a new branch from the selected message (or back into an empty draft there).
    pub fn branch(&mut self) -> Vec<Call> {
        let Some(project_id) = self.project else {
            self.status = "add a project first: ctrl-n".into();
            return vec![];
        };
        // Reuse an empty draft (the node itself, or a child of it) instead of piling up more.
        let sel = self.live_selected();
        let draft = sel.and_then(|sel| {
            self.nodes.iter().find(|n| {
                n.status == NodeStatus::Draft
                    && (n.id == sel || (n.parent_id == Some(sel) && n.content.text.is_empty()))
            })
        });
        if let Some(id) = draft.map(|n| n.id) {
            self.select(Some(id));
            // The ring's New branch can run while a request waits: the composer opens after it.
            self.enter_mode(Mode::Insert);
            return vec![];
        }
        vec![Call::BranchCreate {
            project_id,
            parent_id: sel,
        }]
    }

    /// `j` / `k`: the next / previous node drawn on the canvas (closed chats are skipped).
    fn step(&mut self, delta: i64) {
        let shown = self.shown();
        if shown.is_empty() {
            return;
        }
        let sel = self.selected_index();
        let at = shown
            .iter()
            .position(|&i| Some(i) == sel)
            .map_or(-1, |p| p as i64);
        let next = (at + delta).clamp(0, shown.len() as i64 - 1) as usize;
        self.select(Some(self.nodes[shown[next]].id));
    }

    /// Indices into `nodes` of the nodes in chats on the canvas (not closed), in preorder.
    fn shown(&self) -> Vec<usize> {
        let mut off = false;
        self.nodes
            .iter()
            .zip(&self.depth)
            .enumerate()
            .filter_map(|(i, (n, d))| {
                if *d == 0 {
                    off = n.content.off_canvas;
                }
                (!off).then_some(i)
            })
            .collect()
    }

    /// Where a prompt, `b` or a btw goes: the selection, only while it is a loaded node in a
    /// chat on the canvas. A selection left in a closed chat or on a deleted node is `None`
    /// (the canvas shows the "New chat" window then), so nothing is sent where it cannot be seen.
    pub fn live_selected(&self) -> Option<NodeId> {
        self.selected
            .filter(|&id| self.index_of(id).is_some() && !self.is_off_canvas(id))
    }

    /// Opening `id` (Hub, inbox, Suggested card): select it and, if its chat was closed, put the
    /// chat back on the canvas (V010-SPEC 2 "reopening restores ...").
    fn open_node(&mut self, id: NodeId) -> Vec<Call> {
        self.select(Some(id));
        match self.root_of(id) {
            Some(root) if self.is_off_canvas(id) => self.reopen_chat(root),
            _ => vec![],
        }
    }

    // ---------- helpers ----------

    /// Move the selection (keys, clicks on a window, a request's owning thread).
    pub fn select(&mut self, id: Option<NodeId>) {
        if let Some(id) = id {
            // An armed edit belongs to its thread: another branch's click must not receive it.
            if let Some(edited) = self.resend
                && !self.on_one_chain(edited, id)
            {
                self.resend = None;
                self.status = "edit cancelled: you moved to another thread".into();
            }
            self.selected = Some(id);
            self.follow_pending = true;
        }
    }

    /// `a` is `b` or an ancestor of it, or the other way round.
    fn on_one_chain(&self, a: NodeId, b: NodeId) -> bool {
        let above = |from: NodeId, target: NodeId| {
            let mut cur = Some(from);
            while let Some(id) = cur {
                if id == target {
                    return true;
                }
                cur = self
                    .nodes
                    .iter()
                    .find(|n| n.id == id)
                    .and_then(|n| n.parent_id);
            }
            false
        };
        above(a, b) || above(b, a)
    }

    /// Leaving the composer: drop what it was armed for. A description loaded by `E` is cleared
    /// from the box too, so Esc does not leave it behind as a draft prompt (review-6 #3).
    fn disarm(&mut self) {
        self.resend = None;
        self.btw_armed = false;
        if self.desc_armed.take().is_some() {
            self.prompt.take();
        }
    }

    fn set_mode(&mut self, mode: Mode) {
        if mode == Mode::Normal {
            self.disarm();
        }
        self.mode = mode;
    }

    /// Like `set_mode`, but while a modal is up the mode takes effect when it closes.
    fn enter_mode(&mut self, mode: Mode) {
        if mode == Mode::Normal {
            self.disarm();
        }
        if self.mode == Mode::Modal {
            self.prev_mode = mode;
        } else {
            self.mode = mode;
        }
    }

    /// Remove a request from the queue (resolved event or our own reply).
    fn drop_permission(&mut self, request_id: &str) -> Option<PermissionRequest> {
        let i = self
            .permissions
            .iter()
            .position(|p| p.request_id == request_id)?;
        let was_front = self.front_request() == Some(request_id);
        let req = self.permissions.remove(i);
        if was_front {
            self.reset_question();
        }
        if self.front().is_none() {
            self.leave_modal();
        }
        Some(req)
    }

    fn push_permission(&mut self, req: PermissionRequest) {
        if self
            .permissions
            .iter()
            .any(|p| p.request_id == req.request_id)
        {
            return;
        }
        let owner = req.node_id;
        self.permissions.push(req);
        if self.front().is_none() {
            // No card can be drawn (another project, a closed chat, a node not loaded): inbox
            // badge only, keys stay where they are.
            return;
        }
        // Put the card on screen: select the thread that owns it, unless the user is typing
        // (the composer must not jump to another thread under their cursor).
        if !matches!(self.mode, Mode::Insert | Mode::AddProject) && self.index_of(owner).is_some() {
            self.select(Some(owner));
        }
        self.enter_modal();
    }

    /// In request mode, select the thread that owns the front request, so its card is the one
    /// on screen when the keys answer it.
    fn show_front(&mut self) {
        let owner = self.front().map(|p| p.node_id);
        if self.mode == Mode::Modal && owner.is_some_and(|o| self.index_of(o).is_some()) {
            self.select(owner);
        }
    }

    fn enter_modal(&mut self) {
        if self.mode != Mode::Modal {
            self.prev_mode = self.mode;
            self.mode = Mode::Modal;
            self.reset_question();
        }
    }

    fn leave_modal(&mut self) {
        if self.mode == Mode::Modal {
            self.mode = self.prev_mode;
        }
    }

    fn reset_question(&mut self) {
        self.option_cursor = 0;
        self.answers.clear();
    }

    fn node_mut(&mut self, id: NodeId) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    /// Insert or replace a node, then restore preorder.
    fn upsert(&mut self, node: Node) {
        match self.index_of(node.id) {
            Some(i) => self.nodes[i] = node,
            None => self.nodes.push(node),
        }
        self.reorder();
    }

    fn reorder(&mut self) {
        let order = preorder(&self.nodes);
        let mut old: Vec<Option<Node>> = std::mem::take(&mut self.nodes)
            .into_iter()
            .map(Some)
            .collect();
        self.depth = order.iter().map(|&(_, d)| d).collect();
        self.nodes = order.iter().filter_map(|&(i, _)| old[i].take()).collect();
        self.sync_modal();
    }

    /// The node set changed (a chat closed or reopened, nodes loaded or deleted): request mode
    /// follows whether a card is drawn. A reopened chat's card takes the keys and comes on
    /// screen; when the drawn card's chat closes, the keys go back to the canvas.
    fn sync_modal(&mut self) {
        match (self.front().is_some(), self.mode) {
            (true, Mode::Normal) => {
                self.enter_modal();
                self.show_front();
            }
            (false, Mode::Modal) => self.leave_modal(),
            _ => {}
        }
    }
}

/// Claude's plan tools (V010-SPEC 10): the daemon builds the plan from them; the plan card stands
/// in for their tool lines.
pub fn is_task_tool(name: &str) -> bool {
    matches!(name, "TaskCreate" | "TaskUpdate" | "TaskList" | "TaskGet")
}

/// Settings key holding a project's fork heads (scope `project:<id>`).
pub const FORK_HEADS_KEY: &str = "ui.fork_heads";

/// `text` on one line, at most `max` characters, "…" when cut.
fn one_line(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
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

fn method_name(call: &Call) -> String {
    // The serialized `method` tag is the name users see in docs (e.g. "turn.send").
    serde_json::to_value(call)
        .ok()
        .and_then(|v| v.get("method").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_else(|| "request".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clerse_protocol::NodeContent;
    use serde_json::json;

    fn node(id: NodeId, parent: Option<NodeId>, role: Role) -> Node {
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

    fn project(id: ProjectId, name: &str) -> Project {
        Project {
            id,
            path: format!("/tmp/{name}"),
            name: name.into(),
            created_at: 0,
            ..Default::default()
        }
    }

    /// Model with project 1 open and the SPEC §7.2 tree: 1 → 2 → {3, 4}, given
    /// in scrambled order like a daemon replay might.
    fn model() -> Model {
        let mut m = Model::new("/home/me");
        m.on_connected();
        let calls = m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([project(1, "a")])),
        );
        assert_eq!(
            calls,
            vec![
                Call::EventsSubscribe { project_id: 1 },
                Call::NodeList { project_id: 1 },
                Call::AsideList { project_id: 1 },
                Call::SettingsGet {
                    scope: "project:1".into(),
                    key: FORK_HEADS_KEY.into()
                },
                Call::ViewList { project_id: 1 },
                Call::CanvasGet { project_id: 1 },
            ]
        );
        let nodes = vec![
            node(4, Some(2), Role::User),
            node(1, None, Role::User),
            node(3, Some(2), Role::User),
            node(2, Some(1), Role::Assistant),
        ];
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        m
    }

    fn aside(id: i64, node: Option<NodeId>, status: NodeStatus) -> Aside {
        Aside {
            id,
            project_id: 1,
            node_id: node,
            question: format!("q{id}"),
            status,
            content: Default::default(),
            created_at: id,
            branch_node_id: None,
        }
    }

    fn att(name: &str) -> AttachmentInput {
        AttachmentInput {
            kind: clerse_protocol::AttachmentKind::File,
            name: name.into(),
            media_type: None,
            data: "x".into(),
        }
    }

    #[test]
    fn chips_ride_the_next_send_and_come_back_when_it_fails() {
        let mut m = model();
        m.select(Some(2));
        m.attach(att("a.rs"));
        m.attach(att("b.rs"));
        m.remove_attachment(0);
        let calls = m.submit("hi");
        let [Call::TurnSend { attachments, .. }] = &calls[..] else {
            panic!("{calls:?}")
        };
        assert_eq!(attachments, &vec![att("b.rs")]);
        assert!(m.attachments.is_empty(), "taken by the send");
        // The daemon refused: prompt and chips are back for another try.
        m.on_send_failed(&calls[0]);
        assert_eq!((m.prompt.text.as_str(), m.attachments.len()), ("hi", 1));
    }

    #[test]
    fn side_questions_arm_ask_list_delete_and_branch() {
        let mut m = model();
        m.select(Some(2));
        // Arming (attach menu); Enter asks about the selected message instead of sending a turn.
        m.arm_btw();
        assert!(m.btw_armed && m.mode == Mode::Insert);
        assert_eq!(
            m.submit("why?"),
            vec![Call::AsideAsk {
                node_id: 2,
                prompt: "why?".into()
            }]
        );
        assert!(!m.btw_armed && m.mode == Mode::Normal);
        // Esc disarms.
        m.arm_btw();
        press(&mut m, &["escape"]);
        assert!(!m.btw_armed);
        // The answer streams in by event and the list reply fills the history.
        m.apply(Event::AsideUpdated {
            aside: aside(5, Some(2), NodeStatus::Streaming),
        });
        m.apply(Event::AsideDelta {
            aside_id: 5,
            text: "ab".into(),
        });
        m.apply(Event::AsideDelta {
            aside_id: 5,
            text: "c".into(),
        });
        assert_eq!(m.asides[0].content.text, "abc");
        // Finishing shows the answer on the status line once.
        let mut done = aside(5, Some(2), NodeStatus::Done);
        done.content.text = "It is\nfour.".into();
        m.apply(Event::AsideUpdated { aside: done });
        assert_eq!(m.status, "btw: It is four.");
        m.on_response(
            &Call::AsideList { project_id: 1 },
            Ok(json!([
                aside(7, Some(2), NodeStatus::Done),
                aside(5, Some(2), NodeStatus::Done),
                aside(6, Some(3), NodeStatus::Done)
            ])),
        );
        // From message 2 only the asides on it and above it show; node 3 is a sibling branch.
        let ids: Vec<_> = m.thread_asides().iter().map(|a| a.id).collect();
        assert_eq!(ids, [5, 7]);
        // Delete (the history View's button; no key any more) is undoable.
        assert_eq!(m.delete_aside(7), vec![Call::AsideDelete { aside_id: 7 }]);
        m.on_response(&Call::AsideDelete { aside_id: 7 }, Ok(Value::Null));
        assert!(m.asides.iter().all(|a| a.id != 7));
        // Turn into branch resumes the btw's session on the daemon (aside.branch), no re-ask.
        assert_eq!(m.aside_branch(5), vec![Call::AsideBranch { aside_id: 5 }]);
        // Another project's asides never show.
        let mut other = aside(8, Some(2), NodeStatus::Done);
        other.project_id = 2;
        m.apply(Event::AsideUpdated { aside: other });
        assert!(m.asides.iter().all(|a| a.id != 8));
    }

    fn ids(m: &Model) -> Vec<NodeId> {
        m.nodes.iter().map(|n| n.id).collect()
    }

    fn press(m: &mut Model, keys: &[&str]) -> Vec<Call> {
        keys.iter().flat_map(|k| m.key(k)).collect()
    }

    fn permission(id: &str, tool: &str, input: Value) -> PermissionRequest {
        PermissionRequest {
            request_id: id.into(),
            project_id: 1,
            node_id: 2,
            tool_name: tool.into(),
            input,
            description: None,
            decision_reason: None,
            deadline_ms: 0,
            tool_use_id: None,
        }
    }

    #[test]
    fn node_list_is_kept_in_preorder_and_newest_is_selected() {
        let m = model();
        assert_eq!(ids(&m), vec![1, 2, 3, 4]);
        assert_eq!(m.depth, vec![0, 1, 2, 2]);
        assert_eq!(m.selected, Some(4));
    }

    #[test]
    fn j_k_walk_tree_order_and_stop_at_ends() {
        let mut m = model();
        press(&mut m, &["g", "g"]);
        assert_eq!(m.selected, Some(1));
        press(&mut m, &["j", "j"]);
        assert_eq!(m.selected, Some(3));
        press(&mut m, &["j", "j", "j"]);
        assert_eq!(m.selected, Some(4));
        press(&mut m, &["k"]);
        assert_eq!(m.selected, Some(3));
        press(&mut m, &["k", "k", "k", "k"]);
        assert_eq!(m.selected, Some(1));
    }

    #[test]
    fn gg_needs_two_gs_and_capital_g_jumps_to_last() {
        let mut m = model();
        press(&mut m, &["g", "g"]);
        assert_eq!(m.selected, Some(1));
        press(&mut m, &["G"]);
        assert_eq!(m.selected, Some(4));
        // A key between the two g's cancels the chord.
        press(&mut m, &["g", "k", "g"]);
        assert_eq!(m.selected, Some(3));
    }

    #[test]
    fn b_branches_from_the_selected_node_and_enters_insert() {
        let mut m = model();
        press(&mut m, &["k"]); // select 3
        let calls = press(&mut m, &["b"]);
        assert_eq!(
            calls,
            vec![Call::BranchCreate {
                project_id: 1,
                parent_id: Some(3)
            }]
        );
        let mut draft = node(9, Some(3), Role::User);
        draft.status = NodeStatus::Draft;
        m.on_response(&calls[0], Ok(json!(draft)));
        assert_eq!(m.selected, Some(9));
        assert_eq!(m.mode, Mode::Insert);
        assert_eq!(ids(&m), vec![1, 2, 3, 9, 4]);
    }

    #[test]
    fn enter_inserts_esc_returns_to_normal() {
        let mut m = model();
        press(&mut m, &["enter"]);
        assert_eq!(m.mode, Mode::Insert);
        // In insert mode, j belongs to the text input, not navigation (and not the model).
        press(&mut m, &["j"]);
        assert!(m.prompt.text.is_empty());
        assert_eq!(m.selected, Some(4));
        press(&mut m, &["escape"]);
        assert_eq!(m.mode, Mode::Normal);
    }

    #[test]
    fn insert_enter_sends_prompt_to_selected_node() {
        let mut m = model();
        press(&mut m, &["k", "k", "enter"]); // 2: an assistant node
        let calls = m.submit("hi");
        assert_eq!(
            calls,
            vec![Call::TurnSend {
                node_id: 2,
                prompt: "hi".into(),
                options: Default::default(),
                attachments: vec![],
            }]
        );
        assert_eq!(m.mode, Mode::Normal);
        assert!(m.prompt.text.is_empty());
    }

    #[test]
    fn answered_user_node_sends_from_its_reply_or_refuses() {
        let mut m = model();
        press(&mut m, &["g", "g", "enter"]); // 1: user node whose reply is 2
        let calls = m.submit("x");
        assert_eq!(
            calls,
            vec![Call::TurnSend {
                node_id: 2,
                prompt: "x".into(),
                options: Default::default(),
                attachments: vec![],
            }]
        );
        press(&mut m, &["G", "enter"]); // 4: user node without a reply
        let calls = m.submit("y");
        assert!(calls.is_empty());
        assert_eq!(m.mode, Mode::Insert);
        assert_eq!(m.prompt.text, "y", "prompt kept");
    }

    #[test]
    fn capital_e_edits_the_chats_description_in_the_composer() {
        let mut m = model();
        m.nodes[0].content.description = Some("old".into());
        press(&mut m, &["E"]);
        assert_eq!(m.mode, Mode::Insert);
        assert_eq!(m.prompt.text, "old", "starts from the stored text");
        m.prompt.set("  new words ");
        let root = m.nodes[0].id;
        assert_eq!(
            press(&mut m, &["enter"]),
            vec![Call::ChatUpdate {
                node_id: root,
                title: None,
                description: Some("new words".into()),
                by: clerse_protocol::Author::Owner,
                starred: None,
                collection: None,
                state: None,
            }]
        );
        assert!(m.desc_armed.is_none() && m.mode == Mode::Normal);
        // Esc cancels; an empty text clears.
        press(&mut m, &["E", "escape"]);
        assert!(m.desc_armed.is_none() && m.mode == Mode::Normal);
        press(&mut m, &["E"]);
        m.prompt.set("");
        let calls = press(&mut m, &["enter"]);
        assert!(matches!(
            &calls[..],
            [Call::ChatUpdate { description: Some(d), .. }] if d.is_empty()
        ));
    }

    #[test]
    fn ctrl_c_cancels_the_selected_chat_and_sends_nothing_without_one() {
        let mut m = model();
        // The turn may be in another project or not streamed here yet; it names the selected chat.
        assert!(m.selected.is_some());
        let cancel = Call::TurnCancel {
            node_id: m.selected,
        };
        assert_eq!(m.key("ctrl-c"), vec![cancel.clone()]);
        m.apply(Event::AssistantDelta {
            node_id: 2,
            text: "…".into(),
        });
        assert_eq!(m.key("ctrl-c"), vec![cancel]);
        // Nothing selected: nothing is sent (the old `{}` meant every turn in every workspace;
        // review-6 #6 changed this test on purpose).
        m.selected = None;
        assert!(m.key("ctrl-c").is_empty());
        assert_eq!(m.status, "no chat selected");
    }

    #[test]
    fn whitespace_prompt_is_rejected_with_a_message() {
        let mut m = model();
        press(&mut m, &["enter"]);
        let calls = m.submit("  ");
        assert!(calls.is_empty());
        assert_eq!(m.mode, Mode::Insert);
        assert!(m.status.contains("empty prompt"));
    }

    #[test]
    fn busy_turn_send_gives_the_prompt_back() {
        let mut m = model();
        press(&mut m, &["k", "k", "enter"]);
        let calls = m.submit("x");
        m.on_response(
            &calls[0],
            Err(RpcError {
                code: "busy".into(),
                message: "a turn is running".into(),
            }),
        );
        assert_eq!(m.prompt.text, "x");
        assert!(m.status.contains("turn.send"));
    }

    #[test]
    fn prompt_in_empty_project_creates_a_root_then_sends() {
        let mut m = Model::new("/");
        m.on_connected();
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([project(1, "a")])),
        );
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
        press(&mut m, &["enter"]);
        let calls = m.submit("hi");
        assert_eq!(
            calls,
            vec![Call::BranchCreate {
                project_id: 1,
                parent_id: None
            }]
        );
        let next = m.on_response(&calls[0], Ok(json!(node(1, None, Role::User))));
        assert_eq!(
            next,
            vec![Call::TurnSend {
                node_id: 1,
                prompt: "hi".into(),
                options: Default::default(),
                attachments: vec![],
            }]
        );
    }

    #[test]
    fn turn_started_selects_the_assistant_node() {
        let mut m = model();
        press(&mut m, &["k", "k", "enter"]);
        let calls = m.submit("x");
        let mut a = node(6, Some(5), Role::Assistant);
        a.status = NodeStatus::Streaming;
        let started = json!({"user_node": node(5, Some(2), Role::User), "assistant_node": a});
        m.on_response(&calls[0], Ok(started));
        assert_eq!(m.selected, Some(6));
        assert_eq!(ids(&m), vec![1, 2, 3, 4, 5, 6]);
    }

    /// review-p4 high 2: a held message the queue sends for chat A must not pull the user out of
    /// chat B, where they are typing.
    #[test]
    fn a_turn_started_in_another_window_keeps_the_selection() {
        let mut m = model();
        m.upsert(node(5, None, Role::User));
        m.upsert(node(6, Some(5), Role::Assistant));
        m.select(Some(6));
        press(&mut m, &["enter"]);
        let call = Call::TurnSend {
            node_id: 4,
            prompt: "held".into(),
            options: Default::default(),
            attachments: vec![],
        };
        let mut a = node(8, Some(7), Role::Assistant);
        a.status = NodeStatus::Streaming;
        let started = json!({"user_node": node(7, Some(4), Role::User), "assistant_node": a});
        m.on_response(&call, Ok(started));
        assert_eq!(m.selected, Some(6), "typing in chat B stays in B");
        assert_eq!(m.mode, Mode::Insert);
        assert!(
            m.index_of(8).is_some(),
            "the reply is still shown in its chat"
        );
    }

    #[test]
    fn permission_keys_map_to_decisions() {
        for (key, decision) in [
            ("y", Decision::Allow),
            ("n", Decision::Deny),
            ("a", Decision::AllowAlways),
            ("d", Decision::Defer),
        ] {
            let mut m = model();
            m.apply(Event::ControlRequest(permission(
                "r1",
                "Write",
                json!({"file_path": "x"}),
            )));
            assert_eq!(m.mode, Mode::Modal);
            // Navigation keys do nothing while a modal is up.
            assert!(m.key("j").is_empty());
            let calls = m.key(key);
            assert!(
                matches!(&calls[..], [Call::PermissionRespond { request_id, decision: d, .. }]
                    if request_id == "r1" && *d == decision),
                "{key}: {calls:?}"
            );
            m.apply(Event::PermissionResolved {
                request_id: "r1".into(),
                allowed: decision == Decision::Allow,
                reason: String::new(),
                outcome: None,
                resolved_at: None,
                tool_use_id: None,
            });
            assert_eq!(m.mode, Mode::Normal);
            assert!(m.permissions.is_empty());
        }
    }

    #[test]
    fn modal_returns_to_insert_and_keeps_the_draft() {
        let mut m = model();
        // The draft itself lives in the composer's text input (views); the model keeps the mode.
        press(&mut m, &["enter"]);
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        assert_eq!(m.mode, Mode::Modal);
        // A duplicate (e.g. re-sent on subscribe) is not queued twice.
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        assert_eq!(m.permissions.len(), 1);
        m.apply(Event::PermissionResolved {
            request_id: "r1".into(),
            allowed: false,
            reason: "timed out".into(),
            outcome: None,
            resolved_at: None,
            tool_use_id: None,
        });
        assert_eq!(m.mode, Mode::Insert);
        assert_eq!(
            m.selected,
            Some(4),
            "typing: the card does not move the selection"
        );
        assert!(m.status.contains("timed out"));
    }

    #[test]
    fn ask_user_question_answers_with_the_picked_label() {
        let input = json!({"questions": [{
            "question": "Do you prefer red or blue?", "header": "Color", "multiSelect": false,
            "options": [{"label": "Red", "description": "r"}, {"label": "Blue", "description": "b"}]
        }]});
        let mut m = model();
        m.apply(Event::ControlRequest(permission(
            "q1",
            "AskUserQuestion",
            input.clone(),
        )));
        // y is not an answer here; j moves to Blue, Enter picks it.
        assert!(m.key("y").is_empty());
        let calls = press(&mut m, &["j", "j", "enter"]);
        let mut expected = input.clone();
        expected["answers"] = json!({"Do you prefer red or blue?": "Blue"});
        assert_eq!(
            calls,
            vec![Call::PermissionRespond {
                request_id: "q1".into(),
                decision: Decision::Allow,
                updated_input: Some(expected),
                message: None
            }]
        );
        // Digits pick directly too.
        let mut m = model();
        m.apply(Event::ControlRequest(permission(
            "q2",
            "AskUserQuestion",
            input,
        )));
        let calls = m.key("1");
        assert!(
            matches!(&calls[..], [Call::PermissionRespond { updated_input: Some(v), .. }]
            if v["answers"]["Do you prefer red or blue?"] == "Red")
        );
    }

    #[test]
    fn assistant_delta_appends_to_its_node_only() {
        let mut m = model();
        m.apply(Event::AssistantDelta {
            node_id: 2,
            text: "Hel".into(),
        });
        m.apply(Event::AssistantDelta {
            node_id: 2,
            text: "lo".into(),
        });
        assert_eq!(m.nodes[1].content.text, "Hello");
        assert_eq!(m.nodes[1].status, NodeStatus::Streaming);
        assert!(
            m.nodes
                .iter()
                .filter(|n| n.id != 2)
                .all(|n| n.content.text.is_empty())
        );
        // Unknown node: ignored, no panic.
        m.apply(Event::AssistantDelta {
            node_id: 99,
            text: "x".into(),
        });
    }

    #[test]
    fn node_created_inserts_in_preorder_and_ignores_other_projects() {
        let mut m = model();
        m.apply(Event::NodeCreated {
            node: node(5, Some(3), Role::Assistant),
        });
        assert_eq!(ids(&m), vec![1, 2, 3, 5, 4]);
        assert_eq!(m.depth, vec![0, 1, 2, 3, 2]);
        let mut other = node(6, None, Role::User);
        other.project_id = 2;
        m.apply(Event::NodeCreated { node: other });
        assert_eq!(m.nodes.len(), 5);
        m.selected = None;
        m.apply(Event::NodeCreated {
            node: node(7, Some(5), Role::User),
        });
        assert_eq!(m.selected, Some(7), "with nothing selected, a new node is");
    }

    #[test]
    fn a_turn_starting_elsewhere_takes_the_selection_unless_typing() {
        let mut m = model();
        m.selected = Some(2);
        let streaming = |id| {
            let mut n = node(id, Some(3), Role::Assistant);
            n.status = NodeStatus::Streaming;
            n
        };
        m.apply(Event::NodeCreated { node: streaming(5) });
        assert_eq!(m.selected, Some(5));
        // Typing: the selection stays.
        m.mode = Mode::Insert;
        m.apply(Event::NodeCreated { node: streaming(6) });
        assert_eq!(m.selected, Some(5));
        // A request card is up (opened while typing): the selection stays on it.
        m.mode = Mode::Modal;
        m.prev_mode = Mode::Insert;
        m.apply(Event::NodeCreated { node: streaming(8) });
        assert_eq!(m.selected, Some(5));
        // A finished node does not move it either.
        m.mode = Mode::Normal;
        m.apply(Event::NodeCreated {
            node: node(7, Some(3), Role::Assistant),
        });
        assert_eq!(m.selected, Some(5));
    }

    #[test]
    fn tool_events_attach_to_the_node() {
        let mut m = model();
        m.apply(Event::ToolUse {
            node_id: 2,
            id: "t1".into(),
            name: "Write".into(),
            input: json!({}),
            started_at: None,
        });
        m.apply(Event::ToolResult {
            node_id: 2,
            tool_use_id: "t1".into(),
            content: "ok".into(),
            is_error: false,
            finished_at: None,
        });
        assert_eq!(m.nodes[1].content.tools[0].result.as_deref(), Some("ok"));
    }

    #[test]
    fn branch_label_names_the_fork_point() {
        let mut m = model();
        press(&mut m, &["g", "g", "j", "j"]); // 3: first child of 2
        assert_eq!(m.branch_label(), "main");
        press(&mut m, &["j"]); // 4: second child of 2
        assert_eq!(m.branch_label(), "fork of #2");
    }

    #[test]
    fn add_project_flow_prefills_cwd_and_opens_it() {
        let mut m = Model::new("/home/me/code");
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([])),
        );
        press(&mut m, &["ctrl-n"]);
        assert_eq!(m.mode, Mode::AddProject);
        assert_eq!(m.path_input.text, "/home/me/code");
        let calls = press(&mut m, &["/", "x", "enter"]);
        assert_eq!(
            calls,
            vec![Call::ProjectAdd {
                path: "/home/me/code/x".into()
            }]
        );
        let next = m.on_response(&calls[0], Ok(json!(project(3, "x"))));
        assert_eq!(m.project, Some(3));
        assert_eq!(next[0], Call::EventsSubscribe { project_id: 3 });
    }

    #[test]
    fn brackets_cycle_the_chats_on_the_canvas() {
        let mut m = model(); // chat 1: 1 -> 2 -> {3, 4}
        m.upsert(node(5, None, Role::User));
        m.upsert(node(6, Some(5), Role::Assistant));
        let mut closed = node(7, None, Role::User);
        closed.content.off_canvas = true;
        m.upsert(closed);
        m.select(Some(3));
        assert!(m.key("]").is_empty());
        assert_eq!(m.selected, Some(6), "the next chat's newest node");
        m.key("]");
        assert_eq!(m.selected, Some(4), "wraps, skipping the closed chat");
        m.key("[");
        assert_eq!(m.selected, Some(6));
        assert_eq!(m.project, Some(1), "workspaces stay put");
    }

    #[test]
    fn input_edits_respect_utf8_boundaries() {
        let mut i = Input::default();
        for k in ["h", "é", "y"] {
            i.edit(k);
        }
        i.edit("left");
        i.edit("backspace");
        assert_eq!(i.text, "hy");
        assert_eq!(i.cursor, 1);
        i.edit("home");
        i.edit("delete");
        assert_eq!(i.text, "y");
    }

    fn rpc(code: &str) -> RpcError {
        RpcError {
            code: code.into(),
            message: "boom".into(),
        }
    }

    fn respond_call(id: &str) -> Call {
        Call::PermissionRespond {
            request_id: id.into(),
            decision: Decision::Allow,
            updated_input: None,
            message: None,
        }
    }

    #[test]
    fn modal_guard_blocks_only_briefly_after_the_front_changes() {
        let mut g = ModalGuard::default();
        g.sync(None, 0);
        assert!(!g.blocks(10));
        g.sync(Some("a"), 1000);
        assert!(g.blocks(1100));
        assert!(!g.blocks(1000 + MODAL_GRACE_MS));
        g.sync(Some("a"), 5000); // same front: clock not restarted
        assert!(!g.blocks(5000));
        g.sync(Some("b"), 6000); // queue advanced
        assert!(g.blocks(6100));
        g.sync(None, 7000);
        assert!(!g.blocks(7001));
    }

    #[test]
    fn retry_and_edit_resend_go_to_the_daemon_as_turn_resend() {
        let mut m = model();
        // Retry: the same message again, no text of ours.
        assert_eq!(
            m.retry(1),
            vec![Call::TurnResend {
                node_id: 1,
                prompt: None
            }]
        );
        // Edit: the box gets the sent text, and the next Enter resends with the edited text.
        let text = m.edit_resend(1).unwrap();
        assert_eq!(
            text,
            m.nodes.iter().find(|n| n.id == 1).unwrap().content.text
        );
        assert_eq!(m.mode, Mode::Insert);
        assert_eq!(
            m.submit("edited"),
            vec![Call::TurnResend {
                node_id: 1,
                prompt: Some("edited".into())
            }]
        );
        assert!(m.resend.is_none() && m.mode == Mode::Normal);
        // Esc drops the edit: the next send is an ordinary one again.
        m.edit_resend(1).unwrap();
        press(&mut m, &["escape"]);
        assert!(m.resend.is_none());
        // Only a sent user message can be edited.
        assert_eq!(m.edit_resend(2), None);
        assert!(m.resend.is_none());
        // A resend that never reached the daemon gives the text back.
        m.on_send_failed(&Call::TurnResend {
            node_id: 1,
            prompt: Some("x".into()),
        });
        assert_eq!(m.prompt.text, "x");
        // Its reply lands like any turn's.
        let started = json!({"user_node": node(5, Some(2), Role::User),
            "assistant_node": node(6, Some(5), Role::Assistant)});
        m.on_response(
            &Call::TurnResend {
                node_id: 3,
                prompt: None,
            },
            Ok(started),
        );
        assert_eq!(m.selected, Some(6));
    }

    #[test]
    fn send_when_disconnected_keeps_the_prompt() {
        let mut m = model();
        press(&mut m, &["enter"]);
        m.on_disconnected("gone");
        let calls = m.submit("x");
        assert!(calls.is_empty());
        assert_eq!(m.prompt.text, "x");
        assert!(m.status.contains("not connected — prompt kept"));
    }

    #[test]
    fn failed_send_restores_prompt_only_into_an_empty_input() {
        let mut m = model();
        let call = Call::TurnSend {
            node_id: 2,
            prompt: "old".into(),
            options: Default::default(),
            attachments: vec![],
        };
        m.on_send_failed(&call);
        assert_eq!(m.prompt.text, "old");
        m.prompt.set("newer");
        m.on_send_failed(&call);
        assert_eq!(m.prompt.text, "newer");
        // A late busy reply doesn't clobber a newer draft either.
        m.on_response(&call, Err(rpc("busy")));
        assert_eq!(m.prompt.text, "newer");
        assert!(m.status_is_error());
    }

    #[test]
    fn disconnect_returns_queued_prompt_and_it_never_auto_sends() {
        let mut m = Model::new("/");
        m.on_connected();
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([project(1, "a")])),
        );
        m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!([])));
        press(&mut m, &["enter"]);
        m.submit("hi");
        assert!(m.prompt.text.is_empty());
        m.on_disconnected("gone");
        assert_eq!(m.prompt.text, "hi");
        m.on_connected();
        let calls = m.key("b");
        let next = m.on_response(&calls[0], Ok(json!(node(1, None, Role::User))));
        assert!(next.is_empty(), "stale prompt must not send: {next:?}");
        assert_eq!(m.prompt.text, "hi");
    }

    #[test]
    fn branch_reply_during_modal_waits_for_the_modal_to_close() {
        let mut m = model();
        let calls = press(&mut m, &["b"]);
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        let mut draft = node(9, Some(4), Role::User);
        draft.status = NodeStatus::Draft;
        m.on_response(&calls[0], Ok(json!(draft)));
        assert_eq!(m.mode, Mode::Modal);
        m.apply(Event::PermissionResolved {
            request_id: "r1".into(),
            allowed: true,
            reason: String::new(),
            outcome: None,
            resolved_at: None,
            tool_use_id: None,
        });
        assert_eq!(m.mode, Mode::Insert);
    }

    #[test]
    fn permissions_from_other_projects_are_queued() {
        let mut m = model();
        let mut req = permission("r1", "Bash", json!({}));
        req.project_id = 7;
        m.apply(Event::ControlRequest(req));
        // Queued for the inbox badge, but it does not take the keys here (SPEC §7.7).
        assert_eq!(m.permissions.len(), 1);
        assert_eq!(m.mode, Mode::Normal);
        assert_eq!(m.front_request(), None);
        assert!(m.key("y").is_empty());
        // Switching to its project puts it in front once its node is loaded (its card drawn);
        // before that no key answers it (review-p4 high 1).
        m.projects.push(project(7, "b"));
        m.open_project(7);
        assert_ne!(m.mode, Mode::Modal);
        assert!(m.key("y").is_empty());
        let mut b = vec![node(1, None, Role::User), node(2, Some(1), Role::Assistant)];
        for n in &mut b {
            n.project_id = 7;
        }
        m.on_response(&Call::NodeList { project_id: 7 }, Ok(json!(b)));
        assert_eq!(m.mode, Mode::Modal);
        assert_eq!(m.key("y").len(), 1);
    }

    /// Verify A 49: one workspace's status does not show in the next one's composer.
    #[test]
    fn switching_workspace_clears_the_status() {
        let mut m = model();
        m.status = "redid delete branch".into();
        m.projects.push(project(7, "b"));
        m.open_project(7);
        assert_eq!(m.status, "");
    }

    #[test]
    fn a_request_selects_its_thread_unless_typing() {
        let mut m = model();
        m.select(Some(4));
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        assert_eq!(m.selected, Some(2), "the owning node is selected");
        assert_eq!(m.mode, Mode::Modal);
        // Esc then resolve: back to normal, not insert.
        let mut m = model();
        press(&mut m, &["enter"]);
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        assert_eq!(m.selected, Some(4));
        m.key("escape");
        m.apply(Event::PermissionResolved {
            request_id: "r1".into(),
            allowed: true,
            reason: String::new(),
            outcome: None,
            resolved_at: None,
            tool_use_id: None,
        });
        assert_eq!(m.mode, Mode::Normal);
    }

    #[test]
    fn fork_heads_are_recorded_persisted_and_loaded() {
        let mut m = model();
        let calls = press(&mut m, &["b"]);
        let mut draft = node(9, Some(4), Role::User);
        draft.status = NodeStatus::Draft;
        let next = m.on_response(&calls[0], Ok(json!(draft)));
        assert!(m.fork_heads.contains(&9));
        assert_eq!(
            next,
            vec![Call::SettingsSet {
                scope: "project:1".into(),
                key: FORK_HEADS_KEY.into(),
                value: json!([9])
            }]
        );
        // A root made for an empty project is not a fork.
        let root = Call::BranchCreate {
            project_id: 1,
            parent_id: None,
        };
        assert!(
            m.on_response(&root, Ok(json!(node(20, None, Role::User))))
                .is_empty()
        );
        assert!(!m.fork_heads.contains(&20));
        assert!(m.status.starts_with("new chat #20"), "{}", m.status);
        // Loading merges the stored set; another project's answer is ignored.
        let get = |p: u32| Call::SettingsGet {
            scope: format!("project:{p}"),
            key: FORK_HEADS_KEY.into(),
        };
        m.on_response(&get(1), Ok(json!([3, 5])));
        m.on_response(&get(2), Ok(json!([77])));
        assert_eq!(m.fork_heads, BTreeSet::from([3, 5, 9]));
        m.on_response(&get(1), Ok(json!(null)));
        assert_eq!(m.fork_heads.len(), 3);
    }

    #[test]
    fn malformed_question_falls_back_to_yes_no_and_decline_works() {
        for input in [json!({}), json!({"questions": []})] {
            let mut m = model();
            m.apply(Event::ControlRequest(permission(
                "q",
                "AskUserQuestion",
                input.clone(),
            )));
            assert!(!is_question(&m.permissions[0]));
            assert!(matches!(
                &m.key("y")[..],
                [Call::PermissionRespond {
                    decision: Decision::Allow,
                    ..
                }]
            ));
        }
        // With real questions, n and Esc decline (even with zero options).
        let input = json!({"questions": [{"question": "q?", "options": []}]});
        for key in ["n", "escape"] {
            let mut m = model();
            m.apply(Event::ControlRequest(permission(
                "q",
                "AskUserQuestion",
                input.clone(),
            )));
            assert!(matches!(
                &m.key(key)[..],
                [Call::PermissionRespond {
                    decision: Decision::Deny,
                    ..
                }]
            ));
        }
    }

    #[test]
    fn permission_respond_reply_removes_the_request() {
        for result in [Ok(json!(null)), Err(rpc("not_found"))] {
            let mut m = model();
            m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
            m.apply(Event::ControlRequest(permission("r2", "Bash", json!({}))));
            m.on_response(&respond_call("r1"), result);
            assert_eq!(m.front_request(), Some("r2"));
            assert_eq!(m.mode, Mode::Modal);
            m.on_response(&respond_call("r2"), Ok(json!(null)));
            assert_eq!(m.mode, Mode::Normal);
        }
        // Other errors keep the modal answerable.
        let mut m = model();
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        m.on_response(&respond_call("r1"), Err(rpc("internal")));
        assert_eq!(m.mode, Mode::Modal);
        assert_eq!(m.permissions.len(), 1);
        assert!(m.status_is_error());
        assert_eq!(m.key("y").len(), 1);
    }

    #[test]
    fn project_add_error_reopens_the_input_with_the_path() {
        let mut m = Model::new("/c");
        m.on_connected();
        m.home = Some("/home/me".into());
        press(&mut m, &["ctrl-n", "ctrl-u", "~", "/", "x", "enter"]);
        let call = Call::ProjectAdd {
            path: "/home/me/x".into(),
        };
        m.on_response(&call, Err(rpc("bad_request")));
        assert_eq!(m.mode, Mode::AddProject);
        assert_eq!(m.path_input.text, "/home/me/x");
    }

    #[test]
    fn tilde_expands_only_at_the_start() {
        assert_eq!(expand_tilde("~", Some("/h")), "/h");
        assert_eq!(expand_tilde("~/a/b", Some("/h")), "/h/a/b");
        assert_eq!(expand_tilde("~bob/a", Some("/h")), "~bob/a");
        assert_eq!(expand_tilde("/a/~", Some("/h")), "/a/~");
        assert_eq!(expand_tilde("~/a", None), "~/a");
    }

    #[test]
    fn b_on_a_draft_or_its_parent_reuses_the_empty_draft() {
        let mut m = model();
        let mut draft = node(9, Some(3), Role::User);
        draft.status = NodeStatus::Draft;
        m.apply(Event::NodeCreated { node: draft });
        // On the draft itself.
        m.select(Some(9));
        assert!(m.key("b").is_empty());
        assert_eq!((m.selected, m.mode), (Some(9), Mode::Insert));
        // On its parent.
        m.key("escape");
        m.select(Some(3));
        assert!(m.key("b").is_empty());
        assert_eq!((m.selected, m.mode), (Some(9), Mode::Insert));
        // Elsewhere still forks.
        m.key("escape");
        m.select(Some(4));
        assert_eq!(m.key("b").len(), 1);
    }

    #[test]
    fn multi_codepoint_text_is_inserted() {
        let mut i = Input::default();
        i.edit("e\u{301}");
        i.edit("👍🏽");
        assert_eq!(i.text, "e\u{301}👍🏽");
        i.edit("tab"); // a key name, not text
        assert_eq!(i.text, "e\u{301}👍🏽");
    }

    #[test]
    fn status_error_flag_and_turn_outcomes() {
        let mut m = model();
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Err(rpc("internal")),
        );
        assert!(m.status_is_error());
        m.status = "ok".into();
        assert!(!m.status_is_error());
        m.apply(Event::Result {
            node_id: 2,
            text: "it broke\nmore".into(),
            cost_usd: None,
            is_error: true,
            session_id: None,
            usage: Value::Null,
            reason: None,
        });
        assert_eq!(m.status, "turn failed: it broke");
        assert!(m.status_is_error());
        // The typed reason decides, not the text: a bare "cancelled" with no reason is an error.
        m.apply(Event::Error {
            node_id: Some(2),
            message: "cancelled".into(),
            reason: None,
        });
        assert_eq!(m.status, "error: cancelled");
        m.apply(Event::Error {
            node_id: Some(2),
            message: "cancelled".into(),
            reason: Some(EndReason::Cancelled),
        });
        assert_eq!(m.status, "turn cancelled");
        assert!(!m.status_is_error());
    }

    #[test]
    fn r_c_tab_switch_the_view_and_keep_the_rest() {
        let mut m = model();
        m.apply(Event::ControlRequest(permission("r9", "Bash", json!({}))));
        m.select(Some(3));
        m.prompt.set("half typed");
        let before = (m.permissions.len(), m.prompt.clone());
        press(&mut m, &["r"]);
        assert_eq!(m.view, View::Reader);
        press(&mut m, &["tab"]);
        assert_eq!(m.view, View::Menu);
        press(&mut m, &["tab"]);
        assert_eq!(m.view, View::Reader, "tab goes back where it came from");
        press(&mut m, &["c"]);
        assert_eq!(m.view, View::Canvas);
        // The modal brought its card on screen (node 2 owns it); nothing else moved.
        assert_eq!(m.selected, Some(2));
        assert_eq!((m.permissions.len(), m.prompt.clone()), before);
        assert_eq!(m.mode, Mode::Modal);
    }

    #[test]
    fn view_keys_are_text_while_typing() {
        let mut m = model();
        press(&mut m, &["i"]);
        assert_eq!(m.mode, Mode::Insert);
        press(&mut m, &["r", "c", "tab"]);
        assert_eq!(m.view, View::Canvas);
        press(&mut m, &["escape", "ctrl-n", "ctrl-u", "r", "c"]);
        assert_eq!(m.mode, Mode::AddProject);
        assert_eq!(m.view, View::Canvas);
        assert_eq!(m.path_input.text, "rc", "typed into the path field");
    }

    #[test]
    fn request_keys_do_nothing_in_the_menu() {
        let mut m = model();
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        assert_eq!(m.mode, Mode::Modal);
        assert!(press(&mut m, &["tab", "y", "a", "n", "d"]).is_empty());
        assert_eq!(m.view, View::Menu);
        assert_eq!(
            press(&mut m, &["tab", "y"]).len(),
            1,
            "back on the canvas, y answers"
        );
    }

    #[test]
    fn request_keys_only_answer_the_card_on_screen() {
        let mut m = model();
        m.select(Some(4));
        press(&mut m, &["i"]);
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        // A click left the composer without a key: the model is in request mode, typed in 4.
        m.mode = Mode::Modal;
        assert!(
            press(&mut m, &["y"]).is_empty(),
            "the card is not on screen"
        );
        assert_eq!(m.selected, Some(2), "it is brought on screen instead");
        assert_eq!(press(&mut m, &["y"]).len(), 1, "now y answers it");
    }

    #[test]
    fn esc_in_request_mode_brings_the_card_on_screen() {
        let mut m = model();
        m.select(Some(4));
        press(&mut m, &["i"]);
        // Arrives while typing on node 4: the selection stays under the cursor.
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        assert_eq!(m.selected, Some(4));
        press(&mut m, &["escape"]);
        assert_eq!(m.selected, Some(2), "the card's thread is selected");
    }

    // ---------- the menu (menu_live) ----------

    use crate::menu_live::MenuScreen;

    /// `model()` with a second project, the menu open and its data loaded.
    fn menu_model() -> Model {
        let mut m = model();
        assert!(press(&mut m, &["tab"]).is_empty());
        assert_eq!(
            m.menu_refresh(),
            vec![
                Call::ProjectList {
                    include_trashed: true
                },
                Call::SettingsGet {
                    scope: "global".into(),
                    key: "permission_timeout_secs".into()
                },
                Call::InboxList { since: 0 },
            ]
        );
        // The list answer asks only for the other project; no re-subscribe.
        let calls = m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([project(1, "a"), project(2, "b")])),
        );
        assert_eq!(
            calls,
            vec![
                Call::NodeList { project_id: 2 },
                Call::SettingsGet {
                    scope: "project:2".into(),
                    key: FORK_HEADS_KEY.into()
                },
            ]
        );
        let mut b = vec![
            node(10, None, Role::User),
            node(11, Some(10), Role::Assistant),
        ];
        for n in &mut b {
            n.project_id = 2;
        }
        m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!(b)));
        m.on_response(
            &Call::SettingsGet {
                scope: "global".into(),
                key: "permission_timeout_secs".into(),
            },
            Ok(json!(90)),
        );
        m
    }

    #[test]
    fn the_menu_sees_every_project_and_the_pending_requests() {
        let mut m = menu_model();
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        let live = m.menu_live(0);
        assert_eq!(live.projects.len(), 2);
        assert_eq!(live.nodes[&1].len(), 4);
        assert_eq!(live.nodes[&2].len(), 2);
        assert_eq!(live.pending.len(), 1);
        assert_eq!(live.timeout_secs, Some(90));
        // Current project nodes stay live: an event shows in the next menu frame.
        m.apply(Event::NodeCreated {
            node: node(5, Some(4), Role::Assistant),
        });
        assert_eq!(m.menu_live(0).nodes[&1].len(), 5);
    }

    #[test]
    fn the_live_app_starts_on_home_with_every_project_loaded_then_opens_one() {
        let mut m = Model::new("/w");
        m.start_in_menu();
        let calls = m.on_connected();
        assert!(calls.contains(&Call::SettingsGet {
            scope: "global".into(),
            key: "permission_timeout_secs".into(),
        }));
        let calls = m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([project(1, "a"), project(2, "b")])),
        );
        // The first project is live underneath; the other is loaded for the menu.
        assert!(calls.contains(&Call::EventsSubscribe { project_id: 1 }));
        assert!(calls.contains(&Call::NodeList { project_id: 1 }));
        assert!(calls.contains(&Call::NodeList { project_id: 2 }));
        assert!(!calls.contains(&Call::EventsSubscribe { project_id: 2 }));
        assert_eq!(m.view, View::Menu);
        // Opening a project from Home leaves the menu for its canvas.
        m.perform(Action::Open {
            project: 2,
            node: None,
            reader: false,
        });
        assert_eq!((m.view, m.project), (View::Canvas, Some(2)));
        // A reconnect on the canvas does not reload the others.
        m.on_disconnected("test");
        m.on_connected();
        let calls = m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([project(1, "a"), project(2, "b")])),
        );
        assert!(!calls.contains(&Call::NodeList { project_id: 1 }));
    }

    #[test]
    fn with_no_projects_the_live_app_starts_on_the_canvas_to_add_one() {
        let mut m = Model::new("/w");
        m.start_in_menu();
        m.on_connected();
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([])),
        );
        assert_eq!(m.view, View::Canvas);
        // The Hub opened from there (logo, rail Inbox, tab) stays open on the empty list: its
        // New button is the mouse way to add the first workspace.
        press(&mut m, &["tab"]);
        m.menu_refresh();
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([])),
        );
        assert_eq!(m.view, View::Menu);
        let home = crate::menu_live::scene(&m.menu_live(0), &m.menu)
            .screen
            .unwrap();
        assert_eq!(home.shell.sidebar.new_label, "New");
        assert!(
            press(&mut m, &["enter", "j", "k"]).is_empty(),
            "nothing to open"
        );
    }

    #[test]
    fn a_notice_shows_in_the_hub_footer_and_on_the_canvas_status() {
        let mut m = menu_model();
        m.notice("no folder picked".into());
        let home = crate::menu_live::scene(&m.menu_live(0), &m.menu)
            .screen
            .unwrap();
        assert_eq!(home.shell.status.extra, "no folder picked");
        assert!(m.status_is_error());
    }

    #[test]
    fn menu_open_on_another_project_switches_and_selects_after_load() {
        let mut m = menu_model();
        let calls = m.perform(Action::Open {
            project: 2,
            node: Some(11),
            reader: true,
        });
        assert_eq!(calls[0], Call::EventsSubscribe { project_id: 2 });
        assert_eq!(calls[1], Call::NodeList { project_id: 2 });
        assert_eq!((m.view, m.project), (View::Reader, Some(2)));
        // The project we left is kept as the menu's snapshot.
        assert_eq!(m.menu_nodes[&1].len(), 4);
        let mut b = vec![
            node(10, None, Role::User),
            node(11, Some(10), Role::Assistant),
            node(12, Some(11), Role::User),
        ];
        for n in &mut b {
            n.project_id = 2;
        }
        m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!(b)));
        assert_eq!(
            m.selected,
            Some(11),
            "the thread asked for, not the newest node"
        );
    }

    #[test]
    fn menu_open_on_this_project_selects_and_shows_the_canvas() {
        let mut m = menu_model();
        assert!(
            m.perform(Action::Open {
                project: 1,
                node: Some(3),
                reader: false
            })
            .is_empty()
        );
        assert_eq!((m.view, m.selected), (View::Canvas, Some(3)));
    }

    #[test]
    fn menu_sends_only_answers_and_the_two_settings() {
        let mut m = menu_model();
        let set = |key: &str, value: Value| Call::SettingsSet {
            scope: "global".into(),
            key: key.into(),
            value,
        };
        for call in [
            set("permission_timeout_secs", json!(95)),
            set("model", json!("haiku")),
        ] {
            assert_eq!(m.perform(Action::Send(call.clone())), vec![call.clone()]);
            m.on_response(&call, Ok(Value::Null));
        }
        assert_eq!(
            (m.timeout_secs, m.model_name.as_deref()),
            (Some(95), Some("haiku"))
        );
        assert!(
            m.perform(Action::Send(set("claude_bin", json!("/x"))))
                .is_empty()
        );
        assert!(
            m.perform(Action::Send(Call::SettingsSet {
                scope: "project:1".into(),
                key: "model".into(),
                value: json!("x"),
            }))
            .is_empty()
        );
        assert!(
            m.perform(Action::Send(Call::TurnCancel { node_id: None }))
                .is_empty()
        );
    }

    #[test]
    fn the_menu_sends_project_and_owner_chat_updates_and_keeps_trashed_apart() {
        use clerse_protocol::{Author, ItemState};
        let mut m = menu_model();
        let up = Call::ProjectUpdate {
            project_id: 1,
            starred: Some(true),
            collection: None,
            state: None,
        };
        assert_eq!(m.perform(Action::Send(up.clone())), vec![up]);
        let chat = |by| Call::ChatUpdate {
            node_id: 1,
            title: None,
            description: None,
            by,
            starred: Some(true),
            collection: None,
            state: None,
        };
        assert_eq!(
            m.perform(Action::Send(chat(Author::Owner))),
            vec![chat(Author::Owner)]
        );
        assert!(m.perform(Action::Send(chat(Author::Agent))).is_empty());
        // The daemon's `project_updated` moves a workspace to the trash list and back.
        let mut p = m.projects[0].clone();
        let id = p.id;
        p.state = ItemState::Trashed;
        m.apply(Event::ProjectUpdated { project: p.clone() });
        assert!(m.projects.iter().all(|x| x.id != id));
        assert_eq!(m.trashed_projects.len(), 1);
        assert_eq!(m.menu_live(0).projects.len(), m.projects.len() + 1);
        p.state = ItemState::Active;
        m.apply(Event::ProjectUpdated { project: p });
        assert!(m.trashed_projects.is_empty() && m.projects.iter().any(|x| x.id == id));
        // A project.list answer with a trashed row keeps it out of `projects`.
        let mut gone = m.projects[0].clone();
        gone.state = ItemState::Trashed;
        m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([gone])),
        );
        assert_eq!((m.projects.len(), m.trashed_projects.len()), (0, 1));
    }

    /// Tour v3: a click on the inbox's Allow is the `y` key: the same held answer, sent by the
    /// same ticker with the same request id and decision.
    #[test]
    fn an_inbox_allow_click_sends_what_y_sends_after_the_same_hold() {
        let run = |by_click: bool| {
            let mut m = menu_model();
            m.apply(Event::ControlRequest(permission(
                "r1",
                "Bash",
                json!({"command": "ls"}),
            )));
            m.menu.screen = MenuScreen::Inbox;
            m.menu.request = Some("r1".into());
            let now = if by_click {
                m.menu_click(crate::menu_live::Click::Key(
                    crate::menu_live::KeyBtn::Allow,
                ))
            } else {
                press(&mut m, &["y"])
            };
            assert!(now.is_empty(), "held, not sent at once");
            let held = m.menu.held.clone();
            let sent: Vec<Vec<Call>> = (0..crate::menu_live::HOLD_TICKS)
                .map(|_| crate::menu_live::due(&mut m.menu, &m.permissions, 0))
                .collect();
            (held, sent)
        };
        let (click, key) = (run(true), run(false));
        assert_eq!(click.0.len(), 1);
        assert_eq!(click, key);
        assert_eq!(
            click.1.concat(),
            vec![Call::PermissionRespond {
                request_id: "r1".into(),
                decision: Decision::Allow,
                updated_input: None,
                message: None,
            }]
        );
    }

    #[test]
    fn inbox_y_in_the_menu_answers_and_tab_goes_back() {
        let mut m = menu_model();
        m.apply(Event::ControlRequest(permission(
            "r1",
            "Bash",
            json!({"command": "ls"}),
        )));
        // y on Home does nothing; in the inbox it answers the cursor request.
        assert!(press(&mut m, &["y"]).is_empty());
        m.menu.screen = MenuScreen::Inbox;
        // Entering the inbox pins the request under the cursor (the palette does this).
        m.menu.request = Some("r1".into());
        // Held for its undo window (menu_live::Held), then sent by the view's ticker.
        assert!(press(&mut m, &["y"]).is_empty());
        let sent: Vec<Call> = (0..crate::menu_live::HOLD_TICKS)
            .flat_map(|_| crate::menu_live::due(&mut m.menu, &m.permissions, 0))
            .collect();
        assert_eq!(
            sent,
            vec![Call::PermissionRespond {
                request_id: "r1".into(),
                decision: Decision::Allow,
                updated_input: None,
                message: None,
            }]
        );
        assert_eq!(m.view, View::Menu);
        // Letters are text while typing a reason, not view keys (on the next request, r2).
        m.apply(Event::ControlRequest(permission("r2", "Bash", json!({}))));
        m.menu.request = Some("r2".into());
        press(&mut m, &["N", "c", "r"]);
        assert_eq!((m.view, m.menu.text.as_str()), (View::Menu, "cr"));
        press(&mut m, &["escape", "tab"]);
        assert_eq!(m.view, View::Canvas);
        // Reopening starts without the half-typed state.
        m.menu.editing = Editing::Filter;
        press(&mut m, &["tab"]);
        assert_eq!((m.view, m.menu.editing), (View::Menu, Editing::None));
    }

    #[test]
    fn a_palette_canvas_command_leaves_the_menu_and_runs() {
        let mut m = menu_model();
        assert!(!m.help);
        press(&mut m, &[":", "k", "e", "y", " ", "h", "enter"]);
        assert_eq!(m.view, View::Canvas);
        assert!(m.help, "? ran on the canvas");
    }

    #[test]
    fn a_reconnect_while_the_menu_is_open_subscribes_again() {
        let mut m = menu_model();
        // The menu's own list was in flight when the socket dropped.
        m.menu_refresh();
        m.on_disconnected("gone");
        let mut calls = m.on_connected();
        calls.extend(m.on_response(
            &Call::ProjectList {
                include_trashed: true,
            },
            Ok(json!([project(1, "a"), project(2, "b")])),
        ));
        assert!(
            calls.contains(&Call::EventsSubscribe { project_id: 1 }),
            "{calls:?}"
        );
        assert_eq!(m.view, View::Menu);
    }

    #[test]
    fn palette_view_commands_are_left_for_the_view() {
        let mut m = menu_model();
        press(&mut m, &[":", "m", "i", "n", "i", "m", "a", "p", "enter"]);
        assert_eq!(m.view, View::Canvas);
        assert_eq!(m.replay, ["m"]);
    }

    #[test]
    fn a_menu_open_brings_the_new_projects_card_on_screen() {
        let mut m = menu_model();
        let mut req = permission("r2", "Bash", json!({}));
        req.project_id = 2;
        req.node_id = 11;
        m.apply(Event::ControlRequest(req));
        m.perform(Action::Open {
            project: 2,
            node: Some(10),
            reader: false,
        });
        // Its node is not loaded yet: no card, so no request mode (review-p4 high 1).
        assert_ne!(m.mode, Mode::Modal);
        let mut b = vec![
            node(10, None, Role::User),
            node(11, Some(10), Role::Assistant),
        ];
        for n in &mut b {
            n.project_id = 2;
        }
        m.on_response(&Call::NodeList { project_id: 2 }, Ok(json!(b)));
        assert_eq!(m.mode, Mode::Modal);
        assert_eq!(
            m.selected,
            Some(11),
            "the card's node, so y answers what is shown"
        );
    }

    #[test]
    fn sends_carry_the_composers_choices_and_forks_inherit_per_field() {
        use clerse_protocol::{Effort, PermissionMode, TurnOptions};
        let mut m = model();
        m.select(Some(2));
        m.turn_options = TurnOptions {
            model: Some("opus".into()),
            effort: Some(Effort::High),
            permission_mode: Some(PermissionMode::Plan),
        };
        let want = m.turn_options.clone();
        match m.submit("hi").as_slice() {
            [Call::TurnSend { options, .. }] => assert_eq!(options, &want),
            other => panic!("{other:?}"),
        }
        match m.submit_to(2, "held").as_slice() {
            [Call::TurnSend { options, .. }] => assert_eq!(options, &want),
            other => panic!("{other:?}"),
        }
        // Nearest user node wins per field: root 1 asked for opus + high, its grandchild 4 for
        // haiku + plan.
        let mut m = model();
        for n in &mut m.nodes {
            if n.id == 1 {
                n.content.model = Some("opus".into());
                n.content.effort = Some(Effort::High);
            }
            if n.id == 4 {
                n.content.model = Some("haiku".into());
                n.content.permission_mode = Some(PermissionMode::Plan);
            }
        }
        let got = m.inherited_options(4);
        assert_eq!(got.model.as_deref(), Some("haiku"));
        assert_eq!(got.effort, Some(Effort::High));
        assert_eq!(got.permission_mode, Some(PermissionMode::Plan));
        assert_eq!(m.inherited_options(3).model.as_deref(), Some("opus"));
        assert_eq!(m.inherited_options(999), TurnOptions::default());
    }

    #[test]
    fn a_refused_edit_stays_an_edit() {
        // Review-3 #2: `busy` (or a dropped socket) must not turn the edit into a continuation.
        let mut m = model();
        m.edit_resend(1).unwrap();
        let calls = m.submit("edited");
        let [call @ Call::TurnResend { .. }] = calls.as_slice() else {
            panic!("{calls:?}")
        };
        m.on_response(
            call,
            Err(RpcError {
                code: "busy".into(),
                message: "a turn is already running".into(),
            }),
        );
        assert_eq!(m.prompt.text, "edited", "the text is back");
        assert_eq!(
            (m.resend, m.mode),
            (Some(1), Mode::Insert),
            "and so is the edit"
        );
        assert_eq!(
            m.submit("edited"),
            vec![Call::TurnResend {
                node_id: 1,
                prompt: Some("edited".into())
            }]
        );
    }

    #[test]
    fn an_armed_edit_does_not_follow_a_click_to_another_thread() {
        // Review-3 #4: node 4 is on another branch than the edited message 3's chain? Use the
        // fixture tree: 1 -> 2 -> {3, 4}. Editing 3, then selecting 4 (a sibling) drops the edit;
        // selecting its own reply chain keeps it.
        let mut m = model();
        m.edit_resend(3).unwrap();
        m.select(Some(2)); // an ancestor: same thread
        assert_eq!(m.resend, Some(3));
        m.select(Some(4)); // a sibling branch: another thread
        assert_eq!(m.resend, None);
        // The text box stays (the user may still send it as an ordinary message there).
        assert_eq!(m.mode, Mode::Insert);
    }

    // ---------- run 7 plumbing (G0) ----------

    fn view(id: ViewId) -> clerse_protocol::View {
        clerse_protocol::View {
            id,
            project_id: 1,
            node_id: Some(2),
            linked_id: None,
            state: clerse_protocol::ViewState::Open,
            tabs: vec![],
            created_at: 0,
            updated_at: 0,
        }
    }

    fn task(id: &str, status: clerse_protocol::TaskStatus) -> PlanTask {
        PlanTask {
            id: id.into(),
            subject: format!("step {id}"),
            description: String::new(),
            active_form: None,
            status,
        }
    }

    #[test]
    fn views_and_the_canvas_layout_load_and_follow_events() {
        let mut m = model();
        assert_eq!(m.layout, None, "not loaded yet");
        m.on_response(&Call::ViewList { project_id: 1 }, Ok(json!([view(5)])));
        let layout = CanvasLayout {
            camera: Some(clerse_protocol::Camera {
                x: 1.,
                y: 2.,
                zoom: 1.,
            }),
            windows: vec![],
        };
        m.on_response(&Call::CanvasGet { project_id: 1 }, Ok(json!(layout)));
        assert_eq!(m.layout, Some(layout));
        m.apply(Event::ViewUpdated { view: view(7) });
        let mut v5 = view(5);
        v5.state = clerse_protocol::ViewState::Minimised;
        m.apply(Event::ViewUpdated { view: v5.clone() });
        assert_eq!(m.views, vec![v5, view(7)]);
        m.apply(Event::ViewDeleted { view_id: 5 });
        assert_eq!(m.views, vec![view(7)]);
        // Another project's View is not ours.
        let mut other = view(9);
        other.project_id = 2;
        m.apply(Event::ViewUpdated { view: other });
        assert_eq!(m.views.len(), 1);
    }

    #[test]
    fn node_deleted_drops_the_subtree_and_selection_moves_to_its_parent() {
        let mut m = model(); // 1 -> 2 -> {3, 4}
        m.select(Some(3));
        m.plans.insert(3, vec![]);
        m.apply(Event::NodeDeleted { node_id: 2 });
        assert_eq!(ids(&m), vec![1]);
        assert_eq!(m.selected, Some(1));
        assert!(m.plans.is_empty());
        // node.restore's answer brings them back (node_created events do the same).
        m.on_response(
            &Call::NodeRestore { node_id: 2 },
            Ok(json!([
                node(2, Some(1), Role::Assistant),
                node(3, Some(2), Role::User)
            ])),
        );
        assert_eq!(ids(&m), vec![1, 2, 3]);
    }

    #[test]
    fn plans_load_per_task_tip_and_follow_plan_updated() {
        use clerse_protocol::TaskStatus::*;
        let mut m = model(); // 1 -> 2 -> {3, 4}
        let mut nodes = m.nodes.clone();
        nodes.iter_mut().find(|n| n.id == 2).unwrap().content.tools = vec![ToolCall {
            name: "TaskCreate".into(),
            ..Default::default()
        }];
        nodes.push(node(5, None, Role::User)); // a chat with no Task tool: no plan.get
        let calls = m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        assert_eq!(
            calls,
            vec![Call::PlanGet { node_id: 3 }, Call::PlanGet { node_id: 4 }]
        );
        m.on_response(
            &Call::PlanGet { node_id: 3 },
            Ok(json!([task("1", InProgress)])),
        );
        m.on_response(&Call::PlanGet { node_id: 4 }, Ok(json!([])));
        assert_eq!(m.plan_at(3).unwrap()[0].status, InProgress);
        assert_eq!(m.plan_at(4), None, "an empty answer stores nothing");
        m.apply(Event::PlanUpdated {
            node_id: 2,
            tasks: vec![task("1", Completed)],
        });
        assert_eq!(
            m.plan_at(4).unwrap()[0].status,
            Completed,
            "nearest ancestor"
        );
        assert_eq!(m.plan_at(3).unwrap()[0].status, InProgress, "its own copy");
    }

    #[test]
    fn deletes_and_close_are_undone_and_redone_with_their_calls() {
        let mut m = model();
        assert_eq!(m.delete_branch(3), vec![Call::NodeDelete { node_id: 3 }]);
        assert_eq!(m.delete_aside(8), vec![Call::AsideDelete { aside_id: 8 }]);
        assert_eq!(
            m.close_chat(1),
            vec![Call::ChatCanvas {
                node_id: 1,
                off_canvas: true
            }]
        );
        assert_eq!(
            m.undo(),
            vec![Call::ChatCanvas {
                node_id: 1,
                off_canvas: false
            }]
        );
        assert_eq!(m.status, "undid close chat");
        assert_eq!(m.undo(), vec![Call::AsideRestore { aside_id: 8 }]);
        assert_eq!(m.redo(), vec![Call::AsideDelete { aside_id: 8 }]);
        // A refused delete is forgotten: the next undo skips it.
        m.on_response(&Call::AsideDelete { aside_id: 8 }, Err(rpc("not_found")));
        assert_eq!(m.undo(), vec![Call::NodeRestore { node_id: 3 }]);
        assert_eq!(m.undo(), vec![]);
        assert_eq!(m.status, "nothing to undo");
        // The Hub has its own stack.
        m.view = View::Menu;
        assert_eq!(m.redo(), vec![]);
        // Offline nothing is recorded.
        m.view = View::Canvas;
        m.on_disconnected("test");
        assert_eq!(m.delete_view(4), vec![]);
    }

    #[test]
    fn a_labelled_layout_save_is_undoable_and_shows_at_once() {
        let mut m = model();
        let at = |x: f64| CanvasLayout {
            camera: None,
            windows: vec![clerse_protocol::WindowPlacement {
                kind: clerse_protocol::WindowKind::Chat,
                id: 1,
                x,
                y: 0.,
                w: 100.,
                h: 100.,
            }],
        };
        m.on_response(&Call::CanvasGet { project_id: 1 }, Ok(json!(at(0.))));
        let calls = m.set_layout(at(50.), Some("move chat"));
        assert_eq!(
            calls,
            vec![Call::CanvasSet {
                project_id: 1,
                layout: at(50.)
            }]
        );
        assert_eq!(m.layout, Some(at(50.)));
        m.set_layout(at(60.), None); // a plain save is not an undo step
        m.undo();
        assert_eq!(m.layout, Some(at(0.)), "the layout before the move");
        m.redo();
        assert_eq!(m.layout, Some(at(50.)));
    }

    #[test]
    fn the_hub_loads_the_inbox_and_resolved_requests_join_decided() {
        let mut m = model();
        assert!(m.menu_refresh().contains(&Call::InboxList { since: 0 }));
        let req = permission("r1", "Bash", json!({"command": "ls"}));
        m.on_response(
            &Call::InboxList { since: 0 },
            Ok(json!({"pending": [req], "decided": []})),
        );
        assert_eq!(m.permissions.len(), 1);
        m.apply(Event::PermissionResolved {
            request_id: "r1".into(),
            allowed: true,
            reason: "allowed".into(),
            tool_use_id: None,
            outcome: Some(PermissionOutcome::Allowed),
            resolved_at: Some(9),
        });
        assert!(m.permissions.is_empty());
        assert_eq!(m.decided.len(), 1);
        assert_eq!(m.decided[0].request.request_id, "r1");
        assert_eq!(m.decided[0].resolved_at, 9);

        // review-p4: our own answer arrives before the broadcast event (the daemon writes the RPC
        // answer first); the decision must still join "Decided today".
        let mut m = model();
        m.apply(Event::ControlRequest(permission("r2", "Bash", json!({}))));
        let calls = m.key("y");
        m.on_response(&calls[0], Ok(json!({})));
        m.apply(Event::PermissionResolved {
            request_id: "r2".into(),
            allowed: true,
            reason: "allowed".into(),
            tool_use_id: None,
            outcome: Some(PermissionOutcome::Allowed),
            resolved_at: Some(10),
        });
        assert!(m.permissions.is_empty());
        assert_eq!(m.decided.len(), 1, "decided after our own answer");
        assert_eq!(m.mode, Mode::Normal);
    }

    /// review-p4: btw -> branch at the chat's newest reply makes the reply's only child; it must
    /// still draw as a branch window (a fork head), and the chat's next turn as the main line.
    #[test]
    fn a_btw_branch_is_a_window_head_even_as_an_only_child() {
        let mut m = model();
        m.upsert(node(5, Some(4), Role::Assistant));
        m.upsert(node(6, Some(5), Role::User)); // the btw's branch: 5's only child
        m.upsert(node(7, Some(6), Role::Assistant));
        let mut a = aside(9, Some(5), NodeStatus::Done);
        a.branch_node_id = Some(6);
        m.asides = vec![a];
        assert!(m.window_heads().contains(&6));
        let heads: Vec<_> = crate::derive::threads(&m.nodes, &m.window_heads())
            .iter()
            .map(|t| t.head)
            .collect();
        assert!(heads.contains(&6), "{heads:?}");
        // The next prompt from reply 5 is the main line, not a branch.
        m.upsert(node(8, Some(5), Role::User));
        let threads = crate::derive::threads(&m.nodes, &m.window_heads());
        let has = |t: &crate::derive::Thread, id| t.nodes.iter().any(|&i| m.nodes[i].id == id);
        let main = threads.iter().find(|t| has(t, 5)).unwrap();
        assert!(has(main, 8) && !has(main, 6));
    }

    #[test]
    fn a_btw_turns_into_a_branch_once_then_jumps_to_it() {
        let mut m = model();
        m.asides = vec![aside(7, Some(2), NodeStatus::Done)];
        assert_eq!(m.aside_branch(7), vec![Call::AsideBranch { aside_id: 7 }]);
        let mut a = aside(7, Some(2), NodeStatus::Done);
        a.branch_node_id = Some(4);
        m.on_response(&Call::AsideBranch { aside_id: 7 }, Ok(json!(a)));
        assert_eq!(m.selected, Some(4));
        m.select(Some(1));
        assert_eq!(m.aside_branch(7), vec![], "no second branch");
        assert_eq!(m.selected, Some(4));
        // A restored btw comes back into the list.
        m.asides.clear();
        m.on_response(&Call::AsideRestore { aside_id: 7 }, Ok(json!(a)));
        assert_eq!(m.asides.len(), 1);
    }

    #[test]
    fn closed_chats_leave_the_canvas_list() {
        let mut m = model();
        m.upsert(node(5, None, Role::User));
        assert_eq!(m.chat_roots().len(), 2);
        let mut root = node(1, None, Role::User);
        root.content.off_canvas = true;
        m.on_response(
            &Call::ChatCanvas {
                node_id: 1,
                off_canvas: true,
            },
            Ok(json!(root)),
        );
        let roots: Vec<_> = m.chat_roots().iter().map(|n| n.id).collect();
        assert_eq!(roots, vec![5]);
        assert!(m.is_off_canvas(4) && !m.is_off_canvas(5));
    }

    #[test]
    fn opening_a_trashed_chat_from_the_hub_restores_and_reopens_it() {
        use clerse_protocol::{Author, ItemState};
        let mut m = model();
        let mut root = node(1, None, Role::User);
        root.content.off_canvas = true;
        root.content.state = ItemState::Trashed;
        m.upsert(root);
        let calls = m.perform(Action::Open {
            project: 1,
            node: Some(2),
            reader: false,
        });
        assert_eq!(
            calls,
            vec![
                Call::ChatUpdate {
                    node_id: 1,
                    title: None,
                    description: None,
                    by: Author::Owner,
                    starred: None,
                    collection: None,
                    state: Some(ItemState::Active),
                },
                Call::ChatCanvas {
                    node_id: 1,
                    off_canvas: false,
                },
            ]
        );
        // A trashed workspace comes out of the trash too.
        let mut p = m.projects[0].clone();
        p.state = ItemState::Trashed;
        m.apply(Event::ProjectUpdated { project: p });
        let calls = m.perform(Action::Open {
            project: 1,
            node: None,
            reader: false,
        });
        assert!(calls.contains(&Call::ProjectUpdate {
            project_id: 1,
            starred: None,
            collection: None,
            state: Some(ItemState::Active),
        }));
    }

    /// The chat with root 1 answered as closed (`chat.canvas {off_canvas: true}`).
    fn close_chat_1(m: &mut Model) {
        let mut root = node(1, None, Role::User);
        root.content.off_canvas = true;
        m.on_response(
            &Call::ChatCanvas {
                node_id: 1,
                off_canvas: true,
            },
            Ok(json!(root)),
        );
    }

    #[test]
    fn a_prompt_never_goes_into_a_closed_chat() {
        let mut m = model();
        m.select(Some(2));
        close_chat_1(&mut m);
        // The canvas shows the empty "New chat" window: the prompt makes a new chat.
        assert_eq!(
            m.submit("hi"),
            vec![Call::BranchCreate {
                project_id: 1,
                parent_id: None
            }]
        );
        m.select(Some(2));
        assert_eq!(
            press(&mut m, &["b"]),
            vec![Call::BranchCreate {
                project_id: 1,
                parent_id: None
            }],
            "b does not branch inside the closed chat"
        );
    }

    /// Hard rule (review-p4 high 1): a request can only be answered by a key while its card is
    /// drawn. One from a closed chat (or for a node not loaded) waits in the Hub inbox; no
    /// canvas key may answer it, `a` (Views panel) and `y` least of all.
    #[test]
    fn a_request_from_a_closed_chat_is_never_answered_by_canvas_keys() {
        let keys = ["y", "a", "n", "d", "enter", "escape", "1", "j", "y"];
        let answers = |calls: &[Call]| {
            calls
                .iter()
                .any(|c| matches!(c, Call::PermissionRespond { .. }))
        };
        let mut m = model();
        close_chat_1(&mut m);
        m.apply(Event::ControlRequest(permission("r1", "Write", json!({}))));
        assert_eq!(m.permissions.len(), 1, "kept for the inbox");
        assert_eq!(m.front_request(), None, "no card on the canvas");
        assert_ne!(m.mode, Mode::Modal);
        for k in keys {
            assert!(!answers(&m.key(k)), "{k} answered an unseen request");
        }
        // Reopening the chat draws its card: now the keys answer it.
        let root = node(1, None, Role::User);
        m.on_response(
            &Call::ChatCanvas {
                node_id: 1,
                off_canvas: false,
            },
            Ok(json!(root)),
        );
        assert_eq!(m.front_request(), Some("r1"));
        assert_eq!(m.mode, Mode::Modal);
        assert_eq!(m.selected, Some(2), "its thread is brought on screen");
        let calls = m.key("y");
        assert!(answers(&calls), "{calls:?}");

        // A request for a node this client has not loaded: no card, no answer either.
        let mut m = model();
        let mut r = permission("r2", "Write", json!({}));
        r.node_id = 99;
        m.apply(Event::ControlRequest(r));
        assert_eq!(m.front_request(), None);
        for k in keys {
            assert!(!answers(&m.key(k)), "{k} answered a request with no card");
        }
    }

    /// review-p4 lows: `E` and ctrl-c act on the live selection only (a closed chat's
    /// description or turn is not changed from the "New chat" window).
    #[test]
    fn e_and_ctrl_c_ignore_a_selection_left_in_a_closed_chat() {
        let mut m = model();
        m.select(Some(2));
        close_chat_1(&mut m);
        m.key("E");
        assert!(m.desc_armed.is_none() && m.mode == Mode::Normal);
        assert!(m.key("ctrl-c").is_empty());
    }

    /// review-p4 low: Esc on a request card that came up over an armed edit disarms it, so a
    /// later prompt is not saved as the description.
    #[test]
    fn escape_on_a_request_card_disarms_an_armed_description() {
        let mut m = model();
        m.select(Some(2));
        m.key("E");
        assert!(m.desc_armed.is_some());
        m.apply(Event::ControlRequest(permission("r1", "Bash", json!({}))));
        assert_eq!(m.mode, Mode::Modal);
        m.key("escape");
        assert!(m.desc_armed.is_none() && m.resend.is_none());
    }

    /// review-p4 low: an answer for another workspace (switched during the round trip) is not
    /// put into this one.
    #[test]
    fn answers_for_another_workspace_are_not_upserted() {
        let mut m = model();
        let mut n = node(9, Some(2), Role::User);
        n.project_id = 7;
        let made = Call::BranchCreate {
            project_id: 7,
            parent_id: Some(2),
        };
        m.on_response(&made, Ok(json!(n)));
        assert!(m.index_of(9).is_none());
        assert_eq!(m.selected, Some(4));
        let mut a = node(11, Some(10), Role::Assistant);
        a.project_id = 7;
        let mut u = node(10, Some(2), Role::User);
        u.project_id = 7;
        let send = Call::TurnSend {
            node_id: 2,
            prompt: "x".into(),
            options: Default::default(),
            attachments: vec![],
        };
        m.on_response(&send, Ok(json!({"user_node": u, "assistant_node": a})));
        assert!(m.index_of(10).is_none() && m.index_of(11).is_none());
    }

    #[test]
    fn j_k_and_g_skip_closed_chats() {
        let mut m = model();
        m.upsert(node(5, None, Role::User));
        m.upsert(node(6, Some(5), Role::Assistant));
        close_chat_1(&mut m);
        m.select(Some(6));
        for keys in [&["G"][..], &["k"], &["k", "k", "k"], &["g", "g"], &["j"]] {
            press(&mut m, keys);
            assert!(
                !m.is_off_canvas(m.selected.unwrap()),
                "{keys:?} -> {:?}",
                m.selected
            );
        }
    }

    #[test]
    fn opening_a_closed_chat_from_the_hub_puts_it_back_on_the_canvas() {
        let mut m = model();
        close_chat_1(&mut m);
        m.view = View::Menu;
        let calls = m.perform(Action::Open {
            project: 1,
            node: Some(2),
            reader: false,
        });
        assert_eq!(
            calls,
            vec![Call::ChatCanvas {
                node_id: 1,
                off_canvas: false
            }]
        );
        assert_eq!(m.selected, Some(2));
        // Opened in another workspace: the call goes out once its nodes are loaded.
        let mut m = model();
        m.select_after_load = Some(2);
        let mut root = node(1, None, Role::User);
        root.content.off_canvas = true;
        let nodes = vec![root, node(2, Some(1), Role::Assistant)];
        let calls = m.on_response(&Call::NodeList { project_id: 1 }, Ok(json!(nodes)));
        assert!(calls.contains(&Call::ChatCanvas {
            node_id: 1,
            off_canvas: false
        }));
    }

    #[test]
    fn a_deleted_btw_branch_is_made_again_not_jumped_to() {
        let mut m = model();
        let mut a = aside(7, Some(2), NodeStatus::Done);
        a.branch_node_id = Some(99); // deleted: not in the loaded nodes
        m.asides = vec![a];
        assert_eq!(m.aside_branch(7), vec![Call::AsideBranch { aside_id: 7 }]);
    }

    #[test]
    fn u_and_ctrl_r_undo_and_redo_and_a_toggles_the_collection() {
        let mut m = model();
        m.delete_branch(3);
        assert_eq!(
            press(&mut m, &["u"]),
            vec![Call::NodeRestore { node_id: 3 }]
        );
        assert_eq!(
            press(&mut m, &["ctrl-r"]),
            vec![Call::NodeDelete { node_id: 3 }]
        );
        press(&mut m, &["a"]);
        assert!(m.collection_open);
        press(&mut m, &["a"]);
        assert!(!m.collection_open);
        // The old keys do nothing now.
        for k in ["f", "D", "B"] {
            assert!(m.key(k).is_empty(), "{k}");
        }
        assert!(!m.btw_armed && m.mode == Mode::Normal);
    }
}
