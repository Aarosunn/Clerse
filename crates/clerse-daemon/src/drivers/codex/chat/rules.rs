use crate::drivers::Folders;
use crate::drivers::claude::truncate;
use std::fs::OpenOptions;
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const MOST_CODEX_READS: usize = 32 * 1024;

pub(super) fn not_read_by_codex(folders: &Folders) -> Result<Option<String>, String> {
    let Some(clerse) = (folders.clerse.as_ref()).filter(|_| !folders.works_in_clerse()) else {
        return Ok(None);
    };
    let file = clerse.real().join("AGENTS.md");
    let rules = text_of(&file).map_err(|e| {
        let file = file.display();
        format!("The project's rules in {file} cannot be read: {e}. Nothing was sent.")
    })?;
    let rules = Some(rules.trim().to_owned()).filter(|rules| !rules.is_empty());
    let all: Vec<_> = rules.into_iter().chain(folders.where_rules_go()).collect();
    Ok((!all.is_empty()).then(|| all.join("\n\n")))
}

fn text_of(file: &Path) -> io::Result<String> {
    let waits_for_nobody = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(file);
    let file = match waits_for_nobody {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(e),
    };
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("it is not a file"));
    }
    let mut start = vec![];
    file.take(MOST_CODEX_READS as u64 + 1)
        .read_to_end(&mut start)?;
    Ok(truncate(
        String::from_utf8_lossy(&start).into_owned(),
        MOST_CODEX_READS,
    ))
}
