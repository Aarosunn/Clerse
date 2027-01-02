use super::*;
use crate::hub::live::AgentSetting;
use crate::hub::model::Section;
use clerse_protocol::{Agent, AgentStatus, RulesGo};
use lost::Of;
use std::borrow::Cow;

fn own_words_in(answers: &Map<String, Value>, req: &PermissionRequest) -> Vec<String> {
    let own = |q: Question| own_words_to(&q, answers.get(&q.question)?);
    questions(req).into_iter().filter_map(own).collect()
}

pub(super) const NOT_THAT_CHAT: &str =
    "nothing answered: that chat waits for nothing, this one waits longest";

macro_rules! view_beside_menu {
    ($model:ident, $connected:expr, $now_ms:expr) => {
        menu_live::Live {
            projects: (&$model.projects).into(),
            collections: (&$model.collections).into(),
            nodes: menu_live::Nodes {
                on_canvas: $model.project.map(|p| (p, (&$model.nodes).into())),
                snapshots: Cow::Borrowed(&$model.menu_nodes),
            },
            pending: (&$model.permissions).into(),
            folder_waits: (&$model.folder_waits).into(),
            asking_chats: (&$model.inboxes.asking).into(),
            timeout_secs: $model.timeout_secs,
            connected: $connected,
            unreachable: $model.unreachable.as_ref().map(Cow::Borrowed),
            now_ms: $now_ms,
            home: $model.home.as_deref().map(Cow::Borrowed),
            tz: $model.tz.clone(),
            activity: Cow::Borrowed(&$model.activity),
            socket: (&$model.daemon_paths.0).into(),
            data_dir: (&$model.daemon_paths.1).into(),
            allow_rules: (&$model.allow_rules).into(),
            folders: (&$model.folders).into(),
            questions_wait: $model.questions_wait,
            figures: $model.figures,
            agent_talk: $model.agent_talk,
            agent_settings: Cow::Borrowed(&$model.agent_settings),
            not_linked: Cow::Borrowed(&$model.not_linked),
            on_timeout: $model.on_timeout.as_deref().map(Cow::Borrowed),
            accounts: (&$model.accounts).into(),
            usage: (&$model.usage).into(),
            agents: Cow::Borrowed(&$model.menu_agents),
            cost_report: $model.cost_report.as_ref().map(Cow::Borrowed),
            shells: (&$model.running_shells).into(),
            helpers: $model.agents.helpers(),
            schedules: (&$model.schedules.list).into(),
            moment: $model.moment(),
        }
    };
}

impl Model {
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
            Call::InboxList {},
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
                tz: self.tz.0.iana_name().map(str::to_owned),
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

    pub fn menu_live(&self, now_ms: i64) -> menu_live::Live<'_> {
        view_beside_menu!(self, !self.is_away(), now_ms)
    }

    pub fn with_menu<T>(
        &mut self,
        change: impl FnOnce(&mut MenuState, &menu_live::Live) -> T,
    ) -> T {
        let connected = !self.is_away();
        let live = view_beside_menu!(self, connected, 0);
        change(&mut self.menu, &live)
    }

    pub fn shows(&self, section: Section) -> bool {
        self.view == View::Menu
            && self.menu.layer == menu_live::Layer::Settings
            && self.menu.sheet.section == section
    }

    pub fn links_shown(&self) -> Vec<ProjectId> {
        let shown = self.shows(Section::Rules);
        let linked = self
            .projects
            .iter()
            .filter(|p| p.rules_go == RulesGo::Linked);
        linked.filter(|_| shown).map(|p| p.id).collect()
    }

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
        let calls = match self.with_menu(|menu, live| menu_live::key(menu, live, key)) {
            Some(a) => self.perform(a),
            None => vec![],
        };
        self.look_for_account_folder();
        self.save_prefs();
        self.close_alone_sheet();
        calls
    }

    fn look_for_account_folder(&mut self) {
        let is_elsewhere = !self.is_of_this_machine();
        menu_live::look_for_folder(&mut self.menu, |folder| is_elsewhere || folder.is_dir());
    }

    pub fn menu_paste(&mut self, text: &str) -> bool {
        let taken = menu_live::paste_text(&mut self.menu, text);
        self.look_for_account_folder();
        taken
    }

    fn close_alone_sheet(&mut self) {
        if self.view == View::Menu && self.menu.alone && self.menu.layer == menu_live::Layer::None {
            self.leave_menu(self.view_before_menu);
        }
    }

    pub fn load_prefs(&mut self, path: std::path::PathBuf) {
        let p = crate::app::prefs::UiPrefs::load(&path);
        self.menu.sidebar_collapsed = p.sidebar_collapsed;
        self.prefs = Some((path, p));
    }

    pub(super) fn save_prefs(&mut self) {
        let sidebar_collapsed = self.menu.sidebar_collapsed;
        self.change_prefs(|prefs| prefs.sidebar_collapsed = sidebar_collapsed);
    }

    pub(super) fn closed_is_said(&mut self) {
        self.change_prefs(|prefs| prefs.closed_said = true);
    }

    pub fn saved_dock_pick(&self) -> HashMap<NodeId, NodeId> {
        (self.prefs.as_ref()).map_or_default(|(_, saved)| saved.dock_pick.clone())
    }

    pub fn save_dock_pick(&mut self, shown: &HashMap<NodeId, NodeId>) {
        let Some((_, saved)) = self.prefs.as_ref().filter(|(_, p)| p.dock_pick != *shown) else {
            return;
        };
        let was = saved.dock_pick.clone();
        self.change_prefs(|prefs| {
            (prefs.dock_pick).retain(|on, _| shown.contains_key(on) || !was.contains_key(on));
            let turned = shown.iter().filter(|(on, head)| was.get(on) != Some(head));
            prefs.dock_pick.extend(turned);
        });
    }

    fn change_prefs(&mut self, change: impl Fn(&mut crate::app::prefs::UiPrefs)) {
        if let Some((path, saved)) = &mut self.prefs {
            let mut now = saved.clone();
            change(&mut now);
            if now != *saved {
                let of_all_apps = crate::app::prefs::UiPrefs::read(path);
                let mut of_all_apps = of_all_apps.unwrap_or_else(|| saved.clone());
                change(&mut of_all_apps);
                of_all_apps.save(path);
                *saved = now;
            }
        }
    }

    pub fn menu_click(&mut self, click: menu_live::Click) -> Vec<Call> {
        let calls = match self.with_menu(|menu, live| menu_live::click(menu, live, click)) {
            Some(a) => self.perform(a),
            None => vec![],
        };
        self.save_prefs();
        self.close_alone_sheet();
        calls
    }

    pub fn add_folder(&mut self, path: String) -> Vec<Call> {
        if self.view == View::Menu {
            return vec![self.with_menu(|menu, live| menu_live::begin_add(menu, live, path))];
        }
        vec![Call::ProjectAdd {
            path,
            collection_id: None,
        }]
    }

    pub fn can_pick_folder(&self) -> bool {
        self.mode == Mode::Normal && (self.view != View::Menu || menu_live::can_add(&self.menu))
    }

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
                self.write_in_new(project);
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
            Action::Send(call) => match &*call {
                Call::PermissionRespond { .. } => {
                    self.answer_sent(&call);
                    vec![*call]
                }
                Call::ProjectUpdate { .. } => vec![*call],
                Call::CollectionAdd { .. } | Call::ProjectCreate { .. } => vec![*call],
                Call::AccountUpdate { .. } | Call::AccountAdd { .. } => vec![*call],
                Call::ChatUpdate {
                    by: clerse_protocol::Author::Owner,
                    ..
                } => vec![*call],
                Call::SettingsSet { scope, key, .. }
                    if scope == "global"
                        && (MENU_SETTINGS.contains(&key.as_str()) || AgentSetting::is_key(key)) =>
                {
                    vec![*call]
                }
                Call::FolderAnswer { .. } => vec![*call],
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
                | Call::ChatNodes { .. }
                | Call::NodeDelete { .. }
                | Call::NodeRestore { .. }
                | Call::BranchCreate { .. }
                | Call::BranchDock { .. }
                | Call::CanvasChats { .. }
                | Call::CanvasShow { .. }
                | Call::CanvasPin { .. }
                | Call::RepoList { .. }
                | Call::RepoAdd { .. }
                | Call::RepoRemove { .. }
                | Call::MessageInbox { .. }
                | Call::MessageWaiting {}
                | Call::MessageSent { .. }
                | Call::MessagePost { .. }
                | Call::MessageDelete { .. }
                | Call::MessageGoOn { .. }
                | Call::MessageReceive { .. }
                | Call::ScheduleList {}
                | Call::ScheduleAdd { .. }
                | Call::ScheduleChange { .. }
                | Call::ScheduleDelete { .. }
                | Call::ScheduleSend { .. }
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
                | Call::InboxListSaved { .. }
                | Call::InboxSave { .. }
                | Call::InboxUpdate { .. }
                | Call::InboxMove { .. }
                | Call::InboxDelete { .. }
                | Call::InboxRestore { .. }
                | Call::InboxSend { .. }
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
                | Call::ToolOutput { .. }
                | Call::ShellTell { .. }
                | Call::TerminalList { .. }
                | Call::TerminalOpen { .. }
                | Call::TerminalStart { .. }
                | Call::TerminalRename { .. }
                | Call::TerminalClose { .. }
                | Call::TerminalRead { .. }
                | Call::TerminalWrite { .. }
                | Call::TerminalResize { .. }
                | Call::ChatDescribe { .. }
                | Call::ChatSetMode { .. }
                | Call::ChatGetMode { .. }
                | Call::ChatRemoteControl { .. }
                | Call::ChatGetRemoteControl { .. }
                | Call::ChatClear { .. }
                | Call::ChatWipe { .. }
                | Call::ChatUnwipe { .. }
                | Call::WipeList { .. }
                | Call::ProjectFiles { .. }
                | Call::CopyList { .. }
                | Call::CopyDiff { .. }
                | Call::CopyMerge { .. }
                | Call::SessionList { .. }
                | Call::SessionOpen { .. }
                | Call::SessionLine { .. }
                | Call::SessionElsewhere { .. }
                | Call::EventsResume { .. }
                | Call::PictureRead { .. }
                | Call::DirList { .. }
                | Call::FileRead { .. }
                | Call::FileSave { .. }
                | Call::UploadBegin { .. }
                | Call::UploadPiece { .. }
                | Call::UploadDrop { .. } => {
                    self.menu.say(format!("Not sent: {}", method_name(&call)));
                    vec![]
                }
            },
        }
    }

    pub fn close_path_field(&mut self) {
        self.path_input.take();
        self.set_mode(Mode::Normal);
    }

    pub fn open_path_field(&mut self) {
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
            "escape" => self.writes_when_loaded = None,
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
            self.scope_status(Some(node_id));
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
                let home = self.home.as_deref().filter(|_| self.is_of_this_machine());
                let path = expand_tilde(self.path_input.text.trim(), home);
                if path.is_empty() {
                    self.status = "path is empty".into();
                    return vec![];
                }
                self.close_path_field();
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
                self.scope_status(Some(shown));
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
        self.answer(req, q, said)
    }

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
            return self.answer(req, q, Value::Null);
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
        self.answer(req, q, said.into())
    }

    pub fn takes_several(&self) -> bool {
        let q = |r| questions(r).into_iter().nth(self.answers.len());
        (self.front().filter(|r| is_question(r)))
            .and_then(q)
            .is_some_and(|q| q.several)
    }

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
            Some(q) if q.typed => self.answer(&req, q, Value::String(words.into())),
            _ => vec![],
        }
    }

    fn answer(&mut self, req: &PermissionRequest, q: &Question, said: Value) -> Vec<Call> {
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

    pub(super) fn card_away(&mut self, req: &PermissionRequest) {
        if !self.lost_answers.contains_key(&req.request_id) {
            return self.give_words_back(req);
        }
        let typed = self.hub_words(req).map(|words| (req.node_id, words.into()));
        self.returned.extend(typed);
    }

    pub(super) fn give_words_back(&mut self, req: &PermissionRequest) {
        let id = &req.request_id;
        if self.may_have_arrived(id) {
            self.lost_reasons.remove(id);
            self.answers_kept.remove(id);
            return self.card_away(req);
        }
        self.lost_answers.remove(id);
        let mut words = Vec::from_iter(self.lost_reasons.remove(id).map(|w| w.1));
        words.extend(self.own_words_given(req));
        self.answers_kept.remove(id);
        words.extend(self.hub_words(req));
        if !words.is_empty() {
            (self.returned).push((req.node_id, words.join("\n\n").into()));
        }
    }

    pub(super) fn own_words_given(&self, req: &PermissionRequest) -> Vec<String> {
        if self.sent_words.contains_key(&req.request_id) {
            return vec![];
        }
        let (_, answers, ticked) = self.half_given(&req.request_id);
        let mut words = own_words_in(answers, req);
        words.extend(ticked.words.clone());
        words
    }

    fn hub_words(&mut self, req: &PermissionRequest) -> Option<String> {
        crate::hub::live::request_left(&mut self.menu, req, self.home.as_deref())
    }

    pub fn take_spill(&mut self) {
        let shown = self.view == View::Menu;
        if let Some((node, words)) = self.menu.take_spill(shown) {
            self.returned.push((node, words.into()));
        }
    }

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

    pub fn keep_words(&mut self, id: &str, words: String) {
        let req = self.permissions.iter().find(|p| p.request_id == id);
        if let Some(req) = req.filter(|_| !words.trim().is_empty()) {
            self.lost_reasons.insert(id.into(), (req.node_id, words));
        }
    }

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
