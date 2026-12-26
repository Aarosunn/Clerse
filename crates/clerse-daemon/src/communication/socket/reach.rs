use super::forwards;
use crate::App;
use crate::data::store::DbResult;
use clerse_protocol::{CanvasChat, CanvasChats, Event, NodeId, ProjectId, ViewId};
use rusqlite::OptionalExtension;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Reach {
    canvas: Option<ProjectId>,
    guests: Vec<CanvasChat>,
    chat_of: HashMap<NodeId, Option<NodeId>>,
    views: HashSet<ViewId>,
}

fn read<T>(what: DbResult<T>) -> Option<T> {
    what.optional().unwrap_or_else(|e| {
        eprintln!("clerse-daemon: could not read whom an event is for: {e}");
        None
    })
}

impl Reach {
    pub(super) fn listen(&mut self, app: &App, canvas: Option<ProjectId>) {
        if canvas == self.canvas {
            return;
        }
        *self = Self {
            canvas,
            ..Self::default()
        };
        if let Some(chats) = canvas.and_then(|id| read(app.store.canvas_chats(id))) {
            self.stand_here(app, &chats);
        }
    }

    pub(super) fn forwards(&mut self, app: &App, from: ProjectId, event: &Event) -> bool {
        if let Event::CanvasChatsUpdated { canvas } = event
            && Some(canvas.project_id) == self.canvas
        {
            self.stand_here(app, canvas);
        }
        forwards(self.canvas, from, event)
            || self.guests.iter().any(|g| g.folder_id == from) && self.is_of_guest(app, event)
    }

    fn stand_here(&mut self, app: &App, canvas: &CanvasChats) {
        let is_guest = |c: &&CanvasChat| c.folder_id != canvas.project_id;
        self.guests = canvas.chats.iter().filter(is_guest).copied().collect();
        self.chat_of.clear();
        self.views.clear();
        let folders: HashSet<ProjectId> = self.guests.iter().map(|g| g.folder_id).collect();
        for folder in folders {
            for (view, nodes) in read(app.store.views_at(folder)).unwrap_or_default() {
                if self.is_guests(app, nodes) {
                    self.views.insert(view);
                }
            }
        }
    }

    fn is_guests(&mut self, app: &App, nodes: [Option<NodeId>; 2]) -> bool {
        nodes.into_iter().flatten().any(|node| {
            let chat =
                (self.chat_of.entry(node)).or_insert_with(|| read(app.store.agents_chat(node)));
            chat.is_some_and(|chat| self.guests.iter().any(|g| g.chat_id == chat))
        })
    }

    fn is_of_guest(&mut self, app: &App, event: &Event) -> bool {
        let node = match event {
            Event::NodeCreated { node } | Event::NodeUpdated { node } => Some(node.id),
            Event::NodeDeleted { node_id }
            | Event::AssistantDelta { node_id, .. }
            | Event::ThinkingDelta { node_id, .. }
            | Event::Compaction { node_id, .. }
            | Event::ContextFill { node_id, .. }
            | Event::ToolComing { node_id, .. }
            | Event::ToolUse { node_id, .. }
            | Event::ToolResult { node_id, .. }
            | Event::ToolOutput { node_id, .. }
            | Event::Result { node_id, .. }
            | Event::ContextUsage { node_id, .. }
            | Event::PlanUpdated { node_id, .. }
            | Event::SavedPromptsUpdated { node_id, .. }
            | Event::ChatCommandsUpdated { node_id, .. }
            | Event::ChatModeUpdated { node_id, .. }
            | Event::ChatCleared { node_id, .. } => Some(*node_id),
            Event::Error { node_id, .. } => *node_id,
            Event::AgentUpdated { agent } => Some(agent.chat_id),
            Event::ShellUpdated { shell } => Some(shell.chat_id),
            Event::AsideUpdated { aside } => {
                return self.is_guests_aside(app, aside.node_id, aside.view_id);
            }
            Event::AsideDelta { aside_id, .. } | Event::AsideDeleted { aside_id } => {
                let at = read(app.store.aside_at(*aside_id));
                return at.is_some_and(|(node, view)| self.is_guests_aside(app, node, view));
            }
            Event::ViewUpdated { view } => {
                let was = self.views.remove(&view.id);
                let is = self.is_guests(app, [view.node_id, view.linked_id]);
                return is && self.views.insert(view.id) || was;
            }
            Event::ViewDeleted { view_id } => return self.views.contains(view_id),
            Event::ControlRequest(_)
            | Event::PermissionDeadline { .. }
            | Event::PermissionResolved { .. }
            | Event::ProjectUpdated { .. }
            | Event::CollectionsUpdated { .. }
            | Event::ProjectActivity { .. }
            | Event::AllowRulesUpdated { .. }
            | Event::FolderAnswered(_)
            | Event::AccountsUpdated { .. }
            | Event::UsageUpdated { .. }
            | Event::CanvasChatsUpdated { .. } => None,
        };
        self.is_guests(app, [node, None])
    }

    fn is_guests_aside(&mut self, app: &App, node: Option<NodeId>, view: Option<ViewId>) -> bool {
        self.is_guests(app, [node, None]) || view.is_some_and(|view| self.views.contains(&view))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use crate::features::canvas_chats::{list, set_off};
    use crate::features::clear::clear_window;
    use clerse_protocol::{Agent, NodeContent, NodeStatus, Role, View, ViewItem};
    use serde_json::{Value, json};
    use std::sync::Arc;

    struct Two {
        _dir: tempfile::TempDir,
        app: Arc<App>,
        here: ProjectId,
        there: ProjectId,
    }

    impl Two {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open(&dir.path().join("a.db")).unwrap();
            let project = |path: &str| store.add_project(path, path).unwrap().id;
            let (here, there) = (project("/here"), project("/there"));
            Self {
                _dir: dir,
                app: App::for_test(store),
                here,
                there,
            }
        }

        fn node(&self, parent: Option<NodeId>, role: Role, content: NodeContent) -> NodeId {
            let done = NodeStatus::Done;
            let node = (self.app.store).insert_node(self.there, parent, role, done, content);
            node.unwrap().id
        }

        fn chat(&self) -> [NodeId; 3] {
            let head = NodeContent {
                branch_head: true,
                ..NodeContent::default()
            };
            let chat = self.node(None, Role::User, NodeContent::default());
            let reply = self.node(Some(chat), Role::Assistant, NodeContent::default());
            self.node(Some(reply), Role::User, NodeContent::default());
            [chat, reply, self.node(Some(reply), Role::User, head)]
        }

        fn view(&self, at: Option<NodeId>, linked: Option<NodeId>) -> View {
            let item: ViewItem =
                serde_json::from_value(json!({"kind": "note", "title": "n"})).unwrap();
            let state = clerse_protocol::ViewState::Open;
            (self
                .app
                .store
                .insert_view(self.there, at, linked, state, item))
            .unwrap()
        }

        fn stands_here(&self, chat: NodeId) -> Event {
            self.app.store.use_on_canvas(chat, self.here).unwrap();
            self.told()
        }

        fn told(&self) -> Event {
            let canvas = list(&self.app, self.here).unwrap();
            Event::CanvasChatsUpdated { canvas }
        }

        fn listens(&self) -> Reach {
            let mut reach = Reach::default();
            reach.listen(&self.app, Some(self.here));
            reach
        }

        fn hears(&self, reach: &mut Reach, event: &Event) -> bool {
            let from = match event {
                Event::CanvasChatsUpdated { .. } => crate::NO_PROJECT,
                _ => self.there,
            };
            reach.forwards(&self.app, from, event)
        }
    }

    fn event(kind: &str, fields: Value) -> Event {
        let mut all = json!({"event": kind});
        for (k, v) in fields.as_object().unwrap() {
            all[k] = v.clone();
        }
        serde_json::from_value(all).unwrap()
    }

    #[test]
    fn everything_of_a_guest_is_heard_and_nothing_else_of_its_folder() {
        let two = Two::new();
        let (guest, other) = (two.chat(), two.chat());
        let mut reach = two.listens();
        let store = &two.app.store;
        let all = |[chat, reply, branch]: [NodeId; 3]| -> Vec<Event> {
            let agent = Agent::started(two.there, reply, "call", 1);
            let none = NodeContent::default;
            let (agent, task, _) = store.insert_agent(&agent, none(), none()).unwrap();
            let aside = store
                .insert_aside(two.there, Some(branch), None, "why?")
                .unwrap();
            let id = aside.id;
            let mut all = vec![
                Event::NodeDeleted { node_id: branch },
                Event::AsideUpdated { aside },
                event("aside_delta", json!({"aside_id": id, "text": "x"})),
                Event::AsideDeleted { aside_id: id },
                Event::AgentUpdated { agent },
                event("error", json!({"node_id": reply, "message": "x"})),
            ];
            for at in [chat, reply, branch, task.id] {
                let node = store.get_node(at).unwrap().unwrap();
                all.push(event(
                    "assistant_delta",
                    json!({"node_id": at, "text": "x"}),
                ));
                all.push(Event::NodeUpdated { node });
            }
            all
        };
        let (of_guest, of_other) = (all(guest), all(other));
        for e in &of_guest {
            assert!(!two.hears(&mut reach, e), "it is no guest yet: {e:?}");
        }
        let comes = two.stands_here(guest[0]);
        assert!(two.hears(&mut reach, &comes));
        let folder = event("error", json!({"message": "x"}));
        for reach in [&mut reach, &mut two.listens()] {
            for e in &of_guest {
                assert!(two.hears(reach, e), "{e:?}");
            }
            for e in of_other.iter().chain([&folder]) {
                assert!(!two.hears(reach, e), "{e:?}");
            }
        }
        set_off(&two.app, guest[0], true).unwrap();
        two.hears(&mut reach, &two.told());
        for e in &of_guest {
            assert!(!two.hears(&mut reach, e), "it left: {e:?}");
        }
    }

    #[test]
    fn a_view_is_heard_while_it_is_at_a_guest_and_when_it_goes() {
        let two = Two::new();
        let ([guest, reply, branch], [other, ..]) = (two.chat(), two.chat());
        let linked = two.view(Some(other), Some(branch));
        two.stands_here(guest);
        let mut reach = two.listens();
        let loose = two.view(None, None);
        let made = two.view(Some(reply), None);
        let seen = |v: &View| Event::ViewUpdated { view: v.clone() };
        let gone = |v: &View| Event::ViewDeleted { view_id: v.id };
        assert!(!two.hears(&mut reach, &seen(&loose)) && !two.hears(&mut reach, &gone(&loose)));
        assert!(two.hears(&mut reach, &seen(&made)) && two.hears(&mut reach, &gone(&made)));
        let unlinked = View {
            linked_id: None,
            ..linked
        };
        assert!(two.hears(&mut reach, &seen(&unlinked)), "it was here");
        assert!(!two.hears(&mut reach, &seen(&unlinked)));
        assert!(!two.hears(&mut reach, &gone(&unlinked)));
    }

    #[test]
    fn a_window_of_another_folder_or_of_none_hears_no_guest() {
        let two = Two::new();
        let [guest, reply, _] = two.chat();
        let delta = event("assistant_delta", json!({"node_id": reply, "text": "x"}));
        let comes = two.stands_here(guest);
        let third = two.app.store.add_project("/third", "third").unwrap().id;
        let mut reach = two.listens();
        for elsewhere in [Some(third), None] {
            reach.listen(&two.app, elsewhere);
            two.hears(&mut reach, &comes);
            assert!(!two.hears(&mut reach, &delta));
        }
        reach.listen(&two.app, Some(two.there));
        assert!(two.hears(&mut reach, &delta), "its own folder hears all");
    }
    #[test]
    fn a_branch_that_a_clear_cut_loose_is_heard_by_its_own_place() {
        let two = Two::new();
        let [guest, _, branch] = two.chat();
        let delta = |at: NodeId| event("assistant_delta", json!({"node_id": at, "text": "x"}));
        two.stands_here(guest);
        let mut reach = two.listens();
        assert!(two.hears(&mut reach, &delta(branch)));
        clear_window(&two.app, guest).unwrap();
        two.app.store.use_on_canvas(branch, two.there).unwrap();
        two.hears(&mut reach, &two.told());
        assert!(!two.hears(&mut reach, &delta(branch)));
        assert!(two.hears(&mut reach, &delta(guest)));
    }
}
