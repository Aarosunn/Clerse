//! Per-chat CLI slash commands and skills (`chat.commands`, `chat_commands_updated`).
//!
//! Captured from Claude's `system:init` (`slash_commands`, `skills`, `terminal_slash_commands`)
//! and enriched by `system:commands_changed` (`menuDescription`, `description`, `argumentHint`).
//! Stored in the existing `settings` table under `chat:<root>/slash_commands` so the list
//! survives both UI reconnects and daemon restarts with no schema migration.

use crate::App;
use crate::drivers::claude::{CommandMeta, internal, root_of};
use clerse_protocol::{Event, NodeId, ProjectId, RpcError, SlashCommand};
use std::collections::{HashMap, HashSet};

const SETTING_KEY: &str = "slash_commands";

fn scope(chat_root: NodeId) -> String {
    format!("chat:{chat_root}")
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

fn load_for_root(app: &App, chat_root: NodeId) -> Result<Vec<SlashCommand>, rusqlite::Error> {
    let stored = app.store.get_setting(&scope(chat_root), SETTING_KEY)?;
    Ok(stored
        .and_then(|v| serde_json::from_value::<Vec<SlashCommand>>(v).ok())
        .unwrap_or_default())
}

fn save_if_changed(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    prev: &[SlashCommand],
    next: Vec<SlashCommand>,
) {
    if prev == next {
        return;
    }
    let val = serde_json::to_value(&next).expect("SlashCommand[] serializes");
    if let Err(e) = app.store.set_setting(&scope(chat_root), SETTING_KEY, &val) {
        eprintln!("clerse-daemon: could not store slash commands for chat {chat_root}: {e}");
        return;
    }
    app.emit(
        project_id,
        Event::ChatCommandsUpdated {
            node_id: chat_root,
            commands: next,
        },
    );
}

/// Record the command lists from a turn's `system:init`. Empty arrays (e.g. older reduced fixtures)
/// are ignored so they neither wipe stored commands nor emit noisy empty updates.
pub(crate) fn record_init(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    slash_commands: &[String],
    skills: &[String],
    terminal_slash_commands: &[String],
) {
    if slash_commands.is_empty() && skills.is_empty() {
        return;
    }
    let _guard = app.commands_changes();
    let prev = match load_for_root(app, chat_root) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("clerse-daemon: could not read slash commands for chat {chat_root}: {e}");
            return;
        }
    };
    let next = from_init(slash_commands, skills, terminal_slash_commands, &prev);
    save_if_changed(app, project_id, chat_root, &prev, next);
}

/// Enrich a chat's stored commands from `system:commands_changed`.
pub(crate) fn record_changed(
    app: &App,
    project_id: ProjectId,
    chat_root: NodeId,
    meta: &[CommandMeta],
) {
    if meta.is_empty() {
        return;
    }
    let _guard = app.commands_changes();
    let prev = match load_for_root(app, chat_root) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("clerse-daemon: could not read slash commands for chat {chat_root}: {e}");
            return;
        }
    };
    let next = apply_changed(&prev, meta);
    save_if_changed(app, project_id, chat_root, &prev, next);
}

/// `chat.commands`: return the latest CLI commands for `node_id`'s chat (`[]` before any process
/// has run for that chat).
pub(crate) fn list(app: &App, node_id: NodeId) -> Result<Vec<SlashCommand>, RpcError> {
    let root = root_of(app, node_id)?;
    load_for_root(app, root).map_err(internal)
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
