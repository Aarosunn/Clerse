//! Driving `claude -p`. What it prints: `dev/fixtures/claude/README.md`.

use crate::data::store::ModelList;
use clerse_protocol::{Capabilities, Model, PermissionMode};

mod coming;
mod command;
mod lines;
mod parser;
mod process;
mod session;
mod talk;
#[cfg(test)]
mod tests;
mod translate;

pub(crate) use command::{CONFIG_DIR_ENV, build_of, claude_bin, installed};
#[cfg(test)]
pub(crate) use lines::answer_line;
pub(crate) use parser::{kept_output, truncate};
pub(crate) use session::{CHANGED_AT_START, ClaudeSession, Held};

const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        modes: vec![PermissionMode::Auto, PermissionMode::Bypass],
        thinking: true,
        plan: true,
        questions: true,
        images: true,
        cost: true,
        context_categories: true,
        asides: true,
        live_output: false,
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
