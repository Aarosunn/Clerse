//! Keys: dispatch, view switches, the menu, prefs, and the modal / question / add-project keys.

use super::*;
use clerse_protocol::{Agent, AgentStatus};
use lost::Of;
use std::path::Path;

/// Those of `answers`, the ones so far to the questions of `req`, that are the user's own words.
fn own_words_in(answers: &Map<String, Value>, req: &PermissionRequest) -> Vec<String> {
    let own = |q: Question| own_words_to(&q, answers.get(&q.question)?);
    questions(req).into_iter().filter_map(own).collect()
}

/// Said when a key only went to the chat whose card it could answer.
pub(super) const NOT_THAT_CHAT: &str =
    "nothing answered: that chat waits for nothing, this one waits longest";

impl Model {
    /// Handle one key press; returns the calls to send to the daemon.
    pub fn key(&mut self, key: &str) -> Vec<Call> {
        // The keys sheet is modal: `?` and Esc close it, every other key is spent on it.
        if self.help {
            if matches!(key, "?" | "escape") {
                self.help = false;
            }
            return vec![];
        }
        // The menu owns every key while it shows; request keys act only through the inbox's own
        // actions.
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

    /// `c` Canvas, `tab` menu and back. Never while typing; a request card
    /// on screen (Modal) does not block them, none of them is a request key.
    pub(super) fn switch_view(&mut self, key: &str) -> bool {
        if !matches!(self.mode, Mode::Normal | Mode::Modal) {
            return false;
        }
        let to = match (key, self.view) {
            ("tab", View::Menu) => self.view_before_menu,
            ("tab", v) => {
                self.view_before_menu = v;
                // A fresh menu: no half-typed filter, reason or name, no sheet from last time.
                self.menu.opened();
                View::Menu
            }
            ("c", _) => View::Canvas,
            _ => return false,
        };
        self.pending_g = false;
        self.view = to;
        // While a card has the keys it must be the one on screen: show its thread.
        self.show_front();
        true
    }

    /// Current UTC offset in minutes of `self.tz` (for `usage.cost` local-day bucketing).
    pub(super) fn tz_offset_min(&self) -> i32 {
        let off = self.tz.0.to_offset(jiff::Timestamp::now());
        (off.seconds() / 60).clamp(-840, 840)
    }

    /// Calls that refresh the menu's data; the view sends them when the menu opens. The
    /// `project.list` answer asks for the other projects' nodes (see `on_response`).
    pub fn menu_refresh(&mut self) -> Vec<Call> {
        self.menu_list_pending = true;
        if self.system_tz {
            self.tz = crate::hub::live::when::Tz::system();
        }
        // Turns ran on the canvas since; the other projects' nodes come with their answers.
        if let Some(p) = self.project {
            self.read_agents(p);
        }
        vec![
            Call::ProjectList {},
            Call::CollectionList {},
            Call::SettingsGet {
                scope: "global".into(),
                key: MENU_SETTINGS[0].into(),
            },
            Call::InboxList { since: 0 },
            Call::AllowRuleList {},
            Call::FolderList {},
            Call::ShellRunning {},
            Call::SettingsGet {
                scope: "global".into(),
                key: ON_TIMEOUT.into(),
            },
            Call::SettingsGet {
                scope: "global".into(),
                key: QUESTIONS_WAIT.into(),
            },
            Call::UsageLimits {},
            Call::UsageCost {
                days: 30,
                tz_offset_min: self.tz_offset_min(),
            },
        ]
    }

    /// Read which agents `project`'s replies came from, for its row in the menu.
    pub(super) fn read_agents(&mut self, project: ProjectId) {
        let nodes = if self.project == Some(project) {
            &self.nodes[..]
        } else {
            self.menu_nodes.get(&project).map_or(&[][..], Vec::as_slice)
        };
        let agents = menu_live::agents_of(nodes, &self.accounts);
        self.menu_agents.insert(project, agents);
    }

    /// The accounts are `accounts` now: every project's agents are read again.
    pub(super) fn set_accounts(&mut self, accounts: Vec<Account>) {
        self.accounts = accounts;
        self.heard_of(|of| matches!(of, Of::Account(_)));
        let known: Vec<ProjectId> = (self.menu_nodes.keys().copied())
            .chain(self.project)
            .collect();
        for p in known {
            self.read_agents(p);
        }
    }

    /// What the menu shows, as `hub::live` takes it.
    // ponytail: copies every loaded node per call (one per menu key, one per menu frame while it
    // shows): O(all nodes) each time, fine for thousands of nodes. Ceiling: workspaces with tens
    // of thousands of nodes. Upgrade: make `hub::live::Live` borrow (`Live<'a>` over slices).
    pub fn menu_live(&self, now_ms: i64) -> menu_live::Live {
        let mut nodes = self.menu_nodes.clone();
        if let Some(p) = self.project {
            nodes.insert(p, self.nodes.clone());
        }
        menu_live::Live {
            projects: self.projects.clone(),
            collections: self.collections.clone(),
            nodes,
            pending: self.permissions.clone(),
            timeout_secs: self.timeout_secs,
            model: self.model_name.clone(),
            connected: !self.is_away(),
            unreachable: self.unreachable.clone(),
            now_ms,
            home: self.home.clone(),
            canvas: self.project,
            tz: self.tz.clone(),
            activity: self.activity.clone(),
            socket: self.daemon_paths.0.clone(),
            data_dir: self.daemon_paths.1.clone(),
            allow_rules: self.allow_rules.clone(),
            folders: self.folders.clone(),
            questions_wait: self.questions_wait,
            on_timeout: self.on_timeout.clone(),
            accounts: self.accounts.clone(),
            usage: self.usage.clone(),
            agents: self.menu_agents.clone(),
            cost_report: self.cost_report.clone(),
            shells: self.running_shells.clone(),
        }
    }

    /// The accounts' limits are on screen: Settings > Usage.
    pub fn shows_usage(&self) -> bool {
        self.view == View::Menu
            && self.menu.layer == menu_live::Layer::Settings
            && self.menu.sheet.section == crate::hub::model::Section::Usage
    }

    /// Whether the view's 1 s tick redraws at `now_ms`, the last redraw it asked for having been
    /// at `drawn_ms`: every second while something counts (a running turn, a running subagent or a request's
    /// countdown on the canvas, a status pill on the Hub's list), and on the Hub when the minute
    /// turns (its "n min ago" texts and day groups read the clock).
    pub fn ticks(&self, now_ms: i64, drawn_ms: i64) -> bool {
        let streaming = |ns: &[Node]| ns.iter().any(|n| n.status == NodeStatus::Streaming);
        // Another canvas runs as its last `project_activity` says, else as its snapshot.
        let hub_pill = self.activity.values().any(Option::is_some)
            || (self.menu_nodes.iter())
                .any(|(p, ns)| !self.activity.contains_key(p) && streaming(ns));
        let hub = self.view == View::Menu;
        streaming(&self.nodes)
            || (self.permissions.iter()).any(|p| p.deadline_ms.is_some())
            || self.agents.any_running()
            || !hub && now_ms.div_euclid(15_000) != drawn_ms.div_euclid(15_000)
            || hub && hub_pill
            || hub && now_ms.div_euclid(60_000) != drawn_ms.div_euclid(60_000)
    }

    pub(super) fn menu_key(&mut self, key: &str) -> Vec<Call> {
        let live = self.menu_live(0);
        let calls = match menu_live::key(&mut self.menu, &live, key) {
            Some(a) => self.perform(a),
            None => vec![],
        };
        menu_live::look_for_folder(&mut self.menu, Path::is_dir);
        self.save_prefs();
        self.close_alone_sheet();
        calls
    }

    /// ctrl-v on the Hub. False: no field has the keys.
    pub fn menu_paste(&mut self, text: &str) -> bool {
        let taken = menu_live::paste_text(&mut self.menu, text);
        menu_live::look_for_folder(&mut self.menu, Path::is_dir);
        taken
    }

    /// A sheet that was opened alone over the canvas ([`menu_live::MenuState::alone`]) took its
    /// last key or click: it is shut, so the Hub goes too, back to where it was opened from.
    fn close_alone_sheet(&mut self) {
        if self.view == View::Menu && self.menu.alone && self.menu.layer == menu_live::Layer::None {
            self.leave_menu(self.view_before_menu);
        }
    }

    /// The real app's start: restore the UI prefs from `path` (missing or broken = defaults) and
    /// write them back there when the menu changes one.
    pub fn load_prefs(&mut self, path: std::path::PathBuf) {
        let p = crate::app::prefs::UiPrefs::load(&path);
        self.menu.sidebar_collapsed = p.sidebar_collapsed;
        self.prefs = Some((path, p));
    }

    pub(super) fn save_prefs(&mut self) {
        let now = crate::app::prefs::UiPrefs {
            sidebar_collapsed: self.menu.sidebar_collapsed,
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
        self.close_alone_sheet();
        calls
    }

    /// The folder picker chose `path` (the Hub's New, or `ctrl-o`): `project.add` it. From the
    /// Hub a new canvas is filed in the viewed collection and the answer is the Hub's
    /// ([`menu_live::added`]); elsewhere the answer opens the workspace as before.
    pub fn add_folder(&mut self, path: String) -> Vec<Call> {
        if self.view == View::Menu {
            let live = self.menu_live(0);
            return vec![menu_live::begin_add(&mut self.menu, &live, path)];
        }
        vec![Call::ProjectAdd {
            path,
            collection_id: None,
        }]
    }

    /// `ctrl-o` may open the folder picker: in Normal mode, and on the Hub only while nothing is
    /// open over its list ([`menu_live::can_add`]).
    pub fn can_pick_folder(&self) -> bool {
        self.mode == Mode::Normal && (self.view != View::Menu || menu_live::can_add(&self.menu))
    }

    /// The Hub's timer for the existing canvas a New found ran out (`OPEN_DELAY_MS`): open it,
    /// closing the Hub, if the Hub still shows and nothing replaced it.
    pub fn menu_open_due(&mut self, serial: u64) -> Vec<Call> {
        if self.view != View::Menu {
            return vec![];
        }
        match menu_live::open_due(&mut self.menu, serial) {
            Some(a) => self.perform(a),
            None => vec![],
        }
    }

    /// Carry out a menu `Action`; returns the calls to send.
    pub fn perform(&mut self, action: Action) -> Vec<Call> {
        match action {
            Action::Close => {
                self.leave_menu(self.view_before_menu);
                vec![]
            }
            Action::AddByPath => {
                self.leave_menu(self.view_before_menu);
                self.open_path_field();
                vec![]
            }
            Action::PickFolder => {
                self.pick_folder = true;
                vec![]
            }
            Action::RestartDaemon => {
                if let Some(no) = &mut self.unreachable
                    && let Some(press) = no.offers()
                {
                    no.pressed(press);
                    self.pressed = Some(press);
                }
                vec![]
            }
            Action::Copy(text) => {
                self.clipboard = Some(text);
                vec![]
            }
            // Opening never restores an archived workspace (menu.js; a send in it will, H5).
            Action::Open { project, node } => {
                let calls = if Some(project) == self.project {
                    node.map_or_else(Vec::new, |n| self.open_node(n))
                } else {
                    let calls = self.open_project(project);
                    self.select_after_load = node;
                    calls
                };
                self.leave_menu(View::Canvas);
                calls
            }
            // The Hub's own undo stack (`act` / `undo` / `redo` land on
            // `Surface::Hub` while the Hub shows); the status says what was taken back.
            Action::Do { label, undo, redo } => {
                let calls = self.act(&label, undo, redo.clone());
                // Not connected: nothing was done, whatever the reducer moved or said for it.
                if calls.is_empty() {
                    for c in &redo {
                        self.hub_refused(c);
                    }
                    self.menu.say(self.status.clone());
                }
                calls
            }
            Action::Undo | Action::Redo => {
                let calls = if action == Action::Undo {
                    self.undo()
                } else {
                    self.redo()
                };
                self.menu.say(self.status.clone());
                calls
            }
            Action::Send(call) => match &call {
                Call::PermissionRespond { .. } => {
                    self.answer_sent(&call);
                    vec![call]
                }
                // Archive and collection: the owner's own writes (never the agent's).
                Call::ProjectUpdate { .. } => vec![call],
                // The sidebar's name field (its move and delete go through `Do`).
                Call::CollectionAdd { .. } => vec![call],
                // Settings > Usage: a name, or a new account.
                Call::AccountUpdate { .. } | Call::AccountAdd { .. } => vec![call],
                Call::ChatUpdate {
                    by: clerse_protocol::Author::Owner,
                    ..
                } => vec![call],
                Call::SettingsSet { scope, key, .. }
                    if scope == "global" && MENU_SETTINGS.contains(&key.as_str()) =>
                {
                    vec![call]
                }
                // Settings > Permissions: a folder's own Claude settings.
                Call::FolderAnswer { .. } => vec![call],
                Call::ShellStop { shell_id } => self.stop_shell(*shell_id),
                // Not the Hub's to send. Every call is named here, so that a new one has to be sorted.
                Call::ProjectList { .. }
                | Call::ProjectUpdateMany { .. }
                | Call::CollectionList { .. }
                | Call::CollectionMove { .. }
                | Call::CollectionDelete { .. }
                | Call::CollectionRestore { .. }
                | Call::ChatUpdate { .. }
                | Call::ChatCanvas { .. }
                | Call::ReplyUpdate { .. }
                | Call::ProjectAdd { .. }
                | Call::NodeList { .. }
                | Call::NodeDelete { .. }
                | Call::NodeRestore { .. }
                | Call::BranchCreate { .. }
                | Call::BranchDock { .. }
                | Call::TurnSend { .. }
                | Call::AsideAsk { .. }
                | Call::AsideList { .. }
                | Call::AsideCancel { .. }
                | Call::AsideDelete { .. }
                | Call::AsideRestore { .. }
                | Call::AsideBranch { .. }
                | Call::CanvasGet { .. }
                | Call::CanvasSet { .. }
                | Call::ViewList { .. }
                | Call::ViewCreate { .. }
                | Call::ViewUpdate { .. }
                | Call::ViewDelete { .. }
                | Call::ViewRestore { .. }
                | Call::AttachmentGet { .. }
                | Call::TurnResend { .. }
                | Call::TurnRestore { .. }
                | Call::ContextUsage { .. }
                | Call::ContextRefresh { .. }
                | Call::PlanGet { .. }
                | Call::TurnCancel { .. }
                | Call::EventsSubscribe { .. }
                | Call::InboxList { .. }
                | Call::AllowRuleList { .. }
                | Call::AllowRuleDelete { .. }
                | Call::AllowRuleRestore { .. }
                | Call::FolderGet { .. }
                | Call::FolderList { .. }
                | Call::SettingsGet { .. }
                | Call::SettingsSet { .. }
                | Call::AccountList { .. }
                | Call::AccountModels { .. }
                | Call::UsageLimits { .. }
                | Call::UsageRefresh { .. }
                | Call::UsageCost { .. }
                | Call::ChatCommands { .. }
                | Call::DaemonVersion { .. }
                | Call::DaemonStop { .. }
                | Call::AgentList { .. }
                | Call::AgentNodes { .. }
                | Call::ShellList { .. }
                | Call::ShellRunning { .. }
                | Call::ShellOutput { .. }
                | Call::ShellTell { .. }
                | Call::ChatDescribe { .. }
                | Call::ChatSetMode { .. }
                | Call::ChatGetMode { .. }
                | Call::ChatClear { .. }
                | Call::ProjectFiles { .. } => {
                    self.menu.say(format!("Not sent: {}", method_name(&call)));
                    vec![]
                }
            },
        }
    }

    /// The field "Add a workspace", with the start folder. It has the keys, also before a card that
    /// waits.
    fn open_path_field(&mut self) {
        self.path_input.set(&self.cwd.clone());
        self.set_mode(Mode::AddProject);
    }

    pub(super) fn leave_menu(&mut self, to: View) {
        self.menu.close_reply(&self.permissions);
        // Nothing open on a sheet keeps the keys once the Hub is gone.
        self.menu.drop_open_choice();
        self.menu.layer = Layer::None;
        self.menu.alone = false;
        self.menu.editing = Editing::None;
        // The footer toast was about the Hub: it is not there when the Hub opens again.
        self.menu.toast = None;
        // An existing canvas a New found opens only while the Hub shows (menu.js 918).
        self.menu.opening = None;
        self.view = to;
        self.pending_g = false;
        // A card that has the keys must be the one on screen.
        self.show_front();
    }

    pub(super) fn key_normal(&mut self, key: &str) -> Vec<Call> {
        // `g g`: remember the first g; any other key cancels it.
        let was_g = std::mem::take(&mut self.pending_g);
        match key {
            "j" => self.step(1),
            "k" => self.step(-1),
            "g" if was_g => {
                if let Some(&i) = self.shown().first() {
                    self.select_named(self.nodes[i].id);
                }
            }
            "g" => self.pending_g = true,
            "G" => {
                if let Some(&i) = self.shown().last() {
                    self.select_named(self.nodes[i].id);
                }
            }
            // `b` branches from the selected message (btw opens from `+` / the radial).
            "b" => return self.branch(),
            "E" => self.arm_description(),
            // Undo / redo on the focused surface, `a` the collection panel.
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
            "ctrl-n" => self.open_path_field(),
            // Cycle the chats; workspaces switch in the Hub.
            "[" => self.cycle_chat(-1),
            "]" => self.cycle_chat(1),
            "ctrl-c" => return self.stop_turn(),
            "?" => self.help = true,
            // The selected reply left a question: the number of an answer.
            _ => {
                if let Some(node) = self.selected
                    && let Ok(n @ 1..=9) = key.parse::<usize>()
                {
                    return self.answer_question(node, n - 1);
                }
            }
        }
        vec![]
    }

    /// The composer's text input owns editing (ADR 0004 "UI layers"): here only Esc and Enter matter.
    /// ctrl-c, and the composer's stop square: cancel the selected chat's turn (several chats may
    /// run at once, ADR 0008). With nothing selected it sends nothing: `turn.cancel {}` stops
    /// every turn in every workspace and window (the daemon keeps that for old clients; review-6
    /// #6). The daemon's cancel is idempotent, and the turn may be one this window hasn't seen
    /// stream yet. Where only agents work it ends those (ADR 0009), and their rows say so.
    pub(super) fn stop_turn(&mut self) -> Vec<Call> {
        let Some(node_id) = self.live_selected() else {
            self.status = "no chat selected".into();
            return vec![];
        };
        let node_id = self.line_of(node_id).map_or(node_id, |l| l.tip);
        let reply = self.index_of(node_id).map(|i| &self.nodes[i]);
        let over = reply.is_some_and(|n| n.status != NodeStatus::Streaming);
        let works = |a: &Agent| a.status == AgentStatus::Running;
        if !(over
            && self
                .root_of(node_id)
                .is_some_and(|r| self.agents_of(r).iter().any(works)))
        {
            self.status = "cancelling turn…".into();
        }
        vec![Call::TurnCancel {
            node_id: Some(node_id),
        }]
    }

    pub(super) fn key_insert(&mut self, key: &str) -> Vec<Call> {
        match key {
            "ctrl-c" => return self.stop_turn(),
            "escape" => self.set_mode(Mode::Normal),
            "enter" => return self.send(),
            _ => {}
        }
        vec![]
    }

    pub(super) fn key_add_project(&mut self, key: &str) -> Vec<Call> {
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
                return vec![Call::ProjectAdd {
                    path,
                    collection_id: None,
                }];
            }
            k => {
                self.path_input.edit(k);
            }
        }
        vec![]
    }

    /// Keys while a request card waits. Stopping the turn is no answer to the card, so `ctrl-c`
    /// works whichever card is on screen; the daemon withdraws the stopped turn's requests.
    pub(super) fn key_modal(&mut self, key: &str) -> Vec<Call> {
        if key == "ctrl-c" {
            return self.stop_turn();
        }
        if self.oldest_request().is_none() {
            self.leave_modal();
            return vec![];
        }
        // Only the card on screen answers. The selection can be elsewhere: at another message, or in
        // a chat that waits for nothing. Bring the card on screen (of the chats, the one that waits
        // longest) and let this key do nothing else.
        let front = self.front().cloned();
        let Some(req) = front.filter(|r| self.selected == Some(r.node_id)) else {
            if key == "escape" {
                self.prev_mode = Mode::Normal;
                self.disarm(); // Esc cancels an armed edit, as it does in the composer
            }
            if self.front().is_none() {
                self.status = NOT_THAT_CHAT.into();
            }
            self.show_front();
            return vec![];
        };
        // Esc from the composer (over a card, `prev_mode` Insert says the text box has the keys:
        // `keys_moved`) only leaves it: the card takes the keys back, unanswered. It never answers a
        // card: `n` says no. Once the card is answered, stay on the canvas. An armed edit
        // (description, resend) is cancelled, as Esc does in the composer.
        if key == "escape" {
            self.prev_mode = Mode::Normal;
            self.disarm();
            self.show_front();
            return vec![];
        }
        if key == "i" || key == "enter" && !is_question(&req) {
            // The composer's keys here too: what follows is text for the queue, never the card's
            // y / a / n / d. (A question takes Enter for the row of its cursor.)
            self.focus_composer_over_card();
            return vec![];
        }
        self.answer_with(req, key)
    }

    /// A click on the card of request `id`, on what `key` stands for there: it answers that one,
    /// whatever else waits and whoever has the keys.
    pub fn click_card(&mut self, id: &str, key: &str) -> Vec<Call> {
        if !self.pick_card(id) {
            return vec![];
        }
        match self.front().cloned() {
            Some(req) => self.answer_with(req, key),
            None => vec![],
        }
    }

    /// `key` answers `req`, whose card is the one the keys answer.
    fn answer_with(&mut self, req: PermissionRequest, key: &str) -> Vec<Call> {
        if is_question(&req) {
            return self.key_question(&req, key);
        }
        let decision = match key {
            "y" => Decision::Allow,
            "n" => Decision::Deny,
            "a" => Decision::AllowAlways,
            "d" => Decision::Defer,
            _ => return vec![],
        };
        if !req.allow.takes(decision) {
            return vec![];
        }
        // The request leaves the queue on `permission_resolved`, which every
        // client receives — so two windows stay in sync.
        self.status.clear();
        self.answered_with(Call::PermissionRespond {
            request_id: req.request_id,
            decision,
            updated_input: None,
            message: None,
        })
    }

    pub(super) fn key_question(&mut self, req: &PermissionRequest, key: &str) -> Vec<Call> {
        self.front_moved();
        // Declining must work whatever the question data looks like.
        if key == "n" {
            self.status.clear();
            return self.answered_with(Call::PermissionRespond {
                request_id: req.request_id.clone(),
                decision: Decision::Deny,
                updated_input: None,
                message: None,
            });
        }
        if !req.allow.takes(Decision::Allow) {
            return vec![];
        }
        let qs = questions(req);
        let Some(q) = qs.get(self.answers.len()) else {
            return vec![];
        };
        if q.several {
            return self.key_several(req, q, key);
        }
        let count = q.options.len();
        // "Other…" is the row after the options.
        let rows = count + usize::from(q.typed);
        let pick = match key {
            "j" | "down" => {
                self.option_cursor = (self.option_cursor + 1).min(rows.saturating_sub(1));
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
                .filter(|n| (1..=rows).contains(n))
                .map(|n| n - 1),
        };
        let Some(i) = pick.filter(|&i| i < rows) else {
            return vec![];
        };
        if i == count {
            self.own_words = true;
            return vec![];
        }
        let said = match q.optional && i + 1 == count {
            true => Value::Null,
            false => Value::String(q.options[i].0.clone()),
        };
        let chosen = q.options[i].0.clone();
        self.answer(req, q, said, chosen)
    }

    /// A key on `q`, which takes several answers: a number, or Space on the cursor's row, ticks a
    /// row or takes the tick off; Enter, or Space on the last row ("Done"), sends what is ticked.
    fn key_several(&mut self, req: &PermissionRequest, q: &Question, key: &str) -> Vec<Call> {
        let count = q.options.len();
        let done = count + usize::from(q.typed);
        let row = match key {
            "j" | "down" => {
                self.option_cursor = (self.option_cursor + 1).min(done);
                return vec![];
            }
            "k" | "up" => {
                self.option_cursor = self.option_cursor.saturating_sub(1);
                return vec![];
            }
            "enter" => done,
            " " => self.option_cursor,
            k => match k.parse::<usize>() {
                Ok(n) if (1..=done).contains(&n) => n - 1,
                _ => return vec![],
            },
        };
        self.option_cursor = row;
        self.ticked.none = false;
        if q.optional && row + 1 == count {
            let label = q.options[row].0.clone();
            return self.answer(req, q, Value::Null, label);
        }
        if row < count {
            if !self.ticked.options.remove(&row) {
                self.ticked.options.insert(row);
            }
            return vec![];
        }
        if row < done {
            match self.ticked.words.take() {
                // They are there when the row is picked again.
                Some(words) => self.keep_words(&req.request_id, words),
                None => self.own_words = true,
            }
            return vec![];
        }
        let picked = self.ticked.options.iter().map(|&i| q.options[i].0.clone());
        let said: Vec<String> = picked.chain(self.ticked.words.clone()).collect();
        if said.is_empty() {
            self.ticked.none = true;
            return vec![];
        }
        self.answer(req, q, said.into(), String::new())
    }

    /// Whether the question the front card shows takes several answers.
    pub fn takes_several(&self) -> bool {
        let q = |r| questions(r).into_iter().nth(self.answers.len());
        (self.front().filter(|r| is_question(r)))
            .and_then(q)
            .is_some_and(|q| q.several)
    }

    /// Question `at` of the front request `id` is answered with `text`, the user's own words; where
    /// several answers go they are one of them, ticked. Nothing if another card or question stands
    /// there by now: the words were not meant for that.
    pub fn answer_in_words(&mut self, id: &str, at: usize, text: &str) -> Vec<Call> {
        let words = text.trim();
        self.front_moved();
        let req = self.front().filter(|r| r.request_id == id).cloned();
        let Some(req) = req.filter(|_| !words.is_empty() && at == self.answers.len()) else {
            return vec![];
        };
        match questions(&req).get(at) {
            Some(q) if q.typed && q.several => {
                match q.options.iter().position(|o| o.0 == words) {
                    Some(same) => drop(self.ticked.options.insert(same)),
                    None => self.ticked.words = Some(words.into()),
                }
                self.ticked.none = false;
                self.option_cursor = q.options.len() + 1;
                vec![]
            }
            Some(q) if q.typed => self.answer(&req, q, Value::String(words.into()), words.into()),
            _ => vec![],
        }
    }

    /// `q` of `req`, the next one without an answer, has `said`, which reads as `chosen`. The last
    /// one's goes out with all of them.
    fn answer(
        &mut self,
        req: &PermissionRequest,
        q: &Question,
        said: Value,
        chosen: String,
    ) -> Vec<Call> {
        self.answers.insert(q.question.clone(), said);
        self.ticked = Ticks::default();
        // Own words for this question that were taken off again are not for the next one.
        self.lost_reasons.remove(&req.request_id);
        self.option_cursor = 0;
        if self.answers.len() < questions(req).len() {
            return vec![]; // next question
        }
        let mut input = req.input.clone();
        if let Some(obj) = input.as_object_mut() {
            obj.insert("answers".into(), Value::Object(self.answers.clone()));
        }
        if let Some(tid) = &req.tool_use_id {
            let summary = super::chosen(&self.answers, &questions(req));
            self.question_answers.insert(
                tid.clone(),
                if summary.is_empty() {
                    chosen.clone()
                } else {
                    summary
                },
            );
        }
        self.status.clear();
        self.answered_with(Call::PermissionRespond {
            request_id: req.request_id.clone(),
            decision: Decision::Allow,
            updated_input: Some(input),
            message: None,
        })
    }

    fn answered_with(&mut self, call: Call) -> Vec<Call> {
        self.answer_sent(&call);
        vec![call]
    }

    /// `call` answers a request and goes out now: what the user wrote in it is kept until the
    /// daemon has it, and what was kept from before is not wanted any more.
    pub fn answer_sent(&mut self, call: &Call) {
        let Call::PermissionRespond {
            request_id: id,
            decision,
            message,
            ..
        } = call
        else {
            return;
        };
        self.lost_reasons.remove(id);
        self.lost_answers.remove(id);
        let Some(req) = self.permissions.iter().find(|p| p.request_id == *id) else {
            return;
        };
        let words = match message {
            Some(m) => m.clone(),
            None if *decision == Decision::Allow => {
                own_words_in(self.half_given(id).1, req).join("\n\n")
            }
            None => String::new(),
        };
        self.sent_words.insert(id.clone(), (req.node_id, words));
    }

    /// There is no daemon, so the card of `req` goes: it comes back if the request still waits then,
    /// with the answer that got lost. Other words go to the chat's text box.
    pub(super) fn card_away(&mut self, req: &PermissionRequest) {
        if !self.lost_answers.contains_key(&req.request_id) {
            return self.give_words_back(req);
        }
        let typed = self.hub_words(req).map(|words| (req.node_id, words.into()));
        self.returned.extend(typed);
    }

    /// The card of `req` is gone, whoever took it away: what the user wrote for it, and what did not
    /// reach the daemon, goes to its chat's text box. Of an answer that may have reached it
    /// [`Self::settle_lost_answers`] finds out.
    pub(super) fn give_words_back(&mut self, req: &PermissionRequest) {
        let id = &req.request_id;
        if self.may_have_arrived(id) {
            self.lost_reasons.remove(id);
            self.answers_kept.remove(id);
            return self.card_away(req);
        }
        self.lost_answers.remove(id);
        let at_hand = self.answers_of.as_ref() == Some(id);
        let mut words: Vec<String> = vec![];
        words.extend(self.lost_reasons.remove(id).map(|w| w.1));
        // Of an answer that is on its way the daemon says what became of it.
        let kept = self.answers_kept.remove(id);
        if !self.sent_words.contains_key(id) {
            let kept = kept.as_ref().map(|(_, answers, ticked)| (answers, ticked));
            let so_far = kept.or(at_hand.then_some((&self.answers, &self.ticked)));
            if let Some((answers, ticked)) = so_far {
                words.extend(own_words_in(answers, req));
                words.extend(ticked.words.clone());
            }
        }
        words.extend(self.hub_words(req));
        if !words.is_empty() {
            (self.returned).push((req.node_id, words.join("\n\n").into()));
        }
    }

    /// What the Hub held for `req`, which left.
    fn hub_words(&mut self, req: &PermissionRequest) -> Option<String> {
        crate::hub::live::request_left(&mut self.menu, req, self.home.as_deref())
    }

    /// What was typed in the Hub for a request that left while it was typed: once that is over, it
    /// goes to the chat's text box ([`crate::hub::live::request_left`]).
    pub fn take_spill(&mut self) {
        let shown = self.view == View::Menu;
        if let Some((node, words)) = self.menu.take_spill(shown) {
            self.returned.push((node, words.into()));
        }
    }

    /// The answer to request `id` did not reach the daemon, or came too late. If it still waits, a
    /// question's last choice is made again, and the words are there when its field opens again;
    /// if not, they go to the chat's text box.
    pub(super) fn not_answered(&mut self, id: &str, reason: Option<&str>) {
        let sent = self.sent_words.remove(id);
        let Some(req) = self.permissions.iter().find(|p| p.request_id == id) else {
            let sent = sent.filter(|(_, words)| !words.is_empty());
            (self.returned).extend(sent.map(|(node, words)| (node, words.into())));
            return;
        };
        let node = req.node_id;
        if let Some(reason) = reason {
            self.lost_reasons.insert(id.into(), (node, reason.into()));
        }
        let last = questions(req).pop();
        // Another card may stand in front by now.
        let (answers, ticked) = match self.answers_kept.get_mut(id) {
            Some((_, answers, ticked)) => (answers, ticked),
            None if self.answers_of.as_deref() == Some(id) => (&mut self.answers, &mut self.ticked),
            None => return,
        };
        if let Some(last) = last {
            let said = answers.remove(&last.question);
            let words = said.as_ref().and_then(|said| own_words_to(&last, said));
            if let Some(Value::Array(all)) = said {
                // Ticked as they were: only "Done" is asked again.
                let place = |v: &Value| last.options.iter().position(|o| Some(&*o.0) == v.as_str());
                let options = all.iter().filter_map(place).collect();
                *ticked = Ticks {
                    options,
                    words,
                    none: false,
                };
            } else if let Some(words) = words {
                // What the user wrote is there again when "Other…" is picked again.
                self.lost_reasons.insert(id.into(), (node, words));
            }
        }
    }

    /// The field of request `id` closed, not by the user, while the request waits: `words` are
    /// there when it opens again.
    pub fn keep_words(&mut self, id: &str, words: String) {
        let req = self.permissions.iter().find(|p| p.request_id == id);
        if let Some(req) = req.filter(|_| !words.trim().is_empty()) {
            self.lost_reasons.insert(id.into(), (req.node_id, words));
        }
    }

    /// The words written for request `id` that did not arrive, once.
    pub fn take_lost_reason(&mut self, id: &str) -> Option<String> {
        self.lost_answers.remove(id);
        self.lost_reasons.remove(id).map(|w| w.1)
    }

    /// Deny a permission request with a written message to the agent (M36, P18).
    pub fn deny_with_reply(&mut self, request_id: &str, text: &str) -> Vec<Call> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return vec![];
        }
        if !self.permissions.iter().any(|p| p.request_id == request_id) {
            return vec![];
        }
        self.status.clear();
        self.answered_with(Call::PermissionRespond {
            request_id: request_id.to_string(),
            decision: Decision::Deny,
            updated_input: None,
            message: Some(trimmed.to_string()),
        })
    }

    /// Index of the question the card with the keys shows (AskUserQuestion only).
    pub fn question_index(&self) -> usize {
        self.answers.len()
    }
}

/// The user's own words in `said`, the answer to `q`: what is none of its options.
fn own_words_to(q: &Question, said: &Value) -> Option<String> {
    let all = match said {
        Value::Array(all) => &all[..],
        one => std::slice::from_ref(one),
    };
    let own = |said: &&str| q.options.iter().all(|o| o.0 != *said);
    (all.iter().filter_map(Value::as_str).find(own)).map(str::to_string)
}
