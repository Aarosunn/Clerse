use super::daemon::{CONNECTED, READY};
use super::lost::Of;
use super::*;
use crate::app::client::updates::{Comes, Coming, Told, canvas_lists, common_lists};
use clerse_protocol::{CatchUp, EventMsg, ReadUpTo, Resumed};

impl Model {
    pub(super) fn numbered(&mut self, mut calls: Vec<Call>) -> Vec<Call> {
        let common = self.updates.common().cloned();
        let open = (self.project)
            .filter(|id| self.projects.iter().any(|p| p.id == *id) && self.start_call().is_none());
        let (Some(place), Some(id)) = (common, open) else {
            self.forget_asked();
            self.updates.drops_canvas();
            self.updates.reads_common();
            for list in common_lists() {
                if !calls.contains(&list) {
                    calls.push(list);
                }
            }
            return calls;
        };
        calls.retain(|call| !common_lists().contains(call));
        for call in &mut calls {
            if let Call::NodeList { project_id } = *call {
                *call = self.catches_up_copy(project_id);
            }
        }
        let mut first = self.open_project(id);
        if let Some(Call::EventsResume { common, .. }) = first.first_mut() {
            *common = Some(place);
        }
        first.append(&mut calls);
        first
    }

    pub(super) fn hears_canvas(&mut self, project_id: ProjectId) -> Vec<Call> {
        let after = self.updates.canvas(project_id).cloned();
        let has_place = after.is_some();
        let resume = Call::EventsResume {
            project_id: Some(project_id),
            common: None,
            projects: (after.into_iter())
                .map(|after| ReadUpTo { project_id, after })
                .collect(),
        };
        let mut calls = vec![resume, Call::CopyList { project_id }];
        if has_place {
            calls.push(Call::CanvasGet { project_id });
        } else {
            self.updates.reads_canvas(project_id);
            calls.extend(canvas_lists(project_id));
        }
        calls
    }

    pub fn connects(&mut self, told: Told) -> Vec<Call> {
        self.updates.connects(told);
        if !self.updates.can_go_on(self.project) {
            self.forget_asked();
        }
        self.on_connected()
    }

    fn reads_canvas(&mut self, project_id: ProjectId) -> [Call; 6] {
        self.forget_asked();
        self.updates.reads_canvas(project_id);
        canvas_lists(project_id)
    }

    pub(super) fn forget_asked(&mut self) {
        self.modes_asked.clear();
        self.inboxes_grow_old();
        self.commands_asked.clear();
        self.agents.forget_asked();
        self.shells.forget_asked();
        self.agent_chats.forget_asked();
        self.updates.asked_again.clear();
    }

    pub(super) fn not_answered_read(&mut self, call: &Call) {
        match call {
            Call::ChatGetMode { node_id } => _ = self.modes_asked.remove(node_id),
            Call::ChatCommands {
                node_id,
                account_id: Some(account),
            } => _ = self.commands_asked.remove(&(*node_id, *account)),
            Call::AgentList { node_id } => self.agents.ask_again(*node_id),
            Call::ShellList { node_id } => self.shells.ask_again(*node_id),
            Call::AgentNodes { agent_id } => self.agent_chats.ask_again(*agent_id),
            Call::MessageInbox { node_id } => self.inbox_not_read(*node_id),
            Call::ContextUsage { .. } | Call::PlanGet { .. } => {
                self.updates.asked_again.push(call.clone());
            }
            Call::ViewCreate { .. }
            | Call::ViewUpdate { .. }
            | Call::ViewDelete { .. }
            | Call::ViewRestore { .. } => self.updates.views_unsure = true,
            _ => {}
        }
    }

    pub fn list_answered(&mut self, req: u64, call: &Call, read: bool) {
        let failed = self.lists_again.contains(call) || self.lists_failed.contains(call);
        let open = self.project;
        self.updates.answered(req, call, read && !failed, open);
    }

    pub(super) fn resumed(&mut self, call: &Call, result: Result<Value, RpcError>) -> Vec<Call> {
        let Call::EventsResume {
            project_id,
            common,
            projects,
        } = call
        else {
            return vec![];
        };
        let answer = result.ok().and_then(parse::<Resumed>);
        let coming = (answer.as_ref()).and_then(|a| self.updates.what_comes(call, a));
        let (Some(answer), Some(coming)) = (answer, coming) else {
            let copy = projects.first().filter(|_| project_id.is_none());
            return match (copy, project_id) {
                (Some(copy), _) => self.reads_copy(copy.project_id),
                (None, Some(_)) if common.is_some() => self.reads_all(),
                (None, Some(id)) => {
                    let subscribes = std::iter::once(Call::EventsSubscribe { project_id: *id });
                    let lists = (!projects.is_empty()).then(|| self.reads_canvas(*id));
                    subscribes.chain(lists.into_iter().flatten()).collect()
                }
                (None, None) => vec![],
            };
        };
        if let Some(copy) = projects.first().filter(|_| project_id.is_none())
            && coming.copy.is_none()
        {
            self.updates.resumed(&answer, coming);
            self.requests_are(answer.permissions);
            return match answer.projects.iter().any(|p| p.is == CatchUp::Gone) {
                true => vec![],
                false => self.reads_copy(copy.project_id),
            };
        }
        let places = common.iter().chain(projects.iter().map(|p| &p.after));
        if places.into_iter().any(|p| p.run != answer.at.run) {
            self.daemon_started_anew();
        }
        let is_other = answer.common == Some(CatchUp::Other)
            || answer.projects.iter().any(|p| p.is == CatchUp::Other);
        let reads_all = common.is_some() && !coming.common || is_other;
        if coming.common {
            for (id, since) in std::mem::take(&mut self.updates.activity) {
                self.activity.entry(id).or_insert(since);
            }
        }
        self.updates.resumed(&answer, coming);
        self.requests_are(answer.permissions);
        if is_other {
            self.updates.drops_copies();
        }
        match *project_id {
            _ if reads_all => self.reads_all(),
            Some(project_id) if Some(project_id) == self.project => {
                self.answered_all(&Call::EventsSubscribe { project_id }, true, vec![])
            }
            _ => vec![],
        }
    }

    fn reads_all(&mut self) -> Vec<Call> {
        self.forget_asked();
        self.updates.drops_canvas();
        self.updates.reads_common();
        self.updates.activity.clear();
        self.subscribed = None;
        self.menu_list_pending = false;
        common_lists().into()
    }

    pub(super) fn catches_up_copy(&self, project_id: ProjectId) -> Call {
        let resume = self.updates.resume_of(project_id);
        let is_here = self.menu_nodes.contains_key(&project_id);
        (resume.filter(|_| is_here)).unwrap_or(Call::NodeList { project_id })
    }

    fn reads_copy(&mut self, project_id: ProjectId) -> Vec<Call> {
        self.updates.drops_copy(project_id);
        vec![Call::NodeList { project_id }]
    }

    fn daemon_started_anew(&mut self) {
        self.commands_asked.clear();
        for n in self.nodes.iter_mut().chain(self.agent_chats.nodes_mut()) {
            n.content.coming = None;
        }
    }

    pub fn takes(&mut self, msg: &EventMsg) -> bool {
        match self.updates.comes(msg.n) {
            Comes::Over => false,
            Comes::Now => true,
            Comes::Missed => !self.missed_elsewhere(&msg.event),
        }
    }

    fn missed_elsewhere(&mut self, event: &Event) -> bool {
        let open = self.project;
        let Some(coming) = self.updates.coming() else {
            return false;
        };
        if let Some(copy) = coming.copy.filter(|id| Some(*id) != open) {
            self.copy_hears(copy, event);
            return true;
        }
        if let Event::ChatWiped { project_id, .. } = event
            && Some(*project_id) == open
        {
            coming.wiped = true;
        }
        coming.wiped
    }

    fn copy_hears(&mut self, project: ProjectId, event: &Event) {
        let Some(nodes) = self.menu_nodes.get_mut(&project) else {
            return;
        };
        match event {
            Event::NodeCreated { node } | Event::NodeUpdated { node }
                if node.project_id == project && node.content.agent_id.is_none() =>
            {
                match nodes.iter_mut().find(|n| n.id == node.id) {
                    Some(n) => n.clone_from(node),
                    None => nodes.push(node.clone()),
                }
            }
            Event::NodeDeleted { node_id } => {
                let mut gone: HashSet<NodeId> =
                    (crate::derive::attempts_of(nodes, *node_id).into_iter()).collect();
                while let Some(under) = (nodes.iter()).find(|n| {
                    !gone.contains(&n.id) && n.parent_id.is_some_and(|p| gone.contains(&p))
                }) {
                    gone.insert(under.id);
                }
                nodes.retain(|n| !gone.contains(&n.id));
            }
            Event::AgentUpdated { agent } => {
                self.folder_wait(agent);
                self.running_known(std::slice::from_ref(agent));
            }
            _ => {}
        }
    }

    pub fn with_seen(&self, call: &Call) -> Call {
        self.updates.with_seen(call, self.project)
    }

    pub fn all_in(&mut self) -> Option<Vec<Call>> {
        let coming = self.updates.is_all_in()?;
        Some(self.caught_up(coming))
    }

    fn caught_up(&mut self, coming: Coming) -> Vec<Call> {
        if coming.unread {
            return self.reads_all();
        }
        let mut calls = vec![];
        if coming.common {
            calls.extend(self.common_is_in());
        }
        if let Some((id, is_missed)) = coming.open {
            match is_missed && !coming.wiped {
                true => calls.extend(self.canvas_is_in(id)),
                false => calls.extend(self.reads_canvas(id)),
            }
        }
        if let Some(id) = coming.copy {
            calls.extend(self.copy_is_in(id));
        }
        if coming.common && self.view == View::Menu {
            calls.extend(self.load_others(self.project));
        }
        calls
    }

    fn common_is_in(&mut self) -> Vec<Call> {
        if self.closed.is_none() && self.status == CONNECTED {
            self.status = READY.into();
        }
        let common = |of: &Of| matches!(of, Of::Canvas(..) | Of::Account(_) | Of::Collection(_));
        self.show_theirs(common);
        self.heard_of(common);
        let mut calls = vec![];
        let [projects, lists @ ..] = common_lists();
        for list in lists.into_iter().chain([projects]) {
            let next = match list {
                Call::ScheduleList {} => self.schedules_stand(),
                _ => vec![],
            };
            calls.extend(self.answered_all(&list, true, next));
        }
        calls
    }

    fn canvas_is_in(&mut self, project_id: ProjectId) -> Vec<Call> {
        let chats: HashSet<NodeId> = self.nodes.iter().map(|n| n.id).collect();
        self.show_theirs(|of| matches!(of, Of::Chat(id, _) if chats.contains(id)));
        self.canvas_stands();
        let mut calls = vec![];
        let mut next = self.list_nodes(project_id, self.nodes.clone());
        next.retain(|c| !matches!(c, Call::PlanGet { .. }));
        calls.extend(self.answered_all(&Call::NodeList { project_id }, true, next));
        self.ask_for_unknown_chats_here();

        let asides = Call::AsideList { project_id };
        self.asides_stand(project_id);
        calls.extend(self.answered_all(&asides, true, vec![]));

        let views = Call::ViewList { project_id };
        if self.updates.views_unsure || self.cards_differ() {
            calls.push(views);
        } else {
            self.views_stand();
            calls.extend(self.answered_all(&views, true, vec![]));
        }
        calls.extend(self.answered_all(&Call::RepoList { project_id }, true, vec![]));
        let again = std::mem::take(&mut self.updates.asked_again);
        calls.extend(again.into_iter().filter(|c| {
            matches!(c, Call::ContextUsage { node_id } | Call::PlanGet { node_id }
                if self.index_of(*node_id).is_some())
        }));
        calls
    }

    fn copy_is_in(&mut self, project_id: ProjectId) -> Vec<Call> {
        let Some(nodes) = self.menu_nodes.get(&project_id) else {
            return self.reads_copy(project_id);
        };
        let chats: HashSet<NodeId> = nodes.iter().map(|n| n.id).collect();
        self.show_theirs(|of| matches!(of, Of::Chat(id, _) if chats.contains(id)));
        let nodes = self.menu_nodes.remove(&project_id).unwrap_or_default();
        let order: Vec<Node> = (preorder(&nodes).into_iter())
            .map(|(i, _)| nodes[i].clone())
            .collect();
        let next = self.list_nodes(project_id, order);
        self.answered_all(&Call::NodeList { project_id }, true, next)
    }
}
