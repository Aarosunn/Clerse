//! Driving `claude -p`: building the command (`command`), its process (`process`), parsing its
//! stream-json stdout (`parser`) and telling it as neutral events (`translate`), writing its stdin
//! (`lines`) when it may be written (`talk`); all of it together is one conversation (`session`). What a turn does with it:
//! `execution/turn.rs`.
//!
//! Wire format verified against claude 2.1.332, and re-checked on 2.1.339 by the captures listed
//! in `dev/fixtures/claude/README.md` (replayed in `tests.rs`); see ADR 0001.

use crate::data::store::ModelList;
use clerse_protocol::{Capabilities, Model, PermissionMode};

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
pub(crate) use parser::{cut_middle, kept_output, truncate};
pub(crate) use session::{CHANGED_AT_START, ClaudeSession, Held};

/// What `claude --effort` takes, lowest first.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// What Clerse gets out of the `claude` CLI today.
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
        live_output: false, // a tool's output comes with its result
        agents: true,
        shells: true,
    }
}

/// The CLI's own aliases, for as long as it has not said its models (`features/models.rs`). Without a
/// version: which one an alias means differs between CLIs. A full model name works in `turn.send` too.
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

/// `list` with the models of [`aliases`] first, in that order: a picker shows both lists, one after the
/// other, and only the names may change. Then the others, as the CLI has them.
pub(crate) fn in_order(mut list: ModelList) -> ModelList {
    let known = aliases().offered;
    let place = |m: &Model| known.iter().position(|k| k.id == m.id);
    (list.offered).sort_by_key(|m| place(m).unwrap_or(known.len()));
    list
}
