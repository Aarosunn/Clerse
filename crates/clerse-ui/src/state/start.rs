//! What the live app shows first: the menu's Home, or the canvas of the folder it was started in.

use super::*;

/// The folder the app was started in, until its canvas is there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Opening {
    /// Not asked for yet, or not answered.
    Folder(String),
    /// Its workspace is open; its chats and its canvas are on their way.
    Canvas(ProjectId),
}

/// How a workspace came to the chat that is selected when it opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum OpenedOn {
    /// Somebody chose it since.
    #[default]
    Picked,
    /// Nothing is known yet: the newest one.
    Newest,
    /// It was selected when the workspace was last left.
    Last,
}

impl Model {
    /// The saved canvas is here: the chat that was selected on it is selected again, at its end,
    /// unless one was picked meanwhile or it is gone.
    pub(super) fn select_last(&mut self) {
        let last = self.layout.as_ref().and_then(|l| l.selected);
        let (OpenedOn::Newest, Some(last)) = (self.opened_on, last) else {
            return;
        };
        if self.select_window(last) {
            self.opened_on = OpenedOn::Last;
        }
    }

    /// Select the window whose first message is `head`, at its newest message that shows. `false`:
    /// it is not on the canvas.
    pub(crate) fn select_window(&mut self, head: NodeId) -> bool {
        let shown: Vec<NodeId> = self.shown().iter().map(|&i| self.nodes[i].id).collect();
        let tip = self.own_line(head).map(|l| l.tip);
        let to = (tip.into_iter().chain([head])).find(|id| shown.contains(id));
        self.select(to);
        to.is_some()
    }

    /// The first screen is the menu's Home: the first connection then loads every project for it,
    /// not only the current one.
    pub fn start_in_menu(&mut self) {
        self.view = View::Menu;
        self.menu.opened();
    }

    /// The first screen is the canvas of `folder`, empty until a daemon has opened it.
    pub fn start_in_folder(&mut self, folder: String) {
        self.view = View::Canvas;
        self.opening = Some(Opening::Folder(folder));
    }

    /// What the app was started for is there to show, or can't come: the splash may leave.
    pub fn ready(&self) -> bool {
        self.unreachable.is_some() || (self.loaded && self.opening.is_none())
    }

    /// The daemon is to open the folder the app was started in: known, new or archived, it says.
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

    /// The folder can't be opened (removed since the start): the user picks one on Home, which
    /// says why.
    pub(super) fn start_refused(&mut self) {
        self.opening = None;
        self.start_in_menu();
    }

    /// The last answer about the workspace `id` is in (`canvas.get`, after its chats). One without
    /// a chat is there to write in: its text box has the keys.
    pub(super) fn start_loaded(&mut self, id: ProjectId) {
        if self.opening != Some(Opening::Canvas(id)) {
            return;
        }
        self.opening = None;
        if self.shown().is_empty() && self.view == View::Canvas {
            self.enter_mode(Mode::Insert);
        }
    }
}
