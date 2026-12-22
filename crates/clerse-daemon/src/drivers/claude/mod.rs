//! Driving `claude -p`: building the command (`command`), its process (`process`), parsing its
//! stream-json stdout (`parser`) and telling it as neutral events (`translate`), writing its stdin
//! (`lines`); all of it together is one conversation (`session`). What a turn does with it:
//! `execution/turn.rs`.
//!
//! Wire format verified against claude 2.1.332, and re-checked on 2.1.339 by the captures listed
//! in `dev/fixtures/claude/README.md` (replayed in `tests.rs`); see ADR 0001.

use clerse_protocol::{Capabilities, Model, PermissionMode};

mod command;
mod lines;
mod parser;
mod process;
mod session;
#[cfg(test)]
mod tests;
mod translate;

pub(crate) use command::{
    CONFIG_DIR_ENV, TASK_LIST_ENV, aside_command, claude_bin, describe_command, installed,
    spawn_error, warn_unlisted,
};
pub(crate) use lines::{allow_line, deny_line, unsupported_line};
pub(crate) use parser::{CliEvent, classify, is_resume_miss, parse_line, truncate};
pub(crate) use session::ClaudeSession;

// Not the driver's: here only until their callers name the new places.
pub(crate) use crate::drivers::process::{
    AbortOnDrop, KillGroup, STDERR_TAIL_BYTES, scrub_inherited_env,
};
pub(crate) use crate::errors::{bad_request, internal, not_found};
pub(crate) use crate::execution::start::{
    check_model, check_options, check_prompt, not_hidden, resend_turn, restore_attempt, root_of,
    setting_str, start_branch_turn, start_turn, task_list_id,
};
pub(crate) use crate::execution::turn::per_turn_cost;
pub(crate) use crate::features::attachments::{MAX_TEXT_BYTES, check_image_data};

/// What `claude --effort` takes, lowest first.
pub(crate) const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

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
        live_output: false, // a tool's output comes with its result
        agents: true,
        shells: false,
    }
}

/// The models a picker offers, by the CLI's own aliases (it has no call that lists them). A full
/// model name works in `turn.send` too.
pub(crate) fn models() -> Vec<Model> {
    let model = |id: &str, name: &str| Model {
        id: id.into(),
        name: name.into(),
        efforts: EFFORTS.map(Into::into).into(),
    };
    vec![
        model("fable", "Fable 5.2"),
        model("opus", "Opus 5.5"),
        model("sonnet", "Sonnet 5.5"),
        model("haiku", "Haiku 5.5"),
    ]
}
