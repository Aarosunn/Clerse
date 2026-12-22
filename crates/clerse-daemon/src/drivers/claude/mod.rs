//! Driving `claude -p`: building the command (`command`), parsing its stream-json stdout
//! (`parser`), running one turn (`turn`).
//!
//! Wire format verified against claude 2.1.332, and re-checked on 2.1.339 by the captures listed
//! in `dev/fixtures/claude/README.md` (replayed in `tests.rs`); see ADR 0001.

use clerse_protocol::{Capabilities, Model, PermissionMode};

mod command;
mod parser;
#[cfg(test)]
mod tests;
mod turn;

pub(crate) use command::{
    CONFIG_DIR_ENV, KillGroup, aside_command, claude_bin, describe_command, installed,
    scrub_inherited_env, spawn_error, warn_unlisted,
};
pub(crate) use parser::{
    CliEvent, CommandMeta, SubagentResultLine, SubagentToolResultLine, SubagentToolUseLine,
    TaskNotificationLine, TaskProgressLine, TaskStartedLine, is_resume_miss, parse_line, truncate,
};
pub(crate) use turn::{
    AbortOnDrop, MAX_TEXT_BYTES, STDERR_TAIL_BYTES, TASK_LIST_ENV, bad_request, check_image_data,
    check_model, check_options, check_prompt, classify, internal, not_found, not_hidden,
    per_turn_cost, resend_turn, restore_attempt, root_of, setting_str, start_branch_turn,
    start_turn, task_list_id,
};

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
