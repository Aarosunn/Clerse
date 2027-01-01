use super::scene::DiffRows;
use clerse_theme::components::CopyFoot;
use gpui::SharedString;
use std::sync::Arc;

#[derive(Debug, PartialEq)]
pub struct ChangedFile {
    pub path: SharedString,
    pub new_file: bool,
    pub added: usize,
    pub removed: usize,
    pub rows: DiffRows,
}

#[derive(Debug, Clone)]
pub struct ChangedFiles {
    pub files: Arc<[ChangedFile]>,
    pub left_out: usize,
}

impl PartialEq for ChangedFiles {
    fn eq(&self, other: &Self) -> bool {
        self.left_out == other.left_out
            && (Arc::ptr_eq(&self.files, &other.files) || self.files == other.files)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CopyChanges {
    pub files: Option<ChangedFiles>,
    pub uncommitted: bool,
    pub into: Option<SharedString>,
    pub foot: CopyFoot,
}

impl CopyChanges {
    pub const NOT_READ: CopyChanges = CopyChanges {
        files: None,
        uncommitted: false,
        into: None,
        foot: CopyFoot::Off(vec![]),
    };

    pub fn count(&self) -> Option<usize> {
        let changed = self.files.as_ref()?;
        Some(changed.files.len() + changed.left_out)
    }
}
