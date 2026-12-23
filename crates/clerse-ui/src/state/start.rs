//! What the live app shows first: the menu's Home, or the canvas of the folder it was started in
//! (ADR 0034).

use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Opening {
    Folder(String),
    Canvas(ProjectId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum OpenedOn {
    #[default]
    Picked,
    Newest,
    Last,
}

impl Model {
    pub(super) fn select_last(&mut self) {
        let last = self.layout.as_ref().and_then(|l| l.selected);
        let (OpenedOn::Newest, Some(last)) = (self.opened_on, last) else {
            return;
        };
        if self.select_window(last) {
            self.opened_on = OpenedOn::Last;
        }
    }

    pub(crate) fn select_window(&mut self, head: NodeId) -> bool {
        let shown: Vec<NodeId> = self.shown().iter().map(|&i| self.nodes[i].id).collect();
        let tip = self.own_line(head).map(|l| l.tip);
        let to = (tip.into_iter().chain([head])).find(|id| shown.contains(id));
        self.select(to);
        to.is_some()
    }

    pub fn start_in_menu(&mut self) {
        self.view = View::Menu;
        self.menu.opened();
    }

    pub fn start_in_folder(&mut self, folder: String) {
        self.view = View::Canvas;
        self.opening = Some(Opening::Folder(folder));
    }

    pub fn ready(&self) -> bool {
        self.unreachable.is_some() || (self.loaded && self.opening.is_none())
    }

    pub(super) fn start_call(&self) -> Option<Call> {
        match &self.opening {
            Some(Opening::Folder(path)) => Some(Call::ProjectAdd {
                path: path.clone(),
                collection_id: None,
            }),
            _ => None,
        }
    }

    pub(super) fn start_opened(&mut self, project: Project) -> Vec<Call> {
        let id = project.id;
        self.projects.retain(|p| p.id != id);
        self.projects.push(project);
        self.projects.sort_by_key(|p| p.id);
        let calls = self.open_project(id);
        self.opening = Some(Opening::Canvas(id));
        self.status = "ready — ? for keys".into();
        calls
    }

    pub(super) fn start_refused(&mut self) {
        self.opening = None;
        self.start_in_menu();
    }

    pub(super) fn start_loaded(&mut self, id: ProjectId) {
        let is_start = self.opening == Some(Opening::Canvas(id));
        if is_start {
            self.opening = None;
        }
        let picked = self.writes_when_loaded.take() == Some(id);
        if is_start || picked {
            self.write_first();
        }
    }

    pub(super) fn write_in_new(&mut self, id: ProjectId) {
        if self.project == Some(id) && self.layout.is_some() {
            self.write_first();
        } else {
            self.writes_when_loaded = Some(id);
        }
    }

    fn write_first(&mut self) {
        if self.shown().is_empty() && self.view == View::Canvas && self.mode == Mode::Normal {
            self.enter_mode(Mode::Insert);
        }
    }
}
