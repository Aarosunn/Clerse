use std::fs::File;
use std::path::Path;

pub(in crate::app::client) struct Programs;

impl Programs {
    pub(in crate::app::client) fn in_folder(_folder: &Path) -> Result<Programs, String> {
        Err("not built".into())
    }
}

pub(super) fn needed_glibc(_program: &File) -> Result<(u32, u32), String> {
    Err("not built".into())
}

pub(super) fn number(_said: &str) -> Option<(u32, u32)> {
    None
}
