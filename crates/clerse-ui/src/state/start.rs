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

impl Model {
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
