//! CLI slash commands and skills per chat and account (`chat.commands`, `chat_commands_updated`):
//! they live in a login's settings folder, so two accounts in one chat have different ones.
//!
//! Captured from Claude's `system:init` (`slash_commands`, `skills`, `terminal_slash_commands`)
//! and enriched by `system:commands_changed` (`menuDescription`, `description`, `argumentHint`).
//! Stored in the existing `settings` table under
//! `chat:<root>/slash_commands:<account>` so the list survives both UI reconnects and daemon restarts with no schema migration.

use crate::App;
use crate::drivers::event::{CommandMeta, CommandsLine};
use crate::errors::{internal, not_found};
use crate::execution::start::root_of;
use crate::features::accounts;
use clerse_protocol::{AccountId, Event, NodeId, ProjectId, RpcError, SlashCommand};
use std::collections::{HashMap, HashSet};

/// The chat and the account a list belongs to.
#[derive(Clone, Copy)]
pub(crate) struct Whose {
    pub chat_root: NodeId,
    pub account: AccountId,
}

impl Whose {
    fn scope(self) -> String {
        format!("chat:{}", self.chat_root)
    }

    fn key(self) -> String {
        format!("slash_commands:{}", self.account)
    }
}

fn clean_name(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let name = trimmed.strip_prefix('/').unwrap_or(trimmed).trim();
    (!name.is_empty()).then_some(name)
}

/// Build a chat's normalised command list from `system:init` arrays. Preserves order, deduplicates,
/// includes any `skills` not already in `slash_commands`, marks `is_skill` and `terminal_only`,
/// and retains descriptions/argument hints already known from `prev` so a respawned process's
/// `init` does not erase metadata before `commands_changed` arrives.
pub(crate) fn from_init(
    slash_commands: &[String],
    skills: &[String],
    terminal_slash_commands: &[String],
    prev: &[SlashCommand],
) -> Vec<SlashCommand> {
    let skill_set: HashSet<&str> = skills.iter().filter_map(|s| clean_name(s)).collect();
    let term_set: HashSet<&str> = terminal_slash_commands
        .iter()
        .filter_map(|s| clean_name(s))
        .collect();
    let prev_by_name: HashMap<&str, &SlashCommand> =
        prev.iter().map(|c| (c.name.as_str(), c)).collect();

    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for raw in slash_commands.iter().chain(skills.iter()) {
        let Some(name) = clean_name(raw) else {
            continue;
        };
        if !seen.insert(name.to_owned()) {
            continue;
        }
        let existing = prev_by_name.get(name);
        out.push(SlashCommand {
            name: name.to_owned(),
            description: existing.and_then(|c| c.description.clone()),
            argument_hint: existing.and_then(|c| c.argument_hint.clone()),
            is_skill: skill_set.contains(name),
            terminal_only: term_set.contains(name),
        });
    }
    out
}

/// Enrich `prev` with metadata from `system:commands_changed`. Updates matching commands in place
/// and appends any commands reported by `commands_changed` that were not in `prev`.
pub(crate) fn apply_changed(prev: &[SlashCommand], meta: &[CommandMeta]) -> Vec<SlashCommand> {
    let mut out: Vec<SlashCommand> = prev.to_vec();
    let mut index: HashMap<String, usize> = out
        .iter()
        .enumerate()
        .map(|(i, c)| (c.name.clone(), i))
        .collect();
    for m in meta {
        let Some(name) = clean_name(&m.name) else {
            continue;
        };
        if let Some(&i) = index.get(name) {
            if m.description.is_some() {
                out[i].description = m.description.clone();
            }
            if m.argument_hint.is_some() {
                out[i].argument_hint = m.argument_hint.clone();
            }
        } else {
            index.insert(name.to_owned(), out.len());
            out.push(SlashCommand {
                name: name.to_owned(),
                description: m.description.clone(),
                argument_hint: m.argument_hint.clone(),
                is_skill: false,
                terminal_only: false,
            });
        }
    }
    out
}

fn load(app: &App, whose: Whose) -> Result<Vec<SlashCommand>, rusqlite::Error> {
    let stored = app.store.get_setting(&whose.scope(), &whose.key())?;
    Ok(stored
        .and_then(|v| serde_json::from_value::<Vec<SlashCommand>>(v).ok())
        .unwrap_or_default())
}

fn save_if_changed(
    app: &App,
    project_id: ProjectId,
    whose: Whose,
    prev: &[SlashCommand],
    next: Vec<SlashCommand>,
) {
    if prev == next {
        return;
    }
    let val = serde_json::to_value(&next).expect("SlashCommand[] serializes");
    if let Err(e) = (app.store).set_setting(&whose.scope(), &whose.key(), &val) {
        eprintln!(
            "clerse-daemon: could not store slash commands for chat {}: {e}",
            whose.chat_root
        );
        return;
    }
    app.emit(
        project_id,
        Event::ChatCommandsUpdated {
            node_id: whose.chat_root,
            account_id: whose.account,
            commands: next,
        },
    );
}

/// Keep what a CLI said about its commands. A line without a name (e.g. older reduced fixtures) is
/// ignored, so it neither wipes the stored commands nor sends an update.
pub(crate) fn record(app: &App, project_id: ProjectId, whose: Whose, line: &CommandsLine) {
    let empty = match line {
        CommandsLine::Names {
            commands, skills, ..
        } => commands.is_empty() && skills.is_empty(),
        CommandsLine::About(meta) => meta.is_empty(),
    };
    if empty {
        return;
    }
    let _guard = app.commands_changes();
    let prev = match load(app, whose) {
        Ok(p) => p,
        Err(e) => {
            eprintln!(
                "clerse-daemon: could not read slash commands for chat {}: {e}",
                whose.chat_root
            );
            return;
        }
    };
    let next = match line {
        CommandsLine::Names {
            commands,
            skills,
            terminal,
        } => from_init(commands, skills, terminal, &prev),
        CommandsLine::About(meta) => apply_changed(&prev, meta),
    };
    save_if_changed(app, project_id, whose, &prev, next);
}

/// `chat.commands`: the latest commands of `account` (`None`: `node_id`'s own) in `node_id`'s chat
/// (`[]` before any process of it has run there).
pub(crate) fn list(
    app: &App,
    node_id: NodeId,
    account: Option<AccountId>,
) -> Result<Vec<SlashCommand>, RpcError> {
    let own = (app.store.get_node(node_id).map_err(internal)?)
        .ok_or_else(|| not_found(format!("no node {node_id}")))?;
    let chat_root = root_of(app, node_id)?;
    let account = match account {
        Some(id) => accounts::cli(app, id)?.account,
        None => own.account_id,
    };
    load(app, Whose { chat_root, account }).map_err(internal)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> String {
        v.to_owned()
    }

    #[test]
    fn from_init_deduplicates_marks_skills_and_terminal_and_preserves_descriptions() {
        let prev = vec![SlashCommand {
            name: "compact".into(),
            description: Some("Free up context".into()),
            argument_hint: Some("<instructions>".into()),
            is_skill: false,
            terminal_only: false,
        }];
        let out = from_init(
            &[s("compact"), s("/verify"), s("compact"), s(""), s("doctor")],
            &[s("verify"), s("extra-skill")],
            &[s("doctor")],
            &prev,
        );
        assert_eq!(
            out,
            vec![
                SlashCommand {
                    name: "compact".into(),
                    description: Some("Free up context".into()),
                    argument_hint: Some("<instructions>".into()),
                    is_skill: false,
                    terminal_only: false,
                },
                SlashCommand {
                    name: "verify".into(),
                    description: None,
                    argument_hint: None,
                    is_skill: true,
                    terminal_only: false,
                },
                SlashCommand {
                    name: "doctor".into(),
                    description: None,
                    argument_hint: None,
                    is_skill: false,
                    terminal_only: true,
                },
                SlashCommand {
                    name: "extra-skill".into(),
                    description: None,
                    argument_hint: None,
                    is_skill: true,
                    terminal_only: false,
                },
            ]
        );
    }

    #[test]
    fn apply_changed_enriches_existing_adds_new_and_is_idempotent() {
        let init = from_init(&[s("compact"), s("verify")], &[s("verify")], &[], &[]);
        let meta = vec![
            CommandMeta {
                name: "verify".into(),
                description: Some("Try your change".into()),
                argument_hint: None,
            },
            CommandMeta {
                name: "new-plugin:run".into(),
                description: Some("Run plugin".into()),
                argument_hint: Some("<arg>".into()),
            },
        ];
        let enriched = apply_changed(&init, &meta);
        assert_eq!(enriched.len(), 3);
        assert!(enriched[1].is_skill);
        assert_eq!(enriched[1].description.as_deref(), Some("Try your change"));
        assert_eq!(enriched[2].name, "new-plugin:run");
        assert_eq!(enriched[2].argument_hint.as_deref(), Some("<arg>"));
        // Applying the exact same metadata again produces an identical list (no duplicate event).
        assert_eq!(apply_changed(&enriched, &meta), enriched);
    }
}
