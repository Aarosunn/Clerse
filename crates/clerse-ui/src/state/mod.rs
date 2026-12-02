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
mod tests;
