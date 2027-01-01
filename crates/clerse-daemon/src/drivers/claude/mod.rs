//! Driving `claude -p`. What it prints: `dev/fixtures/claude/README.md`.

use crate::data::store::ModelList;
use clerse_protocol::{Capabilities, Model, PermissionMode};

mod coming;
mod command;
mod lines;
mod parser;
mod phone;
mod process;
mod remote;
mod session;
mod talk;
#[cfg(test)]
mod tests;
mod translate;

pub(crate) use command::{CONFIG_DIR_ENV, LABEL, build_of, claude_bin, installed, is_only_ours};
#[cfg(test)]
pub(crate) use lines::answer_line;
pub(crate) use parser::{
    CliEvent, RowOrigin, RowRead, SessionRow, classify, is_refused, kept_and_whole, row_origins,
    session_events, session_rows, stopped_by_words, task_change, truncate,
};
pub(crate) use session::{CHANGED_AT_START, ClaudeSession, Held};

const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        modes: vec![PermissionMode::Auto, PermissionMode::Bypass],
        plan: true,
        images: true,
        asides: true,
        agents: true,
        shells: true,
    }
}

pub(crate) fn aliases() -> ModelList {
    let model = |id: &str, name: &str| Model {
        id: id.into(),
        name: name.into(),
        efforts: EFFORTS.map(Into::into).into(),
    };
    ModelList {
        offered: vec![
            model("fable", "Fable"),
            model("opus", "Opus"),
            model("sonnet", "Sonnet"),
            model("haiku", "Haiku"),
        ],
        older: vec![],
    }
}

pub(crate) fn in_order(mut list: ModelList) -> ModelList {
    let known = aliases().offered;
    let place = |m: &Model| known.iter().position(|k| k.id == m.id);
    (list.offered).sort_by_key(|m| place(m).unwrap_or(known.len()));
    list
}
