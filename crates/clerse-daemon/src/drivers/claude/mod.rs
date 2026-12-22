//! Driving `claude -p`: building the command (`command`), parsing its stream-json stdout
//! (`parser`), running one turn (`turn`).
//!
//! Wire format verified against claude 2.1.332, and re-checked on 2.1.339 by the captures listed
//! in `dev/fixtures/claude/README.md` (replayed in `tests.rs`); see ADR 0001.

mod command;
mod parser;
#[cfg(test)]
mod tests;
mod turn;

pub(crate) use command::{
    KillGroup, aside_command, claude_bin, describe_command, scrub_inherited_env, spawn_error,
    warn_unlisted,
};
pub(crate) use parser::{
    CliEvent, CommandMeta, SubagentResultLine, SubagentToolResultLine, SubagentToolUseLine,
    TaskNotificationLine, TaskProgressLine, TaskStartedLine, is_resume_miss, parse_line, truncate,
};
pub(crate) use turn::{
    AbortOnDrop, MAX_TEXT_BYTES, STDERR_TAIL_BYTES, TASK_LIST_ENV, bad_request, check_image_data,
    check_model, check_prompt, classify, internal, not_found, not_hidden, per_turn_cost,
    replay_text, resend_turn, root_of, setting_str, start_branch_turn, start_turn, task_list_id,
};
