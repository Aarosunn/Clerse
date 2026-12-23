use super::*;
use clerse_protocol::{Agent, AgentStatus};
use lost::Of;
use std::path::Path;

/// The user's own words among the answers so far.
fn own_words_in(answers: &Map<String, Value>, req: &PermissionRequest) -> Vec<String> {
    let own = |q: Question| own_words_to(&q, answers.get(&q.question)?);
    questions(req).into_iter().filter_map(own).collect()
}

pub(super) const NOT_THAT_CHAT: &str =
    "nothing answered: that chat waits for nothing, this one waits longest";

impl Model {
    /// Returns the calls to send to the daemon.
    pub fn key(&mut self, key: &str) -> Vec<Call> {
        if self.help {
            if matches!(key, "?" | "escape") {
                self.help = false;
            }
            return vec![];
        }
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

    pub(super) fn switch_view(&mut self, key: &str) -> bool {
        if !matches!(self.mode, Mode::Normal | Mode::Modal) {
            return false;
        }
        let to = match (key, self.view) {
            ("tab", View::Menu) => self.view_before_menu,
            ("tab", v) => {
                self.view_before_menu = v;
                self.menu.opened();
                View::Menu
            }
            ("c", _) => View::Canvas,
            _ => return false,
        };
        self.pending_g = false;
        self.view = to;
        self.show_front();
        true
    }

    pub(super) fn tz_offset_min(&self) -> i32 {
        let off = self.tz.0.to_offset(jiff::Timestamp::now());
        (off.seconds() / 60).clamp(-840, 840)
    }

    pub fn menu_refresh(&mut self) -> Vec<Call> {
        self.menu_list_pending = true;
        if self.system_tz {
            self.tz = crate::hub::live::when::Tz::system();
        }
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
            Call::AgentWaiting {},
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

    pub(super) fn read_agents(&mut self, project: ProjectId) {
        let nodes = if self.project == Some(project) {
            &self.nodes[..]
        } else {
            self.menu_nodes.get(&project).map_or(&[][..], Vec::as_slice)
        };
        let agents = menu_live::agents_of(nodes, &self.accounts);
        self.menu_agents.insert(project, agents);
    }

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
            folder_waits: self.folder_waits.clone(),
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

    pub fn shows_usage(&self) -> bool {
        self.view == View::Menu
            && self.menu.layer == menu_live::Layer::Settings
            && self.menu.sheet.section == crate::hub::model::Section::Usage
    }

    /// Whether the 1 s tick redraws at `now_ms`: every second while something counts, on the Hub
    /// also when the minute turns.
    pub fn ticks(&self, now_ms: i64, drawn_ms: i64) -> bool {
        let streaming = |ns: &[Node]| ns.iter().any(|n| n.status == NodeStatus::Streaming);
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

    /// False: no field has the keys.
    pub fn menu_paste(&mut self, text: &str) -> bool {
        let taken = menu_live::paste_text(&mut self.menu, text);
        menu_live::look_for_folder(&mut self.menu, Path::is_dir);
        taken
    }

    /// A sheet opened alone over the canvas ([`menu_live::MenuState::alone`]) is shut, so the Hub
    /// goes too.
    fn close_alone_sheet(&mut self) {
        if self.view == View::Menu && self.menu.alone && self.menu.layer == menu_live::Layer::None {
            self.leave_menu(self.view_before_menu);
        }
    }

    /// A missing or broken file means the defaults.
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

    /// From the Hub a new canvas is filed in the viewed collection and the answer is the Hub's
    /// ([`menu_live::added`]); elsewhere the answer opens the workspace.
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

    pub fn can_pick_folder(&self) -> bool {
        self.mode == Mode::Normal && (self.view != View::Menu || menu_live::can_add(&self.menu))
    }

    /// Opens the existing canvas a New found, if the Hub still shows and nothing replaced it.
    pub fn menu_open_due(&mut self, serial: u64) -> Vec<Call> {
        if self.view != View::Menu {
            return vec![];
        }
        match menu_live::open_due(&mut self.menu, serial) {
            Some(a) => self.perform(a),
            None => vec![],
        }
    }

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
            Action::RestartDaemon(press) => {
                if let Some(no) = &mut self.unreachable
                    && no.offers() == Some(press)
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
            Action::Do { label, undo, redo } => {
                let calls = self.act(&label, undo, redo.clone());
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
                Call::ProjectUpdate { .. } => vec![call],
                Call::CollectionAdd { .. } => vec![call],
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
                Call::FolderAnswer { .. } => vec![call],
                Call::ShellStop { shell_id } => self.stop_shell(*shell_id),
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
                | Call::AgentWaiting { .. }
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

    fn open_path_field(&mut self) {
        self.path_input.set(&self.cwd.clone());
        self.set_mode(Mode::AddProject);
    }

    pub(super) fn leave_menu(&mut self, to: View) {
        self.menu.close_reply(&self.permissions);
        self.menu.drop_open_choice();
        self.menu.layer = Layer::None;
        self.menu.alone = false;
        self.menu.editing = Editing::None;
        self.menu.toast = None;
        self.menu.opening = None;
        self.view = to;
        self.pending_g = false;
        self.show_front();
    }

    pub(super) fn key_normal(&mut self, key: &str) -> Vec<Call> {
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
            "b" => return self.branch(),
            "E" => self.arm_description(),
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
            "[" => self.cycle_chat(-1),
            "]" => self.cycle_chat(1),
            "ctrl-c" => return self.stop_turn(),
            "?" => self.help = true,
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

    /// Cancels the selected chat's turn, or ends its agents where only they work (ADR 0009). With
    /// nothing selected it sends nothing: `turn.cancel {}` would stop every turn in every
    /// workspace.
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

    /// Only the card on screen answers, and Esc never does (ADR 0012, "a letter typed as text").
    pub(super) fn key_modal(&mut self, key: &str) -> Vec<Call> {
        if key == "ctrl-c" {
            return self.stop_turn();
        }
        if self.oldest_request().is_none() {
            self.leave_modal();
            return vec![];
        }
        let front = self.front().cloned();
        let Some(req) = front.filter(|r| self.selected == Some(r.node_id)) else {
            if key == "escape" {
                self.prev_mode = Mode::Normal;
                self.disarm();
            }
            let nobody = self.front().is_none();
            if nobody {
                self.status = NOT_THAT_CHAT.into();
            }
            self.show_front();
            if let Some(shown) = self.selected.filter(|_| nobody) {
                self.scope_status(shown);
            }
            return vec![];
        };
        if key == "escape" {
            self.prev_mode = Mode::Normal;
            self.disarm();
            self.show_front();
            return vec![];
        }
        if key == "i" || key == "enter" && !is_question(&req) {
            self.focus_composer_over_card();
            return vec![];
        }
        self.answer_with(req, key)
    }

    /// Answers request `id`, whatever else waits and whoever has the keys.
    pub fn click_card(&mut self, id: &str, key: &str) -> Vec<Call> {
        if !self.pick_card(id) {
            return vec![];
        }
        match self.front().cloned() {
            Some(req) => self.answer_with(req, key),
            None => vec![],
        }
    }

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

    /// A question that takes several answers: rows are ticked, Enter or "Done" sends them.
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

    pub fn takes_several(&self) -> bool {
        let q = |r| questions(r).into_iter().nth(self.answers.len());
        (self.front().filter(|r| is_question(r)))
            .and_then(q)
            .is_some_and(|q| q.several)
    }

    /// Question `at` of the front request `id`, answered in the user's own words. Nothing if
    /// another card or question stands there by now.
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

    /// The last question's answer goes out with all of them.
    fn answer(
        &mut self,
        req: &PermissionRequest,
        q: &Question,
        said: Value,
        chosen: String,
    ) -> Vec<Call> {
        self.answers.insert(q.question.clone(), said);
        self.ticked = Ticks::default();
        self.lost_reasons.remove(&req.request_id);
        self.option_cursor = 0;
        if self.answers.len() < questions(req).len() {
            return vec![];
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

    /// What the user wrote in the answer is kept until the daemon has it.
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

    /// There is no daemon, but the card comes back if the request still waits then: a lost answer
    /// keeps its words for that. Other words go to the chat's text box.
    pub(super) fn card_away(&mut self, req: &PermissionRequest) {
        if !self.lost_answers.contains_key(&req.request_id) {
            return self.give_words_back(req);
        }
        let typed = self.hub_words(req).map(|words| (req.node_id, words.into()));
        self.returned.extend(typed);
    }

    /// To the chat's text box. Of an answer that may have reached the daemon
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

    /// What was typed in the Hub for a request that left meanwhile goes to the chat's text box
    /// ([`crate::hub::live::request_left`]).
    pub fn take_spill(&mut self) {
        let shown = self.view == View::Menu;
        if let Some((node, words)) = self.menu.take_spill(shown) {
            self.returned.push((node, words.into()));
        }
    }

    /// It did not arrive, or came too late. If the request still waits, a question's last choice is
    /// made again; if not, the words go to the chat's text box.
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
        let (answers, ticked) = match self.answers_kept.get_mut(id) {
            Some((_, answers, ticked)) => (answers, ticked),
            None if self.answers_of.as_deref() == Some(id) => (&mut self.answers, &mut self.ticked),
            None => return,
        };
        if let Some(last) = last {
            let said = answers.remove(&last.question);
            let words = said.as_ref().and_then(|said| own_words_to(&last, said));
            if let Some(Value::Array(all)) = said {
                let place = |v: &Value| last.options.iter().position(|o| Some(&*o.0) == v.as_str());
                let options = all.iter().filter_map(place).collect();
                *ticked = Ticks {
                    options,
                    words,
                    none: false,
                };
            } else if let Some(words) = words {
                self.lost_reasons.insert(id.into(), (node, words));
            }
        }
    }

    /// `words` are there when the field opens again.
    pub fn keep_words(&mut self, id: &str, words: String) {
        let req = self.permissions.iter().find(|p| p.request_id == id);
        if let Some(req) = req.filter(|_| !words.trim().is_empty()) {
            self.lost_reasons.insert(id.into(), (req.node_id, words));
        }
    }

    /// Taken once.
    pub fn take_lost_reason(&mut self, id: &str) -> Option<String> {
        self.lost_answers.remove(id);
        self.lost_reasons.remove(id).map(|w| w.1)
    }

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

    pub fn question_index(&self) -> usize {
        self.answers.len()
    }
}

fn own_words_to(q: &Question, said: &Value) -> Option<String> {
    let all = match said {
        Value::Array(all) => &all[..],
        one => std::slice::from_ref(one),
    };
    let own = |said: &&str| q.options.iter().all(|o| o.0 != *said);
    (all.iter().filter_map(Value::as_str).find(own)).map(str::to_string)
}
