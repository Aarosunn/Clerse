use super::*;
use crate::chat::agents::AgentTalk;
use crate::chat::slash::{CLEAR, CLEAR_BUSY, Work};
use crate::hub::live::AgentSetting;
use clerse_protocol::SessionElsewhere;
use lost::Of;

pub(super) const CONNECTED: &str = "connected";

pub(super) const READY: &str = "ready — ? for keys";

pub(super) const READING: &str = "reading the chats again…";

const CANNOT_TELL: &str = "Clerse can't tell whether this arrived. Look before you send it again.";

const STUCK: &str = "clerse-daemon does not answer — what you do waits for it";

impl Model {
    pub fn on_stuck(&mut self, on: bool) {
        if on {
            self.notice(STUCK.into());
        } else if self.status == STUCK {
            self.status.clear();
        }
    }

    pub fn on_connected(&mut self) -> Vec<Call> {
        self.connected = true;
        self.subscribed = None;
        self.unreachable = None;
        self.unreachable_when_late = None;
        self.pressed = None;
        if self.closed.is_none() {
            self.status = CONNECTED.into();
        }
        let mut calls = vec![
            Call::ProjectList {},
            Call::SettingsGet {
                scope: "global".into(),
                key: "model".into(),
            },
            Call::AccountList {},
            Call::SettingsGet {
                scope: "global".into(),
                key: FIGURES.into(),
            },
            Call::SettingsGet {
                scope: "global".into(),
                key: AGENT_TALK.into(),
            },
            Call::AgentWaiting {},
            Call::MessageWaiting {},
            Call::ScheduleList {},
        ];
        calls.extend(self.start_call());
        calls.extend(self.folder_asks_again());
        calls.extend(self.checks_again());
        if self.view == View::Menu {
            calls.push(Call::CollectionList {});
            calls.push(Call::SettingsGet {
                scope: "global".into(),
                key: MENU_SETTINGS[0].into(),
            });
            calls.push(Call::AllowRuleList {});
            calls.push(Call::FolderList {});
            calls.push(Call::SettingsGet {
                scope: "global".into(),
                key: ON_TIMEOUT.into(),
            });
            calls.push(Call::SettingsGet {
                scope: "global".into(),
                key: QUESTIONS_WAIT.into(),
            });
            calls.push(Call::UsageLimits {});
            calls.push(Call::UsageCost {
                days: 30,
                tz: self.tz.0.iana_name().map(str::to_owned),
                tz_offset_min: self.tz_offset_min(),
            });
        }
        for call in self.lists_of_lost() {
            if !calls.contains(&call) {
                calls.push(call);
            }
        }
        match self.updates.are_numbered() {
            true => self.numbered(calls),
            false => calls,
        }
    }

    pub fn unreachable(&self) -> Option<&NoDaemon> {
        self.unreachable.as_ref()
    }

    pub fn on_unreachable(&mut self, mut no: NoDaemon) {
        if self.closed.is_some() {
            self.unreachable_when_late = (!self.is_of_this_machine()).then_some(no);
            return;
        }
        if let Some(press) = self.pressed {
            no.pressed(press);
        }
        let why = no.why();
        if self.status != why {
            self.set_error(why);
        }
        self.unreachable = Some(no);
    }

    pub fn on_closed(&mut self, why: &str) {
        self.closes(why);
        self.in_flight_ends(&[]);
    }

    pub(crate) fn closes(&mut self, why: &str) {
        self.connected = false;
        self.closed = Some(why.into());
        self.unreachable_when_late = None;
        self.elsewhere.forget_asked();
        self.resume.connection_lost();
        if self.wipes_are_open() {
            self.updates.drops_canvas();
        }
        self.updates.closes();
        self.on_stuck(false);
        self.lost_said.clear();
        self.not_arrived.clear();
        if let (Some(own), Some(stored)) = (&self.layout, &self.layout_stored) {
            self.layout_refused |= own.sections != stored.sections;
        }
        self.layout_old = self.layout.is_some();
        self.describing.clear();
        self.menu_list_pending = false;
        self.remotes.connection_lost();
        self.canvas.grows_old();
        self.copy_cards.connection_lost();
        self.chats_asked.clear();
        self.schedules_grow_old();
        if !self.updates.can_go_on(self.project) {
            self.forget_asked();
        }
        self.shells.output_not_read();
        self.outputs.forget_asked();
        for lost in self.lost_answers.values_mut() {
            lost.agent_asked = false;
        }
        self.heard.clear();
        self.listed.clear();
        self.lists_again.clear();
        self.lists_failed.clear();
        self.docked_turns_lost();
    }

    pub(crate) fn in_flight_ends(&mut self, still: &[(u64, &Call)]) {
        let goes_on = |is: fn(&Call) -> bool| still.iter().any(|(_, call)| is(call));
        match goes_on(|c| matches!(c, Call::ChatWipe { .. } | Call::ChatUnwipe { .. })) {
            true => self.wipe_reads_lost(),
            false => self.wipes_lost(),
        }
        if !goes_on(|c| matches!(c, Call::ProjectAdd { .. } | Call::ProjectCreate { .. })) {
            self.menu.adding.clear();
        }
        self.undo.drop_in_flight_but(still);
        if !goes_on(|c| turn_from(c).is_some()) {
            self.turns_out.clear();
        }
        if !goes_on(|c| matches!(c, Call::AsideAsk { .. })) {
            self.asks_out.clear();
        }
        if (self.surface()).is_some_and(|s| self.undo.unsettled(s)) {
            self.shell_ask = None;
        }
        if !goes_on(|c| matches!(c, Call::BranchCreate { .. })) {
            self.first_message_back();
        }
        if !goes_on(|c| matches!(c, Call::ChatSetMode { .. })) {
            self.modes_lost();
        }
        self.schedules_in_flight_end(still);
    }

    pub fn on_late(&mut self) {
        match self.closed.take() {
            Some(why) if !self.connected => {
                let found = self.unreachable_when_late.take();
                self.closes(&why);
                self.goes_away(&why);
                if let Some(no) = found {
                    self.on_unreachable(no);
                }
            }
            Some(_) => self.status = READING.into(),
            None => {}
        }
    }

    pub fn on_disconnected(&mut self, why: &str) {
        self.on_closed(why);
        self.goes_away(why);
    }

    fn goes_away(&mut self, why: &str) {
        self.closed = None;
        self.status = format!("daemon disconnected ({why}); reconnecting…");
        let unsent = self.menu.held_answers();
        self.answered_elsewhere.clear();
        for req in std::mem::take(&mut self.permissions) {
            self.card_away(&req);
        }
        if let Some(unsent) = unsent {
            self.notice(format!("connection lost — not sent: {unsent}"));
        }
        self.keep_answers_so_far();
        self.reset_question();
        self.picked_card = None;
        (self.answers_kept).retain(|id, _| self.lost_answers.contains_key(id));
        let activity = std::mem::take(&mut self.activity);
        if self.updates.common().is_some() {
            self.updates.activity = activity;
        }
        self.leave_modal();
        self.shell_ask = None;
        self.drop_folder_asks();
        self.folder_waits.clear();
        self.inboxes.asking.clear();
        self.copies.daemon_left();
    }

    fn set_allow_rules(&mut self, rules: Vec<clerse_protocol::AllowRule>) {
        menu_live::rules_changed(&mut self.menu, &self.allow_rules, &rules);
        self.allow_rules = rules;
    }

    pub fn is_away(&self) -> bool {
        !self.connected && self.closed.is_none()
    }

    fn reloaded(&mut self) {
        let was_closed = self.closed.take().is_some();
        if self.status == READING {
            self.status.clear();
        }
        if was_closed && !self.not_arrived.is_empty() {
            self.say_not_arrived();
        }
    }

    pub fn batch_tokens(&mut self, calls: &[Call]) -> Vec<Option<Token>> {
        self.sending(calls);
        for c in calls {
            if let Call::AsideAsk {
                node_id,
                view_id,
                formula: None,
                ..
            } = c
            {
                self.asks_out.push(TurnOut {
                    from: *node_id,
                    view: *view_id,
                    card: view_id.and_then(|v| self.figure_card(v)),
                    stood: None,
                    newest: self.asides.iter().map(|a| a.id).max().unwrap_or(0),
                    request: 0,
                });
            }
            let Some(from) = turn_from(c) else { continue };
            let stood = matches!(c, Call::TurnResend { .. }).then(|| self.standing(from));
            let newest = self.nodes.iter().map(|n| n.id).max().unwrap_or(from);
            self.turns_out.push(TurnOut {
                from,
                view: None,
                card: None,
                stood,
                newest,
                request: 0,
            });
        }
        let (tokens, left) = self.undo.tokens_for(calls);
        for t in left {
            self.undo.skipped(t);
        }
        tokens
    }

    fn turn_answered(&mut self, call: &Call) -> Option<TurnOut> {
        let (out, from, view) = match call {
            Call::AsideAsk {
                formula: Some(_), ..
            } => return None,
            Call::AsideAsk {
                node_id, view_id, ..
            } => (&mut self.asks_out, *node_id, *view_id),
            _ => (&mut self.turns_out, turn_from(call)?, None),
        };
        let i = (out.iter()).position(|o| o.from == from && o.view == view)?;
        Some(out.remove(i))
    }

    pub fn on_sent(&mut self, req: u64, token: Option<Token>) {
        if let Some(t) = token {
            self.undo.wrote(req, t);
        }
    }

    /// The socket closed with request `req` in flight: `call` may or may not have been done. What
    /// becomes of each kind: ADR 0036, from "Values set without a daemon" on.
    pub fn on_lost(&mut self, req: u64, call: &Call) {
        self.not_answered_read(call);
        let entry = self.undo.entry_of(req);
        if self.goes_again(call, entry) {
            self.undo.goes_again(req);
            return self.set_again(call, entry);
        }
        self.undo.lost(req);
        self.wipe_over(call);
        if !self.figure_not_stored(call) {
            self.lost_click(call, true);
        }
        self.other_text_lost(call);
        self.formula_lost(call);
        self.path_back(call);
        match self.turn_answered(call) {
            Some(out) => (self.lost_sends).push((
                TurnOut {
                    request: req,
                    ..out
                },
                call.clone(),
            )),
            None => self.on_send_failed(call),
        }
        self.lost_answer_written(call);
    }

    pub fn on_never_written(&mut self, req: u64, call: &Call) {
        if self.never_there(req, call) {
            self.lost_click(call, false);
        }
    }

    pub(crate) fn did_not_arrive(&mut self, req: u64, call: &Call) -> Vec<Call> {
        if self.never_there(req, call) {
            self.click_did_not_arrive(call);
        }
        self.answered_all(call, false, vec![])
    }

    pub(crate) fn cannot_tell(&mut self, req: u64, call: &Call, is_click: bool) -> Vec<Call> {
        let lists = self.lists_that_tell(call);
        let mut next = match call {
            _ if is_click => {
                self.on_lost(req, call);
                self.answered_all(call, false, vec![])
            }
            Call::CanvasSet { project_id, .. } if Some(*project_id) == self.project => {
                self.undo.answered(req, true);
                self.read_layout_again()
            }
            _ => {
                let e = RpcError::new(ErrorCode::Unsure, CANNOT_TELL);
                self.on_answer(req, call, Err(e))
            }
        };
        next.extend(lists);
        next
    }

    fn never_there(&mut self, req: u64, call: &Call) -> bool {
        self.not_answered_read(call);
        let entry = self.undo.entry_of(req);
        if self.goes_again(call, entry) {
            self.undo.goes_again(req);
            self.set_again(call, entry);
            return false;
        }
        self.undo.never_written(req);
        self.other_text_never_sent(call);
        self.refused.push(call.clone());
        self.formula_lost(call);
        let out = self.turn_answered(call);
        self.path_back(call);
        self.project_name_back(call);
        self.send_failed(call, out);
        !self.figure_not_stored(call)
    }

    pub(super) fn settle_lost_sends(&mut self, project: ProjectId) {
        for (out, call) in std::mem::take(&mut self.lost_sends) {
            let open = Some(project) == self.project;
            let nodes = match open {
                true => &self.nodes[..],
                false => self.menu_nodes.get(&project).map_or(&[][..], Vec::as_slice),
            };
            let from = nodes.iter().any(|n| n.id == out.from);
            if !from || matches!(call, Call::AsideAsk { .. }) {
                self.lost_sends.push((out, call));
                continue;
            }
            let Some(message) = nodes.iter().find(|n| out.made(n)).cloned() else {
                if let Call::TurnResend { prompt: None, .. } = call {
                    self.not_done("ask again", true);
                }
                self.on_send_failed(&call);
                continue;
            };
            let reply = (nodes.iter()).find(|n| n.parent_id == Some(message.id));
            let reply = reply.filter(|_| open).map(|n| n.id);
            if let Call::TurnResend { prompt, .. } = &call {
                self.replaced_turn(&message, out.stood.unwrap_or(out.from), prompt.is_some());
            }
            if let Some(reply) = reply {
                self.turn_started(reply);
            }
        }
    }

    pub(super) fn settle_lost_asks(&mut self) {
        for (out, call) in std::mem::take(&mut self.lost_sends) {
            let Call::AsideAsk {
                node_id,
                prompt,
                view_id,
                formula: _,
            } = &call
            else {
                self.lost_sends.push((out, call));
                continue;
            };
            let not_placed = view_id.is_some() && out.card.is_none() && !self.views_read();
            if self.index_of(*node_id).is_none() || not_placed {
                self.lost_sends.push((out, call));
                continue;
            }
            let there = self.asides.iter().find(|a| {
                a.id > out.newest
                    && a.node_id == Some(*node_id)
                    && a.view_id == *view_id
                    && a.question.trim() == prompt.trim()
            });
            match there.map(|a| a.id) {
                None => self.send_failed(&call, Some(out)),
                Some(id) if view_id.is_some() && !self.figure_answers.contains_key(&id) => {
                    self.figure_asks.entry(id).or_default();
                }
                Some(_) => {}
            }
        }
    }

    pub fn on_unwritten(&mut self, call: &Call, token: Option<Token>) -> bool {
        self.not_answered_read(call);
        let entry = token.and_then(|t| self.undo.entry_waiting(t));
        if self.goes_again(call, entry) {
            if let Some(t) = token {
                self.undo.waits_again(t);
            }
            self.set_again(call, entry);
            return true;
        }
        if let Some(t) = token {
            self.undo.unwritten(t);
        }
        self.other_text_never_sent(call);
        self.formula_answered(call);
        let out = self.turn_answered(call);
        self.path_back(call);
        self.project_name_back(call);
        self.send_failed(call, out);
        self.figure_not_stored(call);
        false
    }

    pub fn on_send_failed(&mut self, call: &Call) {
        self.send_failed(call, None);
    }

    fn call_failed(&mut self, call: &Call, out: Option<TurnOut>) {
        self.hub_refused(call);
        self.set_refused(call);
        self.other_text_refused(call);
        self.figure_refused(call);
        self.send_failed(call, out);
    }

    fn send_failed(&mut self, call: &Call, out: Option<TurnOut>) {
        if let Some(node) = turn_from(call) {
            self.canvas_not_sent_in(canvas::SentBy::Turn(node));
        }
        match call {
            Call::TurnSend {
                node_id, prompt, ..
            } if self.unanswer(*node_id, prompt) => {}
            Call::TurnSend {
                node_id,
                prompt,
                attachments,
                ..
            } => self.returned.push((
                *node_id,
                Message {
                    text: prompt.clone(),
                    files: attachments.clone(),
                },
            )),
            Call::AsideAsk {
                formula: Some(_), ..
            } => {}
            Call::AsideAsk {
                node_id,
                prompt,
                view_id,
                ..
            } => {
                let card = out.and_then(|o| o.card);
                let card = card.or_else(|| self.figure_card((*view_id)?));
                self.refused_asks.push((*node_id, card, prompt.clone()));
            }
            Call::TurnResend {
                node_id,
                prompt: Some(prompt),
                ..
            } if self.resend.is_some()
                || self.desc_armed.is_some()
                || !self.prompt.text.is_empty()
                || !(self.live_selected()).is_some_and(|s| self.same_window(s, *node_id)) =>
            {
                self.returned.push((*node_id, prompt.as_str().into()));
            }
            Call::TurnResend {
                node_id,
                prompt: Some(prompt),
                ..
            } => {
                self.prompt.set(prompt);
                self.resend = Some(*node_id);
                self.enter_mode(Mode::Insert);
            }
            Call::ReplyUpdate {
                node_id,
                display_text: Some(text),
                ..
            } => {
                if self.shown_edit_over(*node_id, text) {
                    self.shown_edits_back.push((*node_id, text.clone()));
                }
            }
            Call::BranchCreate { .. } => {
                if !self.new_refused(call) {
                    let of = self.first_message.as_ref().map(|m| m.project);
                    self.first_message_back();
                    if of.is_some() && of != self.project {
                        self.say_words_back(of);
                    }
                }
                self.first_mode_moves();
            }
            Call::ChatSetMode { node_id, .. } => self.mode_not_set(*node_id),
            Call::ChatClear { node_id } => self.returned.push((*node_id, CLEAR.into())),
            Call::ChatWipe { .. } | Call::ChatUnwipe { .. } => self.wipe_back(call),
            Call::SessionOpen { .. } | Call::CanvasShow { .. } => self.session_refused(call),
            Call::FolderGet { path, driver, .. } => self.drop_folder_ask(path.as_deref(), *driver),
            Call::FolderAnswer { path, driver, .. } => {
                self.folder_answer_failed(path.as_deref(), *driver);
            }
            Call::PermissionRespond {
                request_id,
                message,
                ..
            } => {
                self.keep_lost_answer(call);
                self.not_answered(request_id, message.as_deref());
            }
            Call::AttachmentGet { id } => self.fetched.push((*id, Fetched::Lost)),
            Call::ProjectAdd { .. } | Call::ProjectCreate { .. } => {
                menu_live::add_answered(&mut self.menu, call);
            }
            Call::ProjectUpdate {
                project_id,
                rules_go: Some(_),
                ..
            } => menu_live::rules_answered(&mut self.menu, *project_id),
            Call::SettingsSet { .. } => {
                if let Some(setting) = AgentSetting::set_by(call) {
                    menu_live::agent_setting_answered(&mut self.menu, setting);
                }
            }
            Call::AccountAdd { .. } => {
                let why = "No answer from the daemon. Try again.".to_string();
                menu_live::account_answered(&mut self.menu, call, Some(why));
            }
            Call::AccountUpdate {
                account_id,
                name: Some(name),
                ..
            } => menu_live::rename_refused(&mut self.menu, &self.accounts, *account_id, name),
            Call::ViewUpdate {
                view_id,
                item: Some(item),
                ..
            } => self.not_saved(*view_id, item.text.as_deref().unwrap_or_default()),
            Call::ViewCreate { .. } | Call::AsideBranch { .. } => {
                self.new_refused(call);
            }
            Call::ChatUpdate {
                node_id,
                description: Some(text),
                ..
            } => self.about_not_saved(*node_id, text),
            _ => {}
        }
    }

    fn agent_setting_read(&mut self, setting: AgentSetting) {
        if !self.agent_settings.has(setting) {
            self.agent_settings.put(setting);
            menu_live::agent_setting_changed(&mut self.menu, setting);
        }
    }

    fn first_message_back(&mut self) {
        self.first_returned.extend(self.first_message.take());
        self.first_returned_to_box();
    }

    pub(super) fn first_returned_to_box(&mut self) {
        if self.desc_armed.is_some() {
            return;
        }
        let here = |m: &mut picked_mode::FirstMessage| Some(m.project) == self.project;
        let back: Vec<_> = self.first_returned.extract_if(.., here).collect();
        for m in back {
            self.prompt
                .set(&Message::in_front(&m.prompt, &self.prompt.text));
            self.attachments.splice(0..0, m.attachments);
        }
    }

    pub fn open_project(&mut self, id: ProjectId) -> Vec<Call> {
        if self.project != Some(id) {
            self.leave_wipes();
            self.coming.leave();
            self.status.clear();
            self.updates.drops_copy(id);
            if let Some(old) = self.project {
                let as_copy = self.nodes_of == Some(old);
                self.updates.leaves_canvas(old, as_copy);
                if self.nodes_of == Some(old) {
                    self.menu_nodes.insert(old, std::mem::take(&mut self.nodes));
                }
                if let Some(s) = self.selected {
                    self.left_selection.insert(old, s);
                }
            }
            self.nodes.clear();
            self.nodes_of = None;
            self.asides.clear();
            self.fixes.leave_canvas();
            self.leave_docked_cards();
            let of_the_open =
                |c: &Call| matches!(c, Call::ViewList { .. } | Call::AsideList { .. });
            self.listed.retain(|c| !of_the_open(c));
            self.views_made.clear();
            self.plans.clear();
            self.context.clear();
            self.modes.clear();
            self.remotes = Default::default();
            self.daemon_windows.clear();
            self.commands.clear();
            self.commands_asked.clear();
            self.commands_rev = self.commands_rev.wrapping_add(1);
            self.layout = None;
            self.layout_stored = None;
            self.layout_refused = false;
            self.layout_derived.clear();
            self.left_popup = None;
            self.depth.clear();
            self.selected = None;
            self.followed = None;
            self.agents.clear();
            self.shells.clear();
            self.shell_ask = None;
            self.agent_chats = Default::default();
            self.heard.clear();
            self.modes_asked.clear();
            self.repos.leave_canvas();
            self.copies.leave_canvas();
            self.copy_cards.leave_canvas();
        }
        self.canvas.grows_old();
        self.ask_for_wipes_again();
        self.chats_asked.clear();
        self.select_after_load = None;
        self.opened_at_chat = false;
        self.project = Some(id);
        self.subscribed = Some(id);
        self.layout_old = self.layout.is_some();
        if self.oldest_request().is_some() {
            self.enter_modal();
        } else {
            self.leave_modal();
        }
        if self.updates.are_numbered() {
            return self.hears_canvas(id);
        }
        vec![
            Call::EventsSubscribe { project_id: id },
            Call::CanvasChats { project_id: id },
            Call::NodeList { project_id: id },
            Call::AsideList { project_id: id },
            Call::ViewList { project_id: id },
            Call::CanvasGet { project_id: id },
            Call::RepoList { project_id: id },
            Call::CopyList { project_id: id },
        ]
    }

    pub(super) fn load_others(&mut self, cur: Option<ProjectId>) -> Vec<Call> {
        let ids: Vec<ProjectId> = self.projects.iter().map(|p| p.id).collect();
        self.menu_nodes.retain(|id, _| ids.contains(id));
        self.menu_agents.retain(|id, _| ids.contains(id));
        ids.into_iter()
            .filter(|&id| Some(id) != cur)
            .map(|id| self.catches_up_copy(id))
            .collect()
    }

    fn put_project(&mut self, project: &Project) {
        match self.projects.iter_mut().find(|p| p.id == project.id) {
            Some(p) => *p = project.clone(),
            None => self.projects.push(project.clone()),
        }
    }

    fn hub_add(&mut self, call: &Call) -> Option<menu_live::Adding> {
        let before = menu_live::add_answered(&mut self.menu, call);
        before.filter(|_| self.view == View::Menu)
    }

    pub fn on_answer(
        &mut self,
        req: u64,
        call: &Call,
        result: Result<Value, RpcError>,
    ) -> Vec<Call> {
        let result = readable(call, result);
        let refused = result.is_err()
            && !self.after_another_window(call, &result)
            && super::notes::card_changed(call, &result).is_none();
        let carried = self.undo.answered(req, refused);
        let ok = result.is_ok();
        let next = self.respond(call, result, carried);
        self.answered_all(call, ok, next)
    }

    pub fn take_refused(&mut self) -> Vec<Call> {
        std::mem::take(&mut self.refused)
    }

    pub(super) fn answered_all(&mut self, call: &Call, ok: bool, mut next: Vec<Call>) -> Vec<Call> {
        if !ok {
            self.refused.push(call.clone());
        }
        self.settle_wipes();
        self.go_on_wiping();
        if ok {
            self.settle_lost_steps(call);
            self.settle_asks_after_cards(call);
            self.tell_lost_clicks(call);
            self.settle_lost_answers();
        }
        self.go_to_opened_session();
        next.append(&mut self.view_calls);
        next
    }

    fn settle_asks_after_cards(&mut self, call: &Call) {
        if let Call::ViewList { project_id } = call
            && let list = (Call::AsideList {
                project_id: *project_id,
            })
            && self.listed.contains(&list)
        {
            self.settle_lost_asks();
        }
    }

    fn settle_lost_steps(&mut self, call: &Call) {
        if !matches!(
            call,
            Call::NodeList { .. }
                | Call::ViewList { .. }
                | Call::AsideList { .. }
                | Call::CollectionList {}
                | Call::AgentWaiting {}
                | Call::EventsSubscribe { .. }
        ) {
            return;
        }
        if let Some(i) = self.lists_again.iter().position(|c| c == call) {
            self.lists_again.remove(i);
            self.status.clear();
        }
        self.lists_failed.retain(|c| c != call);
        if let Call::ViewList { project_id } | Call::AsideList { project_id } = call
            && Some(*project_id) != self.project
        {
            return;
        }
        if !self.listed.contains(call) {
            self.listed.push(call.clone());
        }
        let listed = |c: Call| self.listed.contains(&c);
        let node_there = |s: Surface, id: NodeId| {
            let here = (self.project.into_iter()).map(|p| (p, &self.nodes));
            let mut lists = here.chain(self.menu_nodes.iter().map(|(p, nodes)| (*p, nodes)));
            let nodes = |p| listed(Call::NodeList { project_id: p });
            if lists.any(|(p, list)| nodes(p) && list.iter().any(|n| n.id == id)) {
                return Some(true);
            }
            let all = match s {
                Surface::Canvas(p) => nodes(p),
                Surface::Hub => self.projects.iter().all(|p| nodes(p.id)),
            };
            all.then_some(false)
        };
        let mut undo = std::mem::take(&mut self.undo);
        undo.settle_lost(|s, thing| match thing {
            Listed::Node(id) => node_there(s, id),
            Listed::Collection(_) => listed(Call::CollectionList {}).then(|| self.holds(thing)),
            Listed::View(_) | Listed::Aside(_) => {
                let open = (self.project).filter(|&p| s == Surface::Canvas(p))?;
                listed(thing.list(open)).then(|| self.holds(thing))
            }
        });
        self.undo = undo;
    }

    pub fn on_response(&mut self, call: &Call, result: Result<Value, RpcError>) -> Vec<Call> {
        let result = readable(call, result);
        let refused = result.is_err()
            && !self.after_another_window(call, &result)
            && super::notes::card_changed(call, &result).is_none();
        let carried = self.undo.answered_unsent(call, refused);
        let ok = result.is_ok();
        let next = self.respond(call, result, carried);
        self.answered_all(call, ok, next)
    }

    pub fn on_nodes(&mut self, req: u64, call: &Call, nodes: Vec<Node>) -> Vec<Call> {
        let Call::NodeList { project_id } = call else {
            return vec![];
        };
        self.undo.answered(req, false);
        let next = self.list_nodes(*project_id, nodes);
        self.answered_all(call, true, next)
    }

    pub(super) fn list_nodes(&mut self, project_id: ProjectId, nodes: Vec<Node>) -> Vec<Call> {
        let first = !self.listed.contains(&Call::NodeList { project_id });
        if first {
            self.activity.remove(&project_id);
        }
        let listed: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
        self.nodes_go(Some(project_id), |n| !listed.contains(&n.id));
        let listed = |of: &Of| matches!(of, Of::Chat(id, _) if listed.contains(id));
        if Some(project_id) != self.project {
            self.menu_nodes.insert(project_id, nodes);
            self.nodes_listed(project_id);
            self.senders_listed(project_id);
            self.heard_of(listed);
            self.settle_lost_sends(project_id);
            self.read_agents(project_id);
            return self.ask_which_helpers_run_on(project_id);
        }
        self.reloaded();
        let opened = self.nodes_of != Some(project_id);
        let mut calls = match first && !opened {
            true => self.context_of_ended(&nodes),
            false => vec![],
        };
        self.menu_nodes.remove(&project_id);
        self.nodes = nodes;
        self.nodes_of = Some(project_id);
        self.nodes_listed(project_id);
        self.senders_listed(project_id);
        self.heard_of(listed);
        self.reorder();
        self.follow_missed_wipes();
        self.settle_left_repos();
        if opened {
            calls.extend(self.context_of_windows(|_| true));
        }
        self.settle_lost_sends(project_id);
        self.first_mode_moves();
        if self.first_message.is_none() {
            self.first_message_back();
        }
        self.read_agents(project_id);
        if let Some(n) = self.select_after_load.take() {
            self.opened_at_chat = true;
            calls.extend(self.open_node(n));
            self.show_front();
        }
        if self.selected_index().is_none() {
            let left = self.project.and_then(|p| self.left_selection.get(&p));
            self.select_shown(left.copied());
        }
        calls.extend(self.plan_calls(|_| true));
        calls.extend(self.abouts_again());
        calls.extend(self.ask_which_helpers_run_here());
        calls
    }

    fn context_of_ended(&self, nodes: &[Node]) -> Vec<Call> {
        let over = |n: &Node| n.role == Role::Assistant && n.status != NodeStatus::Streaming;
        let known: HashSet<NodeId> = (self.nodes.iter().filter(|n| over(n)))
            .map(|n| n.id)
            .collect();
        (nodes.iter())
            .filter(|n| over(n) && !known.contains(&n.id))
            .map(|n| Call::ContextUsage { node_id: n.id })
            .collect()
    }

    pub(super) fn context_of_windows(&self, headed_by: impl Fn(NodeId) -> bool) -> Vec<Call> {
        let over = |n: &&Node| n.role == Role::Assistant && n.status != NodeStatus::Streaming;
        let mut asked = HashSet::new();
        let windows = crate::derive::threads(&self.nodes);
        for t in windows.into_iter().filter(|t| headed_by(t.head)) {
            let from = t.from.and_then(|id| self.index_of(id));
            let mut above = std::iter::successors(from.map(|i| &self.nodes[i]), |n| {
                Some(&self.nodes[self.index_of(n.parent_id?)?])
            });
            let own = || t.nodes.iter().rev().map(|&i| &self.nodes[i]).filter(over);
            asked.extend(own().next().map(|n| n.id));
            asked.extend(own().find(|n| n.status == NodeStatus::Done).map(|n| n.id));
            asked.extend(above.find(over).map(|n| n.id));
        }
        let mut asked: Vec<_> = asked.into_iter().collect();
        asked.sort_unstable();
        (asked.into_iter())
            .map(|node_id| Call::ContextUsage { node_id })
            .collect()
    }

    fn respond(
        &mut self,
        call: &Call,
        result: Result<Value, RpcError>,
        carried: Option<crate::undo::Carried>,
    ) -> Vec<Call> {
        if matches!(call, Call::EventsResume { .. }) {
            return self.resumed(call, result);
        }
        if let Call::SessionElsewhere { node_id } = call {
            let said = result.map(serde_json::from_value::<SessionElsewhere>);
            let open = matches!(said, Ok(Ok(SessionElsewhere { open: true })));
            self.elsewhere.answered(*node_id, open);
            return vec![];
        }
        if let Call::SessionList { project_id } = call {
            self.sessions_answered(*project_id, result);
            return vec![];
        }
        if let Some(calls) = self.chat_answered(call, &result) {
            return calls;
        }
        let after_removal = self.removal_answered(call, &result);
        if !after_removal.is_empty() {
            return after_removal;
        }
        if let Some(calls) = self.inbox_answered(call, &result) {
            return calls;
        }
        if let Some(calls) = self.schedule_answered(call, &result) {
            return calls;
        }
        if let Some(calls) = self.remote_answered(call, &result) {
            return calls;
        }
        if let Some(calls) = self.copy_answered(call, &result) {
            return calls;
        }
        if let Some(calls) = self.docked_card_refused(call, &result) {
            return calls;
        }
        if matches!(call, Call::CanvasGet { .. }) {
            self.read_for_wipe(call);
        }
        if result.is_err() && matches!(call, Call::WipeList {}) && self.wipes_tell_nothing() {
            return vec![];
        }
        if let Err(e) = &result
            && self.wipe_refused(call, e)
        {
            return vec![];
        }
        let turn = self.turn_answered(call);
        self.formula_answered(call);
        let step = (carried.as_ref()).is_some_and(|k| k.kind == crate::undo::Kind::Step);
        let after_another = self.after_another_window(call, &result);
        if result.is_ok() || after_another {
            self.local_steps
                .extend(carried.as_ref().and_then(|k| k.local.clone()));
        }
        if after_another {
            return self.read_layout_again();
        }
        if let Some(calls) = self.card_refused(call, &result, carried.as_ref()) {
            return calls;
        }
        let refused = self.undo.take_refused();
        if step && matches!(&result, Err(e) if e.code == ErrorCode::NotFound) {
            if let Some(what) = refused {
                self.status = format!("cannot {what}: it is gone");
            }
            return vec![];
        }
        if result.is_err()
            && self.takes_a_chat_for_a_branch(call)
            && let Some(what) = refused
        {
            self.status = format!("cannot {what}: {}", super::chats::NOW_A_CHAT);
            return vec![];
        }
        let value = match result {
            Ok(v) => v,
            Err(e)
                if matches!(call, Call::AccountAdd { .. })
                    && menu_live::account_answered(
                        &mut self.menu,
                        call,
                        Some(e.message.clone()),
                    ) =>
            {
                return vec![];
            }
            Err(e)
                if let Call::ProjectUpdate {
                    project_id,
                    rules_go: Some(_),
                    ..
                } = call
                    && menu_live::rules_refused(&mut self.menu, *project_id, &e.message) =>
            {
                return vec![];
            }
            Err(e)
                if let Some(setting) = AgentSetting::set_by(call)
                    && menu_live::agent_setting_refused(&mut self.menu, setting, &e.message) =>
            {
                return vec![];
            }
            Err(e) if matches!(call, Call::ShellOutput { .. }) => {
                if let Call::ShellOutput { shell_id, .. } = call {
                    self.shells.output_answer(*shell_id, Err(e.message));
                }
                return vec![];
            }
            Err(e) if matches!(call, Call::ChatDescribe { .. }) => {
                if let Call::ChatDescribe { node_id } = call {
                    self.describe_refused(*node_id, &e);
                }
                return vec![];
            }
            Err(_)
                if matches!(
                    call,
                    Call::UsageRefresh { .. }
                        | Call::ContextRefresh { .. }
                        | Call::ToolOutput { .. }
                ) =>
            {
                return vec![];
            }
            Err(e) if let Call::AttachmentGet { id } = call => {
                let got = match e.code {
                    ErrorCode::NotFound => Fetched::Gone,
                    _ => Fetched::Refused,
                };
                self.fetched.push((*id, got));
                return vec![];
            }
            Err(e) if let Call::SessionLine { node_id } = call => {
                self.session_lines.push((*node_id, Err(e.message)));
                return vec![];
            }
            Err(e)
                if e.code == ErrorCode::Busy
                    && let Call::ChatClear { node_id } = call =>
            {
                let runs = self.still_works(*node_id, Work::Reply);
                let said = Said {
                    words: CLEAR_BUSY.into(),
                    until_over: runs.then_some((*node_id, Work::Reply)),
                };
                self.clear_busy = Some((*node_id, said));
                self.on_send_failed(call);
                return vec![];
            }
            Err(e)
                if e.code == ErrorCode::WentOn
                    && let Call::TurnSend {
                        node_id,
                        prompt: text,
                        attachments: files,
                        ..
                    } = call =>
            {
                let (text, files) = (text.clone(), files.clone());
                self.went_on.push((*node_id, Message { text, files }));
                return vec![];
            }
            Err(e)
                if e.code == ErrorCode::FolderQuestion
                    && let Some(calls) = self.keep_for_folder(call, &e) =>
            {
                self.new_refused(call);
                return calls;
            }
            Err(e) if let Some(look) = self.repo_missing(call, &e) => {
                self.call_failed(call, turn);
                return look;
            }
            Err(e) if e.code == ErrorCode::CanvasFull => {
                self.call_failed(call, turn);
                self.canvas_full(call, &e.message);
                return vec![];
            }
            Err(_) if matches!(call, Call::CanvasShow { .. }) && !self.resume.brings_back(call) => {
                return vec![];
            }
            Err(e) => {
                if let Call::CanvasGet { project_id } = call {
                    self.start_loaded(*project_id);
                }
                let start = self.start_call().as_ref() == Some(call);
                if start {
                    self.start_refused();
                }
                let hub = matches!(call, Call::ProjectAdd { .. }) && self.hub_add(call).is_some();
                match call {
                    Call::ChatSetMode { node_id, .. } if self.turn_waits(*node_id) => self.notice(
                        format!("not sent: the mode could not be set ({})", e.message),
                    ),
                    Call::PermissionRespond { request_id, .. }
                        if e.code == ErrorCode::NotFound
                            && self.answered_elsewhere.remove(request_id) => {}
                    _ => self.refused(call, &e),
                }
                self.call_failed(call, turn);
                match call {
                    Call::NodeList { .. }
                    | Call::ViewList { .. }
                    | Call::AsideList { .. }
                    | Call::AgentWaiting {}
                        if e.code == ErrorCode::Internal && !self.lists_again.contains(call) =>
                    {
                        self.lists_again.push(call.clone());
                        return vec![call.clone()];
                    }
                    Call::NodeList { .. }
                    | Call::ViewList { .. }
                    | Call::AsideList { .. }
                    | Call::CollectionList {}
                        if !self.lists_failed.contains(call) =>
                    {
                        self.lists_failed.push(call.clone());
                    }
                    Call::AgentNodes { agent_id } if e.code == ErrorCode::NotFound => {
                        self.settle_agent_answers(*agent_id, &[], true);
                    }
                    Call::PermissionRespond { request_id, .. } if e.code == ErrorCode::NotFound => {
                        self.drop_permission(request_id);
                    }
                    Call::ProjectAdd { .. } if hub => {}
                    Call::ProjectAdd { .. } if start => return self.menu_refresh(),
                    Call::ProjectAdd { path, .. } => {
                        self.path_input.set(path);
                        self.enter_mode(Mode::AddProject);
                    }
                    Call::CollectionAdd { name } => {
                        let shows = self.view == View::Menu;
                        menu_live::name_refused(&mut self.menu, Editing::Collection, name, shows);
                    }
                    Call::ProjectCreate { .. } => {
                        menu_live::add_answered(&mut self.menu, call);
                        self.project_name_back(call);
                    }
                    Call::ChatUpdate {
                        node_id,
                        title: Some(name),
                        tab_named,
                        by: clerse_protocol::Author::Owner,
                        ..
                    } if !step && !name.is_empty() && e.code != ErrorCode::NotFound => {
                        let tab = *tab_named == Some(true);
                        self.names_back.push((*node_id, tab, name.clone()));
                    }
                    _ => {}
                }
                return vec![];
            }
        };
        self.set_answered(call);
        match call {
            Call::ProjectList { .. } => {
                self.projects = parse(value).unwrap_or_default();
                self.heard_of(|of| matches!(of, Of::Canvas(..)));
                self.loaded = true;
                let keep = self
                    .project
                    .filter(|id| self.projects.iter().any(|p| p.id == *id));
                let for_menu = std::mem::take(&mut self.menu_list_pending);
                if self.start_call().is_some() {
                    let menu = for_menu || self.view == View::Menu;
                    return if menu { self.load_others(None) } else { vec![] };
                }
                if for_menu && let Some(cur) = keep.filter(|_| keep == self.subscribed) {
                    return self.load_others(Some(cur));
                }
                let launch = self
                    .projects
                    .iter()
                    .find(|p| p.state.is_active())
                    .or(self.projects.first())
                    .map(|p| p.id);
                match keep.or(launch) {
                    Some(id) => {
                        if self.closed.is_none() && self.status == CONNECTED {
                            self.status = READY.into();
                        }
                        let mut calls = self.open_project(id);
                        if for_menu || self.view == View::Menu {
                            calls.extend(self.load_others(Some(id)));
                        }
                        calls
                    }
                    None => {
                        self.reloaded();
                        self.status = "no projects yet — ctrl-n to add one".into();
                        vec![]
                    }
                }
            }
            Call::AttachmentGet { id } => {
                let got = parse::<clerse_protocol::Attachment>(value)
                    .map_or(Fetched::Refused, |a| Fetched::Data(a.data));
                self.fetched.push((*id, got));
                vec![]
            }
            Call::CollectionDelete { collection_id } => {
                let Some(moved) = parse::<Vec<ProjectId>>(value) else {
                    self.unread(call);
                    return vec![];
                };
                let restore = Call::CollectionRestore {
                    collection_id: *collection_id,
                    project_ids: moved.clone(),
                };
                if let Some(k) = carried {
                    self.undo.amend(k.entry, vec![restore]);
                }
                menu_live::collection_deleted(&mut self.menu, *collection_id, moved.len());
                vec![]
            }
            Call::ProjectUpdateMany { .. } => {
                menu_live::update_answered(&mut self.menu, call);
                vec![]
            }
            Call::CollectionList {} => {
                match parse(value) {
                    Some(list) => {
                        self.collections = list;
                        self.heard_of(|of| matches!(of, Of::Collection(_)));
                    }
                    None => self.unread(call),
                }
                vec![]
            }
            Call::ReplyUpdate {
                node_id,
                display_text: Some(text),
                ..
            } => {
                self.shown_edit_over(*node_id, text);
                vec![]
            }
            Call::ChatDescribe { node_id } => {
                self.describing.remove(node_id);
                vec![]
            }
            Call::ChatUpdate { .. } => {
                if let Call::ChatUpdate {
                    node_id,
                    description: Some(text),
                    ..
                } = call
                {
                    self.about_saved(*node_id, text);
                }
                if let Some(node) = parse::<Node>(value) {
                    if Some(node.project_id) == self.project {
                        self.upsert(node);
                    } else if let Some(list) = self.menu_nodes.get_mut(&node.project_id)
                        && let Some(n) = list.iter_mut().find(|n| n.id == node.id)
                    {
                        let id = node.id;
                        *n = node;
                        self.heard_of(|of| matches!(of, Of::Chat(n, _) if *n == id));
                    }
                }
                vec![]
            }
            Call::ProjectAdd { .. } => {
                let hub = self.hub_add(call);
                let Some(project) = parse::<Project>(value) else {
                    return vec![];
                };
                if let Some(before) = hub {
                    self.put_project(&project);
                    self.with_menu(|menu, live| menu_live::added(menu, live, &project, before));
                    return vec![];
                }
                if self.start_call().as_ref() == Some(call) {
                    return self.start_opened(project);
                }
                let status = format!("project {} — Enter to write a prompt", project.name);
                let id = project.id;
                if !self.projects.iter().any(|p| p.id == id) {
                    self.projects.push(project);
                }
                let calls = self.open_project(id);
                self.status = status;
                self.write_in_new(id);
                calls
            }
            Call::ProjectCreate { .. } => {
                menu_live::add_answered(&mut self.menu, call);
                let Some(project) = parse::<Project>(value) else {
                    self.unread(call);
                    return vec![];
                };
                self.put_project(&project);
                if self.view != View::Menu || !menu_live::can_add(&self.menu) {
                    return vec![];
                }
                self.perform(Action::Open {
                    project: project.id,
                    node: None,
                })
            }
            Call::NodeList { project_id } => {
                self.list_nodes(*project_id, parse(value).unwrap_or_default())
            }
            Call::AsideList { project_id } if Some(*project_id) == self.project => {
                self.asides = parse(value).unwrap_or_default();
                self.asides_stand(*project_id);
                vec![]
            }
            Call::AsideAsk {
                formula: Some(_), ..
            } => {
                match parse::<Aside>(value) {
                    Some(a) => self.formula_taken(a),
                    None => self.unread(call),
                }
                vec![]
            }
            Call::AsideAsk { .. } => {
                if let Some(a) = parse::<Aside>(value) {
                    if a.view_id.is_some() {
                        self.figure_asks.entry(a.id).or_default();
                    }
                    self.upsert_aside(a);
                    self.status.clear();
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
            Call::AsideBranch { .. } => {
                if let Some(a) = parse::<Aside>(value) {
                    let go = (a.branch_node_id).filter(|&id| {
                        self.new_is_there(call, id).unwrap_or(true)
                            && Some(a.project_id) == self.project
                    });
                    if go.is_some() {
                        self.select(go);
                        self.status.clear();
                    }
                    if Some(a.project_id) == self.project {
                        self.upsert_aside(a);
                    }
                }
                vec![]
            }
            Call::CanvasChats { .. } => {
                if let Some(canvas) = parse(value) {
                    self.canvas_read(canvas);
                }
                vec![]
            }
            Call::RepoList { project_id } => {
                match parse(value) {
                    Some(chats) => self.repos_read(*project_id, chats),
                    None => self.unread(call),
                }
                vec![]
            }
            Call::CopyList { .. } => {
                match parse(value) {
                    Some(copies) => self.copies_read(copies),
                    None => self.unread(call),
                }
                vec![]
            }
            Call::ProjectUpdate {
                project_id,
                rules_go: Some(_),
                ..
            } => {
                menu_live::rules_answered(&mut self.menu, *project_id);
                match parse(value) {
                    Some(project) => self.put_project(&project),
                    None => self.unread(call),
                }
                vec![]
            }
            Call::RepoAdd { node_id, path } => match parse(value) {
                Some(chat) => self.repo_added(*node_id, path, chat),
                None => {
                    self.unread(call);
                    vec![]
                }
            },
            Call::RepoRemove { .. } => {
                match parse(value) {
                    Some(chat) => self.repos_changed(chat),
                    None => self.unread(call),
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
                self.list_views(parse(value).unwrap_or_default());
                vec![]
            }
            Call::ViewCreate { .. } | Call::ViewUpdate { .. } | Call::ViewRestore { .. } => {
                self.figure_stored(call);
                if let Some(v) = parse::<clerse_protocol::View>(value) {
                    self.other_text_answered(call, (&v).into());
                    if let Call::ViewCreate { item, .. } = call {
                        self.reply_note_made(&v);
                        self.figure_made(&v);
                        self.empty_view_made(item, &v);
                        self.views_made.push(v.id);
                        self.coming.note_is_there(call, v.id);
                    }
                    self.upsert_view(v);
                }
                self.docked_card_answered(call)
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
                let calls = self.layout_answered(value);
                self.select_last();
                self.start_loaded(*project_id);
                calls
            }
            Call::CanvasSet {
                project_id, layout, ..
            } if Some(*project_id) == self.project => {
                self.layout_stored = Some(layout.clone());
                (self.layout_derived).retain(|_, s| !layout.sections.contains(s));
                vec![]
            }
            Call::InboxList { .. } => {
                if let Some(inbox) = parse::<Inbox>(value) {
                    for req in inbox.pending {
                        self.request_waits(req);
                    }
                }
                vec![]
            }
            Call::EventsSubscribe { .. } => {
                if let Some(waiting) = parse::<Vec<PermissionRequest>>(value) {
                    self.requests_are(waiting);
                }
                vec![]
            }
            Call::PermissionRespond { request_id, .. } => {
                if let Some(req) = self.drop_permission(request_id) {
                    self.answered.push(req);
                }
                self.sent_words.remove(request_id);
                vec![]
            }
            Call::BranchCreate { message_id, .. } => {
                let Some(node) = parse::<Node>(value) else {
                    self.on_send_failed(call);
                    return vec![];
                };
                self.repos.pick_used(node.project_id);
                if node.is_branch() {
                    self.branch_made(&node);
                }
                let id = node.id;
                let go = self.new_is_there(call, id);
                let first =
                    (self.first_message).take_if(|m| go.is_none() && m.project == node.project_id);
                let waits = go.is_none() && first.is_none();
                let timed = waits.then(|| self.first_chat_is(node.project_id, id));
                let timed = timed.flatten();
                let turn = first.map(|m| {
                    self.first_mode_to(m.project, id);
                    self.remote_popup_goes_to(id);
                    Call::TurnSend {
                        node_id: id,
                        prompt: m.prompt,
                        options: m.options,
                        attachments: m.attachments,
                        goes_on: true,
                    }
                });
                if Some(node.project_id) != self.project {
                    let turn = turn.map_or_else(Vec::new, |t| self.turn(t));
                    return turn.into_iter().chain(timed).collect();
                }
                self.upsert(node);
                if go != Some(false) {
                    self.select(Some(id));
                }
                if let Some(turn) = turn {
                    return self.turn(turn);
                }
                if go.is_none() {
                    self.focus_composer_over_card();
                }
                if message_id.is_some() {
                    self.status = "a new branch: change the message and send it (u undoes)".into();
                    self.scope_status(Some(id));
                } else {
                    self.status.clear();
                }
                self.first_mode_moves();
                let mut calls = self.set_due_mode(id);
                calls.extend(timed);
                calls
            }
            Call::BranchDock { docked, .. } => {
                if let Some(node) = parse::<Node>(value) {
                    let id = node.id;
                    self.upsert(node);
                    if !docked && Some(id) != self.selected {
                        self.select(self.own_line(id).map(|l| l.tip));
                    }
                }
                vec![]
            }
            Call::TurnRestore { .. } => {
                if let Some(node) = parse::<Node>(value)
                    && Some(node.project_id) == self.project
                {
                    let id = node.id;
                    let stands = !node.content.replaced;
                    self.upsert(node);
                    if !stands {
                        return vec![];
                    }
                    self.set_standing(id);
                    let line = self.own_line(id);
                    let at = self.live_selected().and_then(|s| self.own_line(s));
                    if at.map(|l| l.head) == line.map(|l| l.head) {
                        self.select(line.map(|l| l.tip));
                    }
                }
                vec![]
            }
            Call::TurnSend { .. } | Call::TurnResend { .. } => {
                let Some(t) = parse::<TurnStarted>(value) else {
                    return vec![];
                };
                if let Call::TurnResend {
                    node_id, prompt, ..
                } = call
                {
                    let old = turn.and_then(|t| t.stood).unwrap_or(*node_id);
                    self.replaced_turn(&t.user_node, old, prompt.is_some());
                }
                if Some(t.user_node.project_id) == self.project {
                    let id = t.assistant_node.id;
                    self.upsert(t.user_node);
                    self.upsert(t.assistant_node);
                    self.turn_started(id);
                }
                vec![]
            }
            Call::ChatGetMode { node_id } => {
                if let Some(m) = parse::<clerse_protocol::ChatMode>(value) {
                    self.remember_window(*node_id, m.node_id);
                    self.remember_mode(m.node_id, m.mode, m.bypass_cli);
                }
                vec![]
            }
            Call::ChatSetMode { node_id, .. } => {
                let Some(m) = parse::<clerse_protocol::ChatMode>(value) else {
                    self.unread(call);
                    self.mode_not_set(*node_id);
                    return vec![];
                };
                self.remember_window(*node_id, m.node_id);
                self.remember_mode(m.node_id, m.mode, m.bypass_cli);
                self.mode_not_due(m.node_id);
                self.mode_set(*node_id)
            }
            Call::ChatClear { node_id } => {
                if let Some(c) = parse::<clerse_protocol::ChatCleared>(value) {
                    self.remember_window(*node_id, c.node_id);
                    self.on_cleared(c.node_id, c.session_epoch);
                }
                vec![]
            }
            Call::ChatWipe { .. } | Call::ChatUnwipe { .. } => {
                self.wipe_answered(call, value, carried);
                vec![]
            }
            Call::WipeList {} => {
                match parse(value) {
                    Some(all) => self.wipes_listed(all),
                    None if self.wipes_tell_nothing() => {}
                    None => self.unread(call),
                }
                vec![]
            }
            Call::SessionLine { node_id } => {
                match parse::<clerse_protocol::SessionLine>(value) {
                    Some(c) => self.session_lines.push((*node_id, Ok(c.line))),
                    None => self.unread(call),
                }
                vec![]
            }
            Call::SessionOpen { .. } => {
                self.session_opened(call, value);
                vec![]
            }
            Call::ProjectFiles {
                project_id, query, ..
            } if Some(*project_id) == self.project && self.files_asked.as_ref() == Some(call) => {
                if let Some(f) = parse::<clerse_protocol::ProjectFiles>(value) {
                    self.files_answer = Some((query.clone(), f));
                }
                vec![]
            }
            Call::ChatCommands {
                node_id,
                account_id: Some(account),
            } => {
                if let Some(c) = parse::<Vec<clerse_protocol::SlashCommand>>(value) {
                    self.remember_commands((*node_id, *account), c);
                }
                vec![]
            }
            Call::AgentList { node_id } if self.nodes.iter().any(|n| n.id == *node_id) => {
                if let Some(list) = parse::<Vec<clerse_protocol::Agent>>(value) {
                    self.running_known(&list);
                    self.agents.replace(*node_id, list);
                    self.unsay_stopping_once_ended();
                    self.hear_known_agents();
                }
                vec![]
            }
            Call::AgentList { .. } => {
                if let Some(list) = parse::<Vec<clerse_protocol::Agent>>(value) {
                    self.running_known(&list);
                }
                vec![]
            }
            Call::ShellList { node_id } if self.nodes.iter().any(|n| n.id == *node_id) => {
                if let Some(list) = parse(value) {
                    self.shells.replace(*node_id, list);
                    self.unsay_stopping_once_ended();
                }
                vec![]
            }
            Call::ShellOutput { shell_id, .. } => {
                let piece = serde_json::from_value(value).map_err(|e| e.to_string());
                match self.shells.output_answer(*shell_id, piece) {
                    true => self.shells_read(&[*shell_id]),
                    false => vec![],
                }
            }
            Call::ToolOutput {
                node_id,
                tool_use_id,
            } => {
                if let Some(output) = parse(value) {
                    self.output_answered(*node_id, tool_use_id, output);
                }
                vec![]
            }
            Call::ShellRunning {} => {
                self.running_shells = parse(value).unwrap_or_default();
                vec![]
            }
            Call::ShellStop { shell_id } => {
                self.running_shells.retain(|s| s.id != *shell_id);
                self.unsay_stopping_once_ended();
                vec![]
            }
            Call::AgentWaiting {} => {
                if let Some(waits) = parse(value) {
                    self.folder_waits = waits;
                }
                vec![]
            }
            Call::AgentNodes { agent_id } => {
                if let Some(nodes) = parse::<Vec<Node>>(value) {
                    self.settle_agent_answers(*agent_id, &nodes, true);
                    self.agent_chats.read(*agent_id, nodes);
                }
                vec![]
            }
            Call::ContextUsage { .. } | Call::ContextRefresh { .. } => {
                if let Some(u) = parse::<clerse_protocol::ContextUsage>(value) {
                    self.context.insert(u.node_id, u);
                }
                vec![]
            }
            Call::SettingsGet { key, .. } if key == "model" => {
                self.model_name = value.as_str().map(str::to_string);
                self.heard_of(|of| matches!(of, Of::Setting(k) if k == key));
                vec![]
            }
            Call::SettingsGet { scope, key } if scope == "global" && key == MENU_SETTINGS[0] => {
                self.timeout_secs = value.as_u64();
                self.heard_of(|of| matches!(of, Of::Setting(k) if k == key));
                vec![]
            }
            Call::SettingsGet { scope, key } if scope == "global" && key == ON_TIMEOUT => {
                self.on_timeout = value.as_str().map(str::to_string);
                vec![]
            }
            Call::SettingsGet { scope, key } if scope == "global" && key == FIGURES => {
                self.figures = value.as_bool();
                vec![]
            }
            Call::SettingsGet { scope, key } if scope == "global" && key == AGENT_TALK => {
                self.agent_talk = AgentTalk::read(&value);
                vec![]
            }
            Call::SettingsGet { scope, key } if scope == "global" && key == QUESTIONS_WAIT => {
                self.questions_wait = value.as_bool();
                vec![]
            }
            Call::SettingsGet { scope, key }
                if scope == "global"
                    && let Some(setting) = AgentSetting::read(key, &value) =>
            {
                self.agent_setting_read(setting);
                vec![]
            }
            Call::AccountAdd { .. } => {
                menu_live::account_answered(&mut self.menu, call, None);
                vec![]
            }
            Call::AccountList {} => {
                if let Some(accounts) = parse(value) {
                    self.set_accounts(accounts);
                }
                let mut calls = self.plan_calls(|_| true);
                calls.retain(
                    |c| matches!(c, Call::PlanGet { node_id } if !self.plans.contains_key(node_id)),
                );
                calls
            }
            Call::UsageLimits {} | Call::UsageRefresh { .. } => {
                let mut usage: Vec<AccountUsage> = parse(value).unwrap_or_default();
                for u in &mut usage {
                    let had = self.usage.iter().find(|h| h.account_id == u.account_id);
                    if let Some(had) = had.filter(|h| h.received_at > u.received_at) {
                        *u = had.clone();
                    }
                }
                self.usage = usage;
                vec![]
            }
            Call::SettingsSet { .. } if let Some(setting) = AgentSetting::set_by(call) => {
                menu_live::agent_setting_answered(&mut self.menu, setting);
                self.agent_setting_read(setting);
                vec![]
            }
            Call::SettingsSet { scope, key, value } if scope == "global" => {
                match key.as_str() {
                    "permission_timeout_secs" => self.timeout_secs = value.as_u64(),
                    "model" => self.model_name = value.as_str().map(str::to_string),
                    ON_TIMEOUT => self.on_timeout = value.as_str().map(str::to_string),
                    FIGURES => self.figures = value.as_bool(),
                    AGENT_TALK => self.agent_talk = AgentTalk::read(value),
                    QUESTIONS_WAIT => self.questions_wait = value.as_bool(),
                    _ => {}
                }
                vec![]
            }
            Call::FolderGet {
                project_id,
                path,
                driver,
            } => match parse(value) {
                Some(record) => self.folder_read(*project_id, path.as_deref(), &record),
                None => {
                    self.unread(call);
                    self.drop_folder_ask(path.as_deref(), *driver);
                    vec![]
                }
            },
            Call::FolderAnswer {
                project_id,
                path,
                driver,
                ..
            } => match parse(value) {
                Some(record) => self.folder_read(*project_id, path.as_deref(), &record),
                None => {
                    self.unread(call);
                    self.folder_answer_failed(path.as_deref(), *driver);
                    vec![]
                }
            },
            Call::FolderList {} => {
                match parse(value) {
                    Some(list) => self.folders = list,
                    None => self.unread(call),
                }
                vec![]
            }
            Call::AllowRuleList {} => {
                match parse(value) {
                    Some(rules) => self.set_allow_rules(rules),
                    None => self.unread(call),
                }
                vec![]
            }
            Call::UsageCost { .. } => {
                if let Some(report) = parse::<CostReport>(value) {
                    self.cost_report = Some(report);
                }
                vec![]
            }
            _ => vec![],
        }
    }

    pub(super) fn asides_stand(&mut self, project_id: ProjectId) {
        for i in 0..self.asides.len() {
            self.aside_seen(&self.asides[i].clone());
        }
        self.settle_lost_asks();
        self.formula_fixes_listed(project_id);
    }

    pub(super) fn requests_are(&mut self, waiting: Vec<PermissionRequest>) {
        let ids = |of: &[PermissionRequest]| -> Vec<String> {
            of.iter().map(|r| r.request_id.clone()).collect()
        };
        let there = ids(&waiting);
        let shown = ids(&self.permissions);
        let unsettled = &self.lost_answers;
        let gone =
            |id: &String| !there.contains(id) && !shown.contains(id) && !unsettled.contains_key(id);
        let lost = self.lost_reasons.extract_if(|id, _| gone(id));
        self.returned
            .extend(lost.map(|(_, (node, words))| (node, words.into())));
        for id in ids(&self.permissions) {
            if !there.contains(&id) {
                self.drop_permission(&id);
            }
        }
        for req in waiting {
            self.request_waits(req);
        }
    }

    pub fn apply(&mut self, event: Event) {
        let catches_up = self.updates.is_catching_up();
        let made = match &event {
            Event::NodeCreated { .. } => true,
            Event::NodeUpdated { node } => catches_up && self.index_of(node.id).is_none(),
            _ => false,
        };
        match event {
            Event::NodeCreated { node } | Event::NodeUpdated { node }
                if node.content.agent_id.is_some() =>
            {
                if let Some(id) = node.content.agent_id {
                    self.settle_agent_answers(id, std::slice::from_ref(&node), false);
                }
                self.agent_chats.upsert(node);
            }
            Event::NodeCreated { node } | Event::NodeUpdated { node } => {
                if Some(node.project_id) == self.project {
                    let id = node.id;
                    if made && self.index_of(id).is_none() && self.nodes.iter().any(|n| n.id > id) {
                        self.modes_asked.clear();
                    }
                    let starts = node.role == Role::Assistant
                        && node.status == NodeStatus::Streaming
                        && self.index_of(id).is_none()
                        && self.mode == Mode::Normal
                        && !catches_up;
                    let cut_from = node.content.detached_from;
                    if node.status != NodeStatus::Draft || made && self.index_of(id).is_none() {
                        self.mode_not_due(id);
                    }
                    self.keep_plan(&node);
                    self.note_cut_loose(&node);
                    let may_have_a_new_list = node.is_chat() && (made || cut_from.is_some());
                    self.upsert(node);
                    if may_have_a_new_list {
                        self.ask_for_new_list(id);
                        self.ask_for_texts_that_had_no_chat();
                    }
                    self.settle_lost_answers();
                    self.first_mode_moves();
                    if let Some(tip) = cut_from.and_then(|w| self.own_line(w)).map(|l| l.tip)
                        && self.selected.and_then(|s| self.root_of(s)) == Some(id)
                        && self.is_off_canvas(id)
                    {
                        self.select(Some(tip));
                    }
                    if starts {
                        self.turn_started(id);
                    } else if self.selected.is_none() {
                        self.select(Some(id));
                    }
                    self.go_to_opened_session();
                }
            }
            Event::AssistantDelta {
                node_id,
                text,
                offset,
            } => {
                if let Some(n) = self.node_mut(node_id) {
                    push_new(&mut n.content.text, &text, offset);
                    n.status = NodeStatus::Streaming;
                }
            }
            Event::ThinkingDelta {
                node_id,
                index,
                text,
                offset,
                started_at,
            } => {
                if let Some(n) = self.node_mut(node_id) {
                    n.status = NodeStatus::Streaming;
                    let c = &mut n.content;
                    let index = index as usize;
                    if index == c.thinking.len() && offset.unwrap_or(0) == 0 {
                        c.thinking.push(Thinking {
                            text_offset: c.text.len() as u32,
                            tools_before: c.tools.len() as u32,
                            started_at: started_at.unwrap_or(n.created_at),
                            ..Default::default()
                        });
                    }
                    if let Some(t) = c.thinking.get_mut(index) {
                        push_new(&mut t.text, &text, offset);
                    }
                }
            }
            Event::ContextFill { node_id, tokens } => {
                if let Some(n) = self.node_mut(node_id) {
                    n.content.context_tokens = Some(tokens);
                }
            }
            Event::Compaction {
                node_id,
                index,
                compaction,
            } => {
                if let Some(n) = self.node_mut(node_id) {
                    n.status = NodeStatus::Streaming;
                    if compaction.finished_at.is_some() && !compaction.failed {
                        n.content.context_tokens = None;
                    }
                    let known = &mut n.content.compactions;
                    let at = index as usize;
                    if at < known.len() {
                        known[at] = compaction;
                    } else if at == known.len() {
                        known.push(compaction);
                    }
                }
            }
            Event::ToolComing { node_id, call } => {
                if let Some(n) = self.node_mut(node_id) {
                    n.content.coming = call.filter(|_| n.status == NodeStatus::Streaming);
                }
            }
            Event::ToolUse {
                node_id,
                id,
                name,
                kind,
                input,
                started_at,
                text_offset,
            } => {
                let Some(n) = self.node_mut(node_id) else {
                    return;
                };
                n.content.coming = None;
                if n.content.tools.iter().all(|t| t.id != id) {
                    n.content.tools.push(ToolCall {
                        id,
                        name,
                        kind,
                        input,
                        started_at,
                        text_offset,
                        ..Default::default()
                    });
                }
            }
            Event::ToolResult {
                node_id,
                tool_use_id,
                content,
                has_more,
                is_error,
                stopped,
                finished_at,
                files,
            } => {
                let tool = self
                    .node_mut(node_id)
                    .and_then(|n| n.content.tools.iter_mut().find(|t| t.id == tool_use_id));
                if let Some(t) = tool {
                    t.result = Some(content);
                    t.has_more = has_more;
                    t.is_error = is_error;
                    t.stopped = stopped;
                    t.finished_at = finished_at;
                    t.files = files;
                }
                self.settle_lost_answers();
            }
            Event::ToolOutput { .. }
            | Event::TerminalUpdated { .. }
            | Event::TerminalClosed { .. } => {}
            Event::ControlRequest(req) => {
                self.push_permission(req);
            }
            Event::PermissionDeadline {
                request_id,
                deadline_ms,
                counts_from,
            } => {
                let mut asked = self.permissions.iter_mut().chain(&mut self.answered);
                if let Some(req) = asked.find(|r| r.request_id == request_id) {
                    (req.deadline_ms, req.counts_from) = (deadline_ms, counts_from);
                }
            }
            Event::PermissionResolved {
                request_id,
                allowed,
                reason,
                tool_use_id,
                node_id,
                agent_id,
                outcome,
                resolved_at,
                message,
            } => {
                let wrote = message.is_some();
                if let (Some(tid), Some(outcome), Some(at)) = (&tool_use_id, outcome, resolved_at)
                    && let Some(asked) = node_id
                    && let Some(t) = self
                        .nodes
                        .iter_mut()
                        .chain(self.agent_chats.nodes_mut())
                        .filter(|n| {
                            n.id == asked || agent_id.is_some() && n.content.agent_id == agent_id
                        })
                        .flat_map(|n| n.content.tools.iter_mut())
                        .find(|t| &t.id == tid)
                {
                    let requested_at = t.permission.as_ref().map_or(at, |p| p.requested_at);
                    t.permission = Some(ToolPermission {
                        outcome,
                        requested_at,
                        resolved_at: Some(at),
                        message,
                    });
                }
                let answered = self
                    .answered
                    .iter()
                    .position(|r| r.request_id == request_id)
                    .map(|i| self.answered.remove(i));
                let req = self.drop_permission(&request_id).or(answered);
                if outcome == Some(PermissionOutcome::Unknown) {
                    let here = node_id.filter(|id| self.index_of(*id).is_some());
                    if let Some(chat) = req.map(|req| req.node_id).or(here) {
                        self.answered_elsewhere.insert(request_id);
                        self.status = reason;
                        self.scope_status(Some(chat));
                    }
                    return;
                }
                let Some(req) = req else {
                    return;
                };
                if outcome == Some(PermissionOutcome::TimedOut) {
                    crate::hub::live::timed_out(&mut self.menu, &req, self.home.as_deref());
                }
                let answered = allowed
                    || wrote
                    || outcome == Some(PermissionOutcome::Deferred)
                    || matches!(&reason[..], "" | "denied");
                if !answered {
                    let away = req.is_choice() && outcome == Some(PermissionOutcome::TimedOut);
                    self.status = match away {
                        true => "no answer in time: the agent decides".into(),
                        false => format!("denied: {reason}"),
                    };
                    self.scope_status(Some(req.node_id));
                }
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
                    n.content.coming = None;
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
                    self.scope_status(Some(node_id));
                } else {
                    self.turn_ended(node_id);
                }
            }
            wiped @ Event::ChatWiped { .. } => self.chat_wiped(wiped),
            Event::ContextUsage { .. } | Event::SavedPromptsUpdated { .. } => {}
            Event::SchedulesUpdated { schedules } => self.schedules_are(schedules),
            Event::CopiesUpdated(copies) => self.copies_read(copies),
            Event::ChatInboxUpdated { inbox } => self.inbox_is(&inbox),
            Event::ChatRemoteControlUpdated { chat } => self.remote_is(chat),
            Event::ChatReposUpdated { chat } => self.repos_changed(chat),
            Event::CanvasChatsUpdated { canvas } => {
                self.ask_for_unknown_chats(&canvas);
                self.canvas_is(canvas);
            }
            Event::PlanUpdated { node_id, tasks } => {
                self.plans.insert(node_id, tasks);
            }
            Event::AsideUpdated { aside } => {
                if Some(aside.project_id) == self.project {
                    let was_streaming = self
                        .asides
                        .iter()
                        .any(|a| a.id == aside.id && a.status == NodeStatus::Streaming);
                    let ended = was_streaming && aside.status != NodeStatus::Streaming;
                    if ended && aside.content.formula.is_some() {
                        self.formula_ended(&aside);
                    } else if ended {
                        self.status = match (&aside.status, &aside.content.error) {
                            (NodeStatus::Error, Some(e)) => format!("side question failed: {e}"),
                            _ => {
                                let words = crate::btw::words::answer_start(
                                    &aside.content.text,
                                    false,
                                    160,
                                );
                                format!("btw: {words}")
                            }
                        };
                        self.scope_status(aside.node_id);
                    }
                    self.upsert_aside(aside);
                }
            }
            Event::ProjectUpdated { project } => {
                let id = project.id;
                self.menu.sheet.rules_refused.remove(&id);
                self.projects.retain(|p| p.id != id);
                self.projects.push(project);
                self.projects.sort_by_key(|p| p.id);
                self.heard_of(|of| matches!(of, Of::Canvas(p, _) if *p == id));
            }
            Event::CollectionsUpdated { collections } => {
                self.collections = collections;
                self.heard_of(|of| matches!(of, Of::Collection(_)));
            }
            Event::AllowRulesUpdated { rules } => self.set_allow_rules(rules),
            Event::FolderAnswered(_) => {}
            Event::UsageUpdated { usage } => {
                match (self.usage.iter_mut()).find(|u| u.account_id == usage.account_id) {
                    Some(u) => *u = usage,
                    None => self.usage.push(usage),
                }
            }
            Event::AccountsUpdated { accounts } => {
                self.usage.retain(|u| {
                    let folder = |all: &[Account]| {
                        let a = all.iter().find(|a| a.id == u.account_id)?;
                        Some(a.config_dir.clone())
                    };
                    folder(&self.accounts).is_none_or(|old| folder(&accounts) == Some(old))
                });
                self.set_accounts(accounts);
            }
            Event::ProjectActivity {
                project_id,
                running_since,
            } => {
                self.activity.insert(project_id, running_since);
            }
            Event::AsideDeleted { aside_id } => self.asides.retain(|a| a.id != aside_id),
            Event::NodeDeleted { node_id } => {
                self.sender_deleted(node_id);
                self.node_deleted(node_id);
            }
            Event::ViewUpdated { view } => {
                if !self.placed_since(&view) {
                    self.upsert_view(view);
                }
            }
            Event::ViewDeleted { view_id } => self.views.retain(|v| v.id != view_id),
            Event::ChatCommandsUpdated {
                node_id,
                account_id,
                commands,
            } => {
                self.remember_commands((node_id, account_id), commands);
            }
            Event::AgentUpdated { agent } => {
                self.folder_wait(&agent);
                if self.nodes.iter().any(|n| n.id == agent.chat_id) {
                    self.agents.update(agent);
                    self.unsay_stopping_once_ended();
                    self.hear_known_agents();
                }
            }
            Event::ShellUpdated { shell } => {
                if shell.status != clerse_protocol::ShellStatus::Running {
                    self.running_shells.retain(|s| s.id != shell.id);
                }
                if self.nodes.iter().any(|n| n.id == shell.chat_id) {
                    self.shells.update(shell);
                }
                self.unsay_stopping_once_ended();
            }
            Event::ChatModeUpdated {
                node_id,
                mode,
                bypass_cli,
            } => {
                self.remember_window(node_id, node_id);
                self.remember_mode(node_id, mode, bypass_cli);
                self.mode_not_due(node_id);
            }
            Event::ChatCleared {
                node_id,
                session_epoch,
            } => {
                self.remember_window(node_id, node_id);
                self.on_cleared(node_id, session_epoch);
            }
            Event::AsideDelta {
                aside_id,
                text,
                offset,
            } => {
                if let Some(a) = self.asides.iter_mut().find(|a| a.id == aside_id) {
                    push_new(&mut a.content.text, &text, offset);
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
                    n.content.coming = None;
                    n.content.end = reason.or(n.content.end);
                }
                match (node_id, reason) {
                    (Some(id), Some(EndReason::Cancelled)) => self.turn_ended(id),
                    (None, Some(EndReason::Cancelled)) => self.status.clear(),
                    (of, _) => {
                        self.set_error(message);
                        self.scope_status(of);
                    }
                }
            }
        }
    }
}

fn readable(call: &Call, result: Result<Value, RpcError>) -> Result<Value, RpcError> {
    use serde::Deserialize;
    let reads = |v: &Value| match call {
        Call::NodeList { .. } => Vec::<Node>::deserialize(v).is_ok(),
        Call::ViewList { .. } => Vec::<clerse_protocol::View>::deserialize(v).is_ok(),
        Call::AsideList { .. } => Vec::<Aside>::deserialize(v).is_ok(),
        Call::AgentWaiting {} => Vec::<clerse_protocol::Agent>::deserialize(v).is_ok(),
        _ => true,
    };
    result.and_then(|v| match reads(&v) {
        true => Ok(v),
        false => Err(RpcError::new(
            ErrorCode::Internal,
            "the answer could not be read",
        )),
    })
}

/// PROTOCOL.md, `assistant_delta`: `have` may hold a part of `piece` already. One that does not
/// follow on `have` came after a gap: the list that is on its way has it.
pub(super) fn push_new(have: &mut String, piece: &str, offset: Option<u32>) {
    let offset = offset.map_or(have.len(), |o| o as usize);
    let Some(had) = have.len().checked_sub(offset) else {
        return;
    };
    have.push_str(piece.get(had..).unwrap_or_default());
}

pub(super) fn turn_from(call: &Call) -> Option<NodeId> {
    match call {
        Call::TurnSend { node_id, .. } | Call::TurnResend { node_id, .. } => Some(*node_id),
        _ => None,
    }
}
