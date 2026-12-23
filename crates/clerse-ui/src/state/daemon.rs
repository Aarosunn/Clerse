//! Daemon traffic into the model: connection, responses (`on_response`) and events (`apply`).

use super::*;
use lost::Of;

/// The connection is back, the workspace takes long.
pub(super) const READING: &str = "reading the chats again…";

/// The daemon is there and does not read.
const STUCK: &str = "clerse-daemon does not answer — what you do waits for it";

impl Model {
    /// The daemon has stopped reading (`on`), or goes on.
    pub fn on_stuck(&mut self, on: bool) {
        if on {
            self.notice(STUCK.into());
        } else if self.status == STUCK {
            self.status.clear();
        }
    }

    /// Called after (re)connecting: start from the project list. With the menu on screen the
    /// list's answer also loads the other projects (see `on_response`). Back within the second
    /// after [`Self::on_closed`], what was on screen stays there until the lists replace it.
    pub fn on_connected(&mut self) -> Vec<Call> {
        self.connected = true;
        self.subscribed = None; // also of a workspace that was opened without a daemon
        self.unreachable = None;
        self.pressed = None;
        if self.closed.is_none() {
            self.status = "connected".into();
        }
        let mut calls = vec![
            Call::ProjectList {},
            Call::SettingsGet {
                scope: "global".into(),
                key: "model".into(),
            },
            Call::AccountList {},
        ];
        calls.extend(self.start_call());
        calls.extend(self.folder_asks_again());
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
                tz_offset_min: self.tz_offset_min(),
            });
        }
        for call in self.lists_of_lost() {
            if !calls.contains(&call) {
                calls.push(call);
            }
        }
        calls
    }

    /// Why there is no daemon to work with; None before the first try has ended.
    pub fn unreachable(&self) -> Option<&NoDaemon> {
        self.unreachable.as_ref()
    }

    /// There is no daemon to work with, told again at each try.
    pub fn on_unreachable(&mut self, mut no: NoDaemon) {
        if self.closed.is_some() {
            return;
        }
        if let Some(press) = self.pressed {
            no.pressed(press); // while this try was under way
        }
        let why = no.why();
        if self.status != why {
            self.set_error(why);
        }
        self.unreachable = Some(no);
    }

    /// The connection is gone, maybe only to come back at once: the daemon closes one that missed
    /// events. What was on its way is settled, and what an event may have changed meanwhile will be
    /// read again; what is on screen stays, for a second ([`Self::on_late`]).
    pub fn on_closed(&mut self, why: &str) {
        self.connected = false;
        self.closed = Some(why.into());
        self.on_stuck(false);
        self.lost_said.clear();
        // A change of the canvas that was on its way goes on top of what the daemon has then.
        // Not where the camera was alone: another window's look at it stands.
        if let (Some(own), Some(stored)) = (&self.layout, &self.layout_stored) {
            self.layout_refused |=
                (&own.windows, &own.sections) != (&stored.windows, &stored.sections);
        }
        self.layout_old = self.layout.is_some();
        // A description Claude was writing is not coming (the daemon's answer died with the socket).
        self.describing.clear();
        self.menu_list_pending = false;
        // Modes may have changed while away: read them again (the stored ones show meanwhile).
        self.modes_asked.clear();
        // So may the chats' slash commands: read again when a composer next needs them.
        self.commands_asked.clear();
        // And their agents.
        self.agents.forget_asked();
        self.shells.forget_asked();
        self.agent_chats.forget_asked();
        self.heard.clear();
        // The Hub's adds in flight died with the socket too, and so did any undo or redo step
        // no connection drained (`on_lost` gives up the drained ones first).
        self.menu.adding.clear();
        self.undo.drop_in_flight();
        self.listed.clear();
        self.lists_again.clear();
        self.turns_out.clear();
        self.asks_out.clear();
        if (self.surface()).is_some_and(|s| self.undo.unsettled(s)) {
            self.shell_ask = None; // the step it asks about may not be the next one any more
        }
        // A prompt waiting for its root node, or for its chat's mode, must not auto-send after
        // reconnect.
        self.first_message_back();
        self.modes_lost();
    }

    /// A second after [`Self::on_closed`]. Says so if there is no daemon yet, or if it has not sent
    /// the open workspace.
    pub fn on_late(&mut self) {
        match self.closed.take() {
            Some(why) if !self.connected => self.on_disconnected(&why),
            Some(_) => self.status = READING.into(),
            None => {}
        }
    }

    /// There is no daemon, and what waits for one has to go.
    pub fn on_disconnected(&mut self, why: &str) {
        self.on_closed(why);
        self.closed = None;
        self.status = format!("daemon disconnected ({why}); reconnecting…");
        // The daemon re-sends pending permissions on the next events.subscribe.
        let unsent = self.menu.held_answers();
        for req in std::mem::take(&mut self.permissions) {
            self.give_words_back(&req);
        }
        if let Some(unsent) = unsent {
            self.notice(format!("connection lost — not sent: {unsent}"));
        }
        self.reset_question();
        self.picked_card = None;
        self.answers_kept.clear();
        // What ran may have died with the daemon; the snapshots tell until the next change.
        self.activity.clear();
        self.leave_modal();
        self.shell_ask = None;
        self.drop_folder_asks();
    }

    fn set_allow_rules(&mut self, rules: Vec<clerse_protocol::AllowRule>) {
        menu_live::rules_changed(&mut self.menu, &self.allow_rules, &rules);
        self.allow_rules = rules;
    }

    /// There is no daemon, for so long that the user is told.
    pub fn is_away(&self) -> bool {
        !self.connected && self.closed.is_none()
    }

    /// The workspace on screen is as the daemon has it.
    fn reloaded(&mut self) {
        self.closed = None;
        if self.status == READING {
            self.status.clear();
        }
    }

    /// The connection is about to write batch `calls`, in this order: the undo token of each
    /// (`None`: it carries no entry), to give back with [`Model::on_sent`] or
    /// [`Model::on_unwritten`]. Calls an action or step handed out that the batch does not hold
    /// were never sent, and are given up ([`Undo::tokens_for`]).
    ///
    /// [`Undo::tokens_for`]: crate::undo::Undo::tokens_for
    pub fn batch_tokens(&mut self, calls: &[Call]) -> Vec<Option<Token>> {
        self.sending(calls);
        // Turns on their way until answered or failed (`turn_answered`).
        for c in calls {
            if let Call::AsideAsk { node_id, .. } = c {
                self.asks_out.push(TurnOut {
                    from: *node_id,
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

    /// A turn call is answered, refused, or will never be: it is no longer on its way.
    fn turn_answered(&mut self, call: &Call) -> Option<TurnOut> {
        let (out, from) = match call {
            Call::AsideAsk { node_id, .. } => (&mut self.asks_out, *node_id),
            _ => (&mut self.turns_out, turn_from(call)?),
        };
        let i = out.iter().position(|o| o.from == from)?;
        Some(out.remove(i))
    }

    /// The connection wrote a call as request `req`: the undo entry its `token` carries is
    /// answered by that id ([`Model::on_answer`]), whatever other call equals it.
    pub fn on_sent(&mut self, req: u64, token: Option<Token>) {
        if let Some(t) = token {
            self.undo.wrote(req, t);
        }
    }

    /// Request `req` (`call`) got no answer and never will: the socket closed with it in flight.
    /// An undo or redo step it was may or may not have happened, so its entry leaves the stack
    /// until the daemon's lists tell ([`Undo::lost`]). So may what it was to start: a list tells too
    /// ([`Self::settle_lost_sends`], [`Self::settle_lost_asks`]). A value that was set goes out again
    /// (`state::lost`). Anything else is a failed send.
    /// (`on_answer`'s refusals settle before calling [`Model::on_send_failed`] themselves: never
    /// this, so nothing settles twice.)
    ///
    /// [`Undo::lost`]: crate::undo::Undo::lost
    pub fn on_lost(&mut self, req: u64, call: &Call) {
        let entry = self.undo.entry_of(req);
        if self.goes_again(call, entry) {
            self.undo.goes_again(req);
            return self.set_again(call, entry);
        }
        self.undo.lost(req);
        self.lost_click(call, true);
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
    }

    /// Request `req` (`call`) still waited to be written when the connection ended: the daemon never
    /// got it. As [`Self::on_unwritten`] and [`Self::lost_click`].
    pub fn on_never_written(&mut self, req: u64, call: &Call) {
        let entry = self.undo.entry_of(req);
        if self.goes_again(call, entry) {
            self.undo.goes_again(req);
            return self.set_again(call, entry);
        }
        self.undo.never_written(req);
        self.turn_answered(call);
        self.path_back(call);
        self.on_send_failed(call);
        self.lost_click(call, false);
    }

    /// The nodes of `project` are in. A lost turn call from one of them has its message there and
    /// goes on as if it had been answered, or it never arrived and goes back to its text box.
    pub(super) fn settle_lost_sends(&mut self, project: ProjectId) {
        for (out, call) in std::mem::take(&mut self.lost_sends) {
            let open = Some(project) == self.project;
            let nodes = match open {
                true => &self.nodes[..],
                false => self.menu_nodes.get(&project).map_or(&[][..], Vec::as_slice),
            };
            let from = nodes.iter().find(|n| n.id == out.from);
            let Some(from) = from.filter(|_| !matches!(call, Call::AsideAsk { .. })) else {
                self.lost_sends.push((out, call));
                continue;
            };
            let Some(message) = nodes.iter().find(|n| out.made(from, &call, n)).cloned() else {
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

    /// The asides of the open project are in: a lost question asked there is one of them, or it
    /// never arrived and goes back to its box.
    pub(super) fn settle_lost_asks(&mut self) {
        for (out, call) in std::mem::take(&mut self.lost_sends) {
            let Call::AsideAsk { node_id, prompt } = &call else {
                self.lost_sends.push((out, call));
                continue;
            };
            if self.index_of(*node_id).is_none() {
                self.lost_sends.push((out, call));
                continue;
            }
            let there = self.asides.iter().any(|a| {
                a.id > out.newest
                    && a.node_id == Some(*node_id)
                    && a.question.trim() == prompt.trim()
            });
            if !there {
                self.on_send_failed(&call);
            }
        }
    }

    /// Writing `call` (undo `token`) failed: the daemon never got it, so the undo entry it
    /// carried leaves the stack, an action's included ([`Undo::unwritten`]); then it is a failed
    /// send. True: it goes out once there is a daemon (`state::lost`), and its entry stays.
    ///
    /// [`Undo::unwritten`]: crate::undo::Undo::unwritten
    pub fn on_unwritten(&mut self, call: &Call, token: Option<Token>) -> bool {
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
        self.turn_answered(call);
        self.path_back(call);
        self.on_send_failed(call);
        false
    }

    /// A call never reached the daemon (write failed, or the socket closed with
    /// the call in flight), or the daemon refused it: give a prompt back.
    pub fn on_send_failed(&mut self, call: &Call) {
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
            // The btw panel (or the composer, if no panel asked it) takes it back:
            // `btw::return_refused_asks`. Never straight into the chat's composer.
            Call::AsideAsk { node_id, prompt } => {
                self.refused_asks.push((*node_id, prompt.clone()));
            }
            // An edit the daemon refused (`busy`) or never got stays an edit: the next Enter must
            // resend it, not send it as a follow-up at the end of the thread. Only one at a time, and
            // only in its own chat's box: else its text waits there like any other.
            Call::TurnResend {
                node_id,
                prompt: Some(prompt),
                ..
            } if self.resend.is_some()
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
                    self.first_message_back();
                }
                self.first_mode_moves();
            }
            Call::ChatSetMode { node_id, .. } => self.mode_not_set(*node_id),
            Call::FolderGet { project_id, driver } => self.drop_folder_ask(*project_id, *driver),
            Call::FolderAnswer {
                project_id, driver, ..
            } => self.folder_answer_failed(*project_id, *driver),
            // Its card asks again.
            Call::PermissionRespond {
                request_id,
                message,
                ..
            } => self.not_answered(request_id, message.as_deref()),
            // Asked again once the daemon is back.
            Call::AttachmentGet { id } => self.fetched.push((*id, Fetched::Lost)),
            // The Hub's New that never got an answer: nothing to wait for.
            Call::ProjectAdd { .. } => {
                menu_live::add_answered(&mut self.menu, call);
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
            Call::ViewCreate { .. } => {
                self.new_refused(call);
                self.other_text_answered(call, false)
            }
            Call::AsideBranch { .. } => {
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

    /// The message of an empty project goes back into the box, when that project is open: its chat
    /// was not made, or nobody knows.
    fn first_message_back(&mut self) {
        self.first_returned.extend(self.first_message.take());
        let here = |m: &mut picked_mode::FirstMessage| Some(m.project) == self.project;
        let back: Vec<_> = self.first_returned.extract_if(.., here).collect();
        for m in back {
            self.prompt
                .set(&Message::in_front(&m.prompt, &self.prompt.text));
            self.attachments.splice(0..0, m.attachments);
        }
    }

    /// Subscribe to and load project `id`.
    pub(crate) fn open_project(&mut self, id: ProjectId) -> Vec<Call> {
        if self.project != Some(id) {
            self.coming.leave();
            // The status said something about where we were: the workspace we leave (e.g.
            // "redid delete branch"), or there being none yet.
            self.status.clear();
            // The menu keeps the project we leave as a snapshot.
            if let Some(old) = self.project {
                self.menu_nodes.insert(old, std::mem::take(&mut self.nodes));
                if let Some(s) = self.selected {
                    self.left_selection.insert(old, s);
                }
            }
            self.nodes.clear();
            self.nodes_of = None;
            self.asides.clear();
            self.views.clear();
            self.views_made.clear();
            self.plans.clear();
            self.context.clear();
            self.modes.clear();
            self.daemon_windows.clear();
            self.commands.clear();
            self.commands_asked.clear();
            self.commands_rev = self.commands_rev.wrapping_add(1);
            self.question_answers.clear();
            self.layout = None;
            self.layout_stored = None;
            self.layout_refused = false;
            self.layout_derived.clear();
            self.left_popup = None;
            self.depth.clear();
            self.selected = None;
            self.followed = None;
            // Its chats' subagents are read again on return (events stopped meanwhile).
            self.agents.clear();
            self.shells.clear();
            self.shell_ask = None;
            self.agent_chats = Default::default();
            self.heard.clear();
            // So are their modes: `chat_mode_updated` only comes for the subscribed project.
            self.modes_asked.clear();
        }
        // A pending menu Open for another project is void once a different one opens.
        self.select_after_load = None;
        self.opened_at_chat = false;
        self.project = Some(id);
        self.subscribed = Some(id);
        self.layout_old = self.layout.is_some();
        // A request already pending for this project takes the keys now that its card shows.
        if self.oldest_request().is_some() {
            self.enter_modal();
        } else {
            self.leave_modal();
        }
        vec![
            Call::EventsSubscribe { project_id: id },
            Call::NodeList { project_id: id },
            Call::AsideList { project_id: id },
            Call::ViewList { project_id: id },
            Call::CanvasGet { project_id: id },
        ]
    }

    /// Load the nodes of every project but `cur` for the menu; forget snapshots of projects that
    /// are gone.
    pub(super) fn load_others(&mut self, cur: Option<ProjectId>) -> Vec<Call> {
        let ids: Vec<ProjectId> = self.projects.iter().map(|p| p.id).collect();
        self.menu_nodes.retain(|id, _| ids.contains(id));
        self.menu_agents.retain(|id, _| ids.contains(id));
        ids.into_iter()
            .filter(|&id| Some(id) != cur)
            .map(|id| Call::NodeList { project_id: id })
            .collect()
    }

    /// The answer to `call` is the Hub's when the Hub sent it ([`Model::add_folder`]) and still
    /// shows; either way the Hub's snapshot for it is used up.
    fn hub_add(&mut self, call: &Call) -> Option<menu_live::Adding> {
        let before = menu_live::add_answered(&mut self.menu, call);
        before.filter(|_| self.view == View::Menu)
    }

    /// The daemon answered request `req`, which was `call`. Returns follow-up calls.
    pub fn on_answer(
        &mut self,
        req: u64,
        call: &Call,
        result: Result<Value, RpcError>,
    ) -> Vec<Call> {
        let result = readable(call, result);
        let refused = result.is_err() && !self.after_another_window(call, &result);
        let carried = self.undo.answered(req, refused);
        let ok = result.is_ok();
        let next = self.respond(call, result, carried);
        self.answered_all(call, ok, next)
    }

    /// What every answer has at its end: `next` with what has to go out for texts and values.
    fn answered_all(&mut self, call: &Call, ok: bool, mut next: Vec<Call>) -> Vec<Call> {
        if ok {
            self.settle_lost_steps(call);
            self.tell_lost_clicks(call);
        }
        next.append(&mut self.view_calls);
        next
    }

    /// `call` was answered. If it was a list, undo and redo steps whose answer died with a
    /// connection may be settled by it ([`Undo::settle_lost`]).
    ///
    /// [`Undo::settle_lost`]: crate::undo::Undo::settle_lost
    fn settle_lost_steps(&mut self, call: &Call) {
        if !matches!(
            call,
            Call::NodeList { .. }
                | Call::ViewList { .. }
                | Call::AsideList { .. }
                | Call::CollectionList {}
        ) {
            return;
        }
        if let Some(i) = self.lists_again.iter().position(|c| c == call) {
            self.lists_again.remove(i);
            self.status.clear(); // it said that the list did not come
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
        // Views and side questions are only held for the open workspace.
        let open = |s: Surface| (self.project).filter(|&p| s == Surface::Canvas(p));
        let view_there = |s, id| {
            let project_id = open(s)?;
            listed(Call::ViewList { project_id }).then(|| self.views.iter().any(|v| v.id == id))
        };
        let aside_there = |s, id| {
            let project_id = open(s)?;
            listed(Call::AsideList { project_id }).then(|| self.asides.iter().any(|a| a.id == id))
        };
        let collection_there = |id| {
            listed(Call::CollectionList {}).then(|| self.collections.iter().any(|c| c.id == id))
        };
        self.undo.settle_lost(|s, c| match c {
            Call::NodeRestore { node_id } => node_there(s, *node_id),
            Call::NodeDelete { node_id } => node_there(s, *node_id).map(|there| !there),
            Call::ViewRestore { view_id } => view_there(s, *view_id),
            Call::ViewDelete { view_id } => view_there(s, *view_id).map(|there| !there),
            Call::AsideRestore { aside_id } => aside_there(s, *aside_id),
            Call::AsideDelete { aside_id } => aside_there(s, *aside_id).map(|there| !there),
            Call::CollectionRestore { collection_id, .. } => collection_there(*collection_id),
            Call::CollectionDelete { collection_id } => {
                collection_there(*collection_id).map(|there| !there)
            }
            _ => None,
        });
    }

    /// The daemon's answer to a `call` no connection wrote (fixtures and tests drive the model
    /// without a socket): an undo entry it carries is the newest one handed out with an equal
    /// call. Returns follow-up calls.
    pub fn on_response(&mut self, call: &Call, result: Result<Value, RpcError>) -> Vec<Call> {
        let result = readable(call, result);
        let refused = result.is_err() && !self.after_another_window(call, &result);
        let carried = self.undo.answered_unsent(call, refused);
        let ok = result.is_ok();
        let next = self.respond(call, result, carried);
        self.answered_all(call, ok, next)
    }

    /// The daemon answered `call`, a `node.list`, and the connection has read the nodes already
    /// (`Incoming::Nodes`): [`Model::on_answer`] for what comes as nodes.
    pub fn on_nodes(&mut self, req: u64, call: &Call, nodes: Vec<Node>) -> Vec<Call> {
        let Call::NodeList { project_id } = call else {
            return vec![];
        };
        self.undo.answered(req, false);
        let next = self.list_nodes(*project_id, nodes);
        self.answered_all(call, true, next)
    }

    /// These are the nodes of a project now: of the open one, or of another for the menu.
    fn list_nodes(&mut self, project_id: ProjectId, nodes: Vec<Node>) -> Vec<Call> {
        let first = !self.listed.contains(&Call::NodeList { project_id });
        if first {
            // From before this connection. The nodes tell until the next change.
            self.activity.remove(&project_id);
        }
        let listed: HashSet<NodeId> = match self.again.is_empty() {
            true => HashSet::new(),
            false => nodes.iter().map(|n| n.id).collect(),
        };
        let listed = |of: &Of| matches!(of, Of::Chat(id, _) if listed.contains(id));
        if Some(project_id) != self.project {
            self.menu_nodes.insert(project_id, nodes);
            self.heard_of(listed);
            self.settle_lost_sends(project_id);
            self.read_agents(project_id);
            return vec![];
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
        self.heard_of(listed);
        self.reorder();
        if opened {
            calls.extend(self.context_of_windows());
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
            // If a card has the keys, it is the one on screen (y / a / n answer it).
            self.show_front();
        }
        if self.selected_index().is_none() {
            // Back to where this workspace was left (its camera comes back too), else
            // the newest node on the canvas: that is where work continues.
            let shown: Vec<NodeId> = self.shown().iter().map(|&i| self.nodes[i].id).collect();
            let left = (self.project.and_then(|p| self.left_selection.get(&p)))
                .copied()
                .filter(|id| shown.contains(id));
            self.select(left.or(shown.iter().copied().max()));
            if left.is_none() {
                self.opened_on = start::OpenedOn::Newest;
            }
        }
        calls.extend(self.plan_calls());
        calls.extend(self.abouts_again());
        calls
    }

    /// How full the chats are whose replies ended while nobody listened: `nodes` have them ended, and
    /// no event will say it.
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

    /// How full every window is, for its meter: its last reply, the last whole one if that failed (it
    /// may have no number), and of a branch the reply it goes on from.
    fn context_of_windows(&self) -> Vec<Call> {
        let over = |n: &&Node| n.role == Role::Assistant && n.status != NodeStatus::Streaming;
        let mut asked = HashSet::new();
        for t in crate::derive::threads(&self.nodes) {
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

    /// `call`'s answer, with the undo entry it carried, already settled ([`Undo::answered`]).
    ///
    /// [`Undo::answered`]: crate::undo::Undo::answered
    fn respond(
        &mut self,
        call: &Call,
        result: Result<Value, RpcError>,
        carried: Option<crate::undo::Carried>,
    ) -> Vec<Call> {
        let turn = self.turn_answered(call);
        // An undo or redo the daemon refused left the stack (no half state); one whose target
        // is already gone (`not_found`) says so (UX page `UNDO.run`).
        // A refused action left it too: it did not happen, so `u` must not take it back.
        let step = (carried.as_ref()).is_some_and(|k| k.kind == crate::undo::Kind::Step);
        let after_another = self.after_another_window(call, &result);
        if result.is_ok() || after_another {
            self.local_steps
                .extend(carried.as_ref().and_then(|k| k.local.clone()));
        }
        if after_another {
            return self.read_layout_again();
        }
        let refused = self.undo.take_refused();
        if step && matches!(&result, Err(e) if e.code == ErrorCode::NotFound) {
            if let Some(what) = refused {
                self.status = format!("cannot {what}: it is gone");
            }
            return vec![];
        }
        let value = match result {
            Ok(v) => v,
            // The form that sent it says why and keeps what was typed.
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
            // What is shown of it stays; it is not asked for again.
            Err(_) if matches!(call, Call::ShellOutput { .. }) => {
                if let Call::ShellOutput { shell_id, .. } = call {
                    self.shells.output_answer(*shell_id, None);
                }
                return vec![];
            }
            Err(e) if matches!(call, Call::ChatDescribe { .. }) => {
                if let Call::ChatDescribe { node_id } = call {
                    self.describe_refused(*node_id, &e);
                }
                return vec![];
            }
            // The last known numbers stay, and say how old they are.
            Err(_)
                if matches!(
                    call,
                    Call::UsageRefresh { .. } | Call::ContextRefresh { .. }
                ) =>
            {
                return vec![];
            }
            // The message keeps the file's name.
            Err(_) if matches!(call, Call::AttachmentGet { .. }) => {
                if let Call::AttachmentGet { id } = call {
                    self.fetched.push((*id, Fetched::Refused));
                }
                return vec![];
            }
            // A clear while a turn runs: nothing changed; the composer says why.
            Err(e) if matches!(call, Call::ChatClear { .. }) && e.code == ErrorCode::Busy => {
                self.clear_busy = true;
                return vec![];
            }
            // Not refused for good: it waits for the user's answer about the folder.
            Err(e)
                if e.code == ErrorCode::FolderQuestion
                    && let Some(calls) = self.keep_for_folder(call, e.driver) =>
            {
                self.new_refused(call);
                return calls;
            }
            Err(e) => {
                if let Call::CanvasGet { project_id } = call {
                    self.start_loaded(*project_id);
                }
                let start = self.start_call().as_ref() == Some(call);
                if start {
                    self.start_refused();
                }
                // The Hub's New: taken before `on_send_failed` drops it.
                let hub = matches!(call, Call::ProjectAdd { .. }) && self.hub_add(call).is_some();
                // On the Hub the canvas status is not drawn: the error is its toast too, in
                // place of what the Hub said for the call (a delete's "Deleted ...").
                match call {
                    Call::ChatSetMode { node_id, .. } if self.turn_waits(*node_id) => self.notice(
                        format!("not sent: the mode could not be set ({})", e.message),
                    ),
                    _ => self.refused(call, &e),
                }
                // A refused delete / close / move: what the Hub moved for it goes back (its
                // undo entry left above).
                self.hub_refused(call);
                self.set_refused(call);
                // Don't lose a prompt the daemon refused (e.g. `busy`).
                self.on_send_failed(call);
                match call {
                    // What is shown stays. Asked once more: undo steps may wait for the list
                    // (`settle_lost_steps`).
                    Call::NodeList { .. } | Call::ViewList { .. } | Call::AsideList { .. }
                        if e.code == ErrorCode::Internal && !self.lists_again.contains(call) =>
                    {
                        self.lists_again.push(call.clone());
                        return vec![call.clone()];
                    }
                    // Gone already (timed out, another window answered): same as resolved.
                    Call::PermissionRespond { request_id, .. } if e.code == ErrorCode::NotFound => {
                        self.drop_permission(request_id);
                    }
                    // The Hub's New: the toast says why; no path field opens behind the Hub.
                    Call::ProjectAdd { .. } if hub => {}
                    Call::ProjectAdd { .. } if start => return self.menu_refresh(),
                    Call::ProjectAdd { path, .. } => {
                        self.path_input.set(path);
                        self.enter_mode(Mode::AddProject);
                    }
                    // A refused name is in its field again.
                    Call::CollectionAdd { name } => {
                        let shows = self.view == View::Menu;
                        menu_live::name_refused(&mut self.menu, name, shows);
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
                    // The View that spot waits for will never exist.
                    Call::ViewCreate { .. } => self.views_refused += 1,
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
                    // Its answer comes next, and says which one to open.
                    let menu = for_menu || self.view == View::Menu;
                    return if menu { self.load_others(None) } else { vec![] };
                }
                if for_menu && let Some(cur) = keep.filter(|_| keep == self.subscribed) {
                    // The menu opened: the current project is live already; load the others.
                    return self.load_others(Some(cur));
                }
                // Launch prefers a workspace not archived (old trashed ones are archived since
                // migration 0017); an all-archived list still opens its first.
                let launch = self
                    .projects
                    .iter()
                    .find(|p| p.state.is_active())
                    .or(self.projects.first())
                    .map(|p| p.id);
                match keep.or(launch) {
                    Some(id) => {
                        if self.closed.is_none() {
                            self.status = "ready — ? for keys".into();
                        }
                        let mut calls = self.open_project(id);
                        if for_menu || self.view == View::Menu {
                            // (Re)connected on the menu: it shows every project, not just this one.
                            calls.extend(self.load_others(Some(id)));
                        }
                        calls
                    }
                    None => {
                        self.reloaded();
                        self.status = "no projects yet — ctrl-n to add one".into();
                        // Started on the Hub: its New button is the mouse way to add the first
                        // workspace.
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
            // `d d`'s answer: the workspaces the daemon moved to the Inbox (PROTOCOL.md). The
            // undo restores exactly those (the reducer's were this client's view), and the toast
            // counts them.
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
            // A move or an archive went through: the marks and the cut it took stay cleared.
            Call::ProjectUpdateMany { .. } => {
                menu_live::update_answered(&mut self.menu, call);
                vec![]
            }
            // The other collection.* changes need no answer here: the daemon sends every
            // connection the `collections_updated` that follows, workspace open or not.
            Call::CollectionList {} => {
                match parse(value) {
                    Some(list) => {
                        self.collections = list;
                        self.heard_of(|of| matches!(of, Of::Collection(_)));
                    }
                    // Keep the list it had: an empty one would show every workspace as "—".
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
            // The description arrives as `node_updated`; the answer only ends the wait.
            Call::ChatDescribe { node_id } => {
                self.describing.remove(node_id);
                vec![]
            }
            // The updated chat root: shown at once (current project) or in the menu's snapshot.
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
                    // The Hub stays: the canvas is new, existing or restored.
                    match self.projects.iter_mut().find(|p| p.id == project.id) {
                        Some(p) => *p = project.clone(),
                        None => self.projects.push(project.clone()),
                    }
                    let live = self.menu_live(0);
                    menu_live::added(&mut self.menu, &live, &project, before);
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
                calls
            }
            Call::NodeList { project_id } => {
                self.list_nodes(*project_id, parse(value).unwrap_or_default())
            }
            Call::AsideList { project_id } if Some(*project_id) == self.project => {
                self.asides = parse(value).unwrap_or_default();
                self.settle_lost_asks();
                vec![]
            }
            Call::AsideAsk { .. } => {
                if let Some(a) = parse::<Aside>(value) {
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
            // The btw is a branch now (or already was): jump to it. Its nodes arrive as events.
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
                self.other_text_answered(call, true);
                if let Some(v) = parse::<clerse_protocol::View>(value) {
                    if let Call::ViewCreate { item, .. } = call {
                        self.reply_note_made(&v);
                        self.empty_view_made(item, &v);
                        self.views_made.push(v.id);
                    }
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
                let calls = self.layout_answered(value);
                self.select_last();
                self.start_loaded(*project_id);
                calls
            }
            Call::CanvasSet { project_id, layout } if Some(*project_id) == self.project => {
                self.layout_stored = Some(layout.clone());
                (self.layout_derived).retain(|_, s| !layout.sections.contains(s));
                vec![]
            }
            Call::InboxList { .. } => {
                if let Some(inbox) = parse::<Inbox>(value) {
                    for req in inbox.pending {
                        self.push_permission(req);
                    }
                }
                vec![]
            }
            Call::EventsSubscribe { .. } => {
                // All that wait: a card that is not among them was answered while nobody listened.
                if let Some(waiting) = parse::<Vec<PermissionRequest>>(value) {
                    let ids = |of: &[PermissionRequest]| -> Vec<String> {
                        of.iter().map(|r| r.request_id.clone()).collect()
                    };
                    let there = ids(&waiting);
                    // Their cards are gone: what was written for them goes to the chat's box.
                    let shown = ids(&self.permissions);
                    let gone = |id: &String| !there.contains(id) && !shown.contains(id);
                    let lost = self.lost_reasons.extract_if(|id, _| gone(id));
                    self.returned
                        .extend(lost.map(|(_, (node, words))| (node, words.into())));
                    for id in ids(&self.permissions) {
                        if !there.contains(&id) {
                            self.drop_permission(&id);
                        }
                    }
                    for req in waiting {
                        self.push_permission(req);
                    }
                }
                vec![]
            }
            // The daemon writes this answer before the `permission_resolved` broadcast: keep the
            // request aside so that event can still name it in the status (and, timed out,
            // on Waiting's say line).
            Call::PermissionRespond { request_id, .. } => {
                if let Some(req) = self.drop_permission(request_id) {
                    self.answered.push(req);
                }
                self.sent_words.remove(request_id);
                vec![]
            }
            Call::BranchCreate { message_id, .. } => {
                let Some(node) = parse::<Node>(value) else {
                    return vec![];
                };
                if node.is_branch() {
                    self.branch_made(&node);
                }
                let id = node.id;
                let go = self.new_is_there(call, id);
                let first =
                    (self.first_message).take_if(|m| go.is_none() && m.project == node.project_id);
                let turn = first.map(|m| {
                    self.first_mode_to(m.project, id);
                    Call::TurnSend {
                        node_id: id,
                        prompt: m.prompt,
                        options: m.options,
                        attachments: m.attachments,
                    }
                });
                if Some(node.project_id) != self.project {
                    // The workspace changed meanwhile; the message still goes to its chat.
                    return turn.map_or_else(Vec::new, |t| self.turn(t));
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
                    self.scope_status(id);
                } else {
                    self.status.clear();
                }
                self.first_mode_moves();
                self.set_due_mode(id)
            }
            Call::BranchDock { docked, .. } => {
                if let Some(node) = parse::<Node>(value) {
                    let id = node.id;
                    self.upsert(node);
                    // Its window is back: the user is in it.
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
                        return vec![]; // no more: the answer came late
                    }
                    self.set_standing(id);
                    // The daemon takes no send from the attempt that left: go on at the end of
                    // the line that is back.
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
            Call::ProjectFiles {
                project_id, query, ..
            } if Some(*project_id) == self.project && self.files_asked.as_ref() == Some(query) => {
                if let Some(f) = parse::<clerse_protocol::ProjectFiles>(value) {
                    self.files_answer = Some((query.clone(), f.files));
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
            // Only for a chat of the open project, as `Event::AgentUpdated`: an answer that
            // arrives after a project switch would keep a running agent (and the clock) alive.
            Call::AgentList { node_id } if self.nodes.iter().any(|n| n.id == *node_id) => {
                if let Some(list) = parse::<Vec<clerse_protocol::Agent>>(value) {
                    self.agents.replace(*node_id, list);
                }
                vec![]
            }
            Call::ShellList { node_id } if self.nodes.iter().any(|n| n.id == *node_id) => {
                if let Some(list) = parse(value) {
                    self.shells.replace(*node_id, list);
                }
                vec![]
            }
            Call::ShellOutput { shell_id, .. } => {
                match self.shells.output_answer(*shell_id, parse(value)) {
                    true => self.shells_read(&[*shell_id]),
                    false => vec![],
                }
            }
            Call::ShellRunning {} => {
                self.running_shells = parse(value).unwrap_or_default();
                vec![]
            }
            Call::AgentNodes { agent_id } => {
                if let Some(nodes) = parse(value) {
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
            // Another project's snapshot, for the menu.
            Call::SettingsGet { scope, key } if scope == "global" && key == MENU_SETTINGS[0] => {
                self.timeout_secs = value.as_u64();
                self.heard_of(|of| matches!(of, Of::Setting(k) if k == key));
                vec![]
            }
            Call::SettingsGet { scope, key } if scope == "global" && key == ON_TIMEOUT => {
                self.on_timeout = value.as_str().map(str::to_string);
                vec![]
            }
            Call::SettingsGet { scope, key } if scope == "global" && key == QUESTIONS_WAIT => {
                self.questions_wait = value.as_bool();
                vec![]
            }
            Call::AccountAdd { .. } => {
                menu_live::account_answered(&mut self.menu, call, None);
                vec![]
            }
            Call::AccountList {} => {
                // An answer that does not read keeps the accounts it had.
                if let Some(accounts) = parse(value) {
                    self.set_accounts(accounts);
                }
                // Which chats may have a plan is the accounts' to say, and the nodes may have
                // come before them.
                let mut calls = self.plan_calls();
                calls.retain(
                    |c| matches!(c, Call::PlanGet { node_id } if !self.plans.contains_key(node_id)),
                );
                calls
            }
            Call::UsageLimits {} | Call::UsageRefresh { .. } => {
                let mut usage: Vec<AccountUsage> = parse(value).unwrap_or_default();
                // An event may have been faster than this answer.
                for u in &mut usage {
                    let had = self.usage.iter().find(|h| h.account_id == u.account_id);
                    if let Some(had) = had.filter(|h| h.received_at > u.received_at) {
                        *u = had.clone();
                    }
                }
                self.usage = usage;
                vec![]
            }
            // The daemon stored a menu setting: show it.
            Call::SettingsSet { scope, key, value } if scope == "global" => {
                match key.as_str() {
                    "permission_timeout_secs" => self.timeout_secs = value.as_u64(),
                    "model" => self.model_name = value.as_str().map(str::to_string),
                    ON_TIMEOUT => self.on_timeout = value.as_str().map(str::to_string),
                    QUESTIONS_WAIT => self.questions_wait = value.as_bool(),
                    _ => {}
                }
                vec![]
            }
            Call::FolderGet { project_id, driver } => match parse(value) {
                Some(record) => self.folder_read(&record),
                None => {
                    self.unread(call);
                    self.drop_folder_ask(*project_id, *driver);
                    vec![]
                }
            },
            Call::FolderAnswer {
                project_id,
                driver,
                claude,
                ..
            } => match parse(value) {
                // The files changed while the card showed, and it was a yes: now to what they hold.
                Some(record @ clerse_protocol::FolderSettings { claude: None, .. }) => {
                    self.folder_read(&record)
                }
                _ => self.folder_answered(FolderAnswered {
                    project_id: *project_id,
                    driver: *driver,
                    claude: *claude,
                }),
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
                    // Keep the list it had rather than show every rule gone.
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

    pub fn apply(&mut self, event: Event) {
        let made = matches!(event, Event::NodeCreated { .. });
        match event {
            // An agent's own chat is no chat of the canvas.
            Event::NodeCreated { node } | Event::NodeUpdated { node }
                if node.content.agent_id.is_some() =>
            {
                self.agent_chats.upsert(node);
            }
            Event::NodeCreated { node } | Event::NodeUpdated { node } => {
                if Some(node.project_id) == self.project {
                    let id = node.id;
                    // One that comes back can part a window: which one each chain continues is
                    // asked again.
                    if made && self.index_of(id).is_none() && self.nodes.iter().any(|n| n.id > id) {
                        self.modes_asked.clear();
                    }
                    // A turn starting (its streaming reply appears): follow it, but only in
                    // Normal mode: not under the user's cursor while typing, nor away from a
                    // request card they are answering.
                    let starts = node.role == Role::Assistant
                        && node.status == NodeStatus::Streaming
                        && self.index_of(id).is_none()
                        && self.mode == Mode::Normal;
                    let cut_from = node.content.detached_from;
                    if node.status != NodeStatus::Draft || made && self.index_of(id).is_none() {
                        self.mode_not_due(id);
                    }
                    self.keep_plan(&node);
                    self.upsert(node);
                    self.first_mode_moves();
                    // `/clear` closed the branch the selection was in (it stood in place at a
                    // counter): the cleared window has it, as nothing in a closed chat can.
                    if let Some(tip) = cut_from.and_then(|w| self.own_line(w)).map(|l| l.tip)
                        && self.selected.and_then(|s| self.root_of(s)) == Some(id)
                        && self.is_off_canvas(id)
                    {
                        self.select(Some(tip));
                    }
                    if starts {
                        self.turn_started(id);
                    } else if self.selected.is_none() {
                        // An empty project filled from elsewhere: land on it.
                        self.select(Some(id));
                    }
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
                    } // else one before it was missed: `node_updated` has them all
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
                // A node read while the reply runs may have the call already.
                if let Some(n) = self.node_mut(node_id)
                    && n.content.tools.iter().all(|t| t.id != id)
                {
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
                    t.is_error = is_error;
                    t.stopped = stopped;
                    t.finished_at = finished_at;
                    t.files = files;
                }
            }
            // The call's `result` has the output once it ends; no CLI we run sends it before.
            Event::ToolOutput { .. } => {}
            Event::ControlRequest(req) => {
                // Any project: the daemon routes these to every connection.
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
                // The node learns the typed outcome now; `node_updated` at turn end says the same.
                // In the message that asked, or its agent's: another chat's call may have the same id.
                // The request itself can be forgotten: this comes again if the yes was never heard.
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
                let Some(req) = self.drop_permission(&request_id).or(answered) else {
                    return;
                };
                // Over Waiting, its say line tells (menu.js 503).
                if outcome == Some(PermissionOutcome::TimedOut) {
                    crate::hub::live::timed_out(&mut self.menu, &req, self.home.as_deref());
                }
                // The tool's line shows the user's answer. What else ended the request is said in
                // the window that asked, and nowhere else.
                let answered = allowed
                    || wrote
                    || outcome == Some(PermissionOutcome::Deferred)
                    || matches!(&reason[..], "" | "denied");
                if !answered {
                    let away = is_question(&req) && outcome == Some(PermissionOutcome::TimedOut);
                    self.status = match away {
                        true => "no answer in time: the agent decides".into(),
                        false => format!("denied: {reason}"),
                    };
                    self.scope_status(req.node_id);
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
                    self.scope_status(node_id);
                } else {
                    self.status.clear();
                }
            }
            // The breakdown is fetched by the view layer (`chat/live.rs`) with `context.usage`.
            Event::ContextUsage { .. } => {}
            Event::PlanUpdated { node_id, tasks } => {
                self.plans.insert(node_id, tasks);
            }
            Event::AsideUpdated { aside } => {
                if Some(aside.project_id) == self.project {
                    // The canvas has no pane for btw: a finished answer shows on the
                    // status line (review-5 #11). Only the streaming -> finished step says it.
                    let was_streaming = self
                        .asides
                        .iter()
                        .any(|a| a.id == aside.id && a.status == NodeStatus::Streaming);
                    if was_streaming && aside.status != NodeStatus::Streaming {
                        self.status = match (&aside.status, &aside.content.error) {
                            (NodeStatus::Error, Some(e)) => format!("side question failed: {e}"),
                            _ => {
                                let words =
                                    crate::btw::answer_start(&aside.content.text, false, 160);
                                format!("btw: {words}")
                            }
                        };
                    }
                    self.upsert_aside(aside);
                }
            }
            Event::ProjectUpdated { project } => {
                // A workspace changes in place (collection, archive).
                let id = project.id;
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
            // It also lets go what waited for it, which has calls to send: `Live::on_incoming`.
            Event::FolderAnswered(_) => {}
            Event::UsageUpdated { usage } => {
                match (self.usage.iter_mut()).find(|u| u.account_id == usage.account_id) {
                    Some(u) => *u = usage,
                    None => self.usage.push(usage),
                }
            }
            Event::AccountsUpdated { accounts } => {
                // Another folder is another login: what the old one used says nothing about it.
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
            Event::NodeDeleted { node_id } => self.drop_subtree(node_id),
            Event::ViewUpdated { view } => self.upsert_view(view),
            Event::ViewDeleted { view_id } => self.views.retain(|v| v.id != view_id),
            Event::ChatCommandsUpdated {
                node_id,
                account_id,
                commands,
            } => {
                self.remember_commands((node_id, account_id), commands);
            }
            // Only for a chat of the open project: a late event of the one left behind would
            // keep a running agent (and the clock) alive.
            Event::AgentUpdated { agent } => {
                if self.nodes.iter().any(|n| n.id == agent.chat_id) {
                    self.agents.update(agent);
                }
            }
            Event::ShellUpdated { shell } => {
                if shell.status != clerse_protocol::ShellStatus::Running {
                    self.running_shells.retain(|s| s.id != shell.id);
                }
                if self.nodes.iter().any(|n| n.id == shell.chat_id) {
                    self.shells.update(shell);
                }
            }
            // Both name a window head, which is its own window's head.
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
                    n.content.end = reason.or(n.content.end);
                }
                if reason == Some(EndReason::Cancelled) {
                    self.status.clear(); // the reply says "stopped"
                } else {
                    self.set_error(message);
                }
            }
        }
    }
}

/// A list whose answer does not read is a refused one: as an empty list it would clear the canvas and
/// say that nothing is there.
fn readable(call: &Call, result: Result<Value, RpcError>) -> Result<Value, RpcError> {
    use serde::Deserialize;
    let reads = |v: &Value| match call {
        Call::NodeList { .. } => Vec::<Node>::deserialize(v).is_ok(),
        Call::ViewList { .. } => Vec::<clerse_protocol::View>::deserialize(v).is_ok(),
        Call::AsideList { .. } => Vec::<Aside>::deserialize(v).is_ok(),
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

/// Appends a streamed `piece` that starts at byte `offset` of the whole text, without what `have`
/// has of it already (`node.list` was read after the daemon wrote it). No offset: all of it is new.
/// One that does not follow on `have` came after a gap: the list that is on its way has it.
pub(super) fn push_new(have: &mut String, piece: &str, offset: Option<u32>) {
    let offset = offset.map_or(have.len(), |o| o as usize);
    let Some(had) = have.len().checked_sub(offset) else {
        return;
    };
    have.push_str(piece.get(had..).unwrap_or_default());
}

/// The node a turn call goes from (`turn.send` continues it, `turn.resend` asks it again).
pub(super) fn turn_from(call: &Call) -> Option<NodeId> {
    match call {
        Call::TurnSend { node_id, .. } | Call::TurnResend { node_id, .. } => Some(*node_id),
        _ => None,
    }
}
