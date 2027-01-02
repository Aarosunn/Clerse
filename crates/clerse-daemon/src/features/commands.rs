//! CLI slash commands and skills per chat and account: they live in a login's settings folder, so two
//! accounts in one chat have different ones.

use crate::App;
use crate::data::store::DbResult;
use crate::drivers::event::{CommandMeta, CommandsLine};
use crate::errors::{internal, not_found};
use crate::execution::start::root_of;
use crate::features::accounts;
use clerse_protocol::{
    AccountId, CLAUDE_TERMINAL_ONLY, Driver, Event, NodeId, ProjectId, RpcError, SlashCommand,
};
use std::collections::{HashMap, HashSet};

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
    with_terminal_only(out)
}

fn with_terminal_only(mut commands: Vec<SlashCommand>) -> Vec<SlashCommand> {
    commands.retain(|c| c.terminal_only || !CLAUDE_TERMINAL_ONLY.contains(&c.name.as_str()));
    for name in CLAUDE_TERMINAL_ONLY {
        if !commands.iter().any(|c| c.name == name) {
            commands.push(SlashCommand::terminal_only(name));
        }
    }
    commands
}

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
    let stored = stored
        .and_then(|v| serde_json::from_value::<Vec<SlashCommand>>(v).ok())
        .unwrap_or_default();
    let account = app.store.account(whose.account)?;
    Ok(match account.is_some_and(|a| a.driver == Driver::Claude) {
        true => with_terminal_only(stored),
        false => stored,
    })
}

pub(crate) fn event(app: &App, chat_root: NodeId, account: AccountId) -> DbResult<Event> {
    let whose = Whose { chat_root, account };
    Ok(Event::ChatCommandsUpdated {
        node_id: chat_root,
        account_id: account,
        commands: load(app, whose)?,
    })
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
        let rest: Vec<_> = (CLAUDE_TERMINAL_ONLY.into_iter())
            .filter(|&n| n != "doctor")
            .map(SlashCommand::terminal_only)
            .collect();
        assert_eq!(out[4..], rest, "the ones the CLI leaves out, marked");
        assert_eq!(
            out[..4],
            [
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
    fn a_command_that_needs_the_terminal_is_marked_though_the_cli_did_not() {
        let out = from_init(&[s("config"), s("verify")], &[], &[], &[]);
        let names: Vec<_> = out.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names[0], "verify");
        assert_eq!(names[1..], CLAUDE_TERMINAL_ONLY);
        assert!(out[1..].iter().all(|c| c.terminal_only));
    }

    #[test]
    fn apply_changed_enriches_existing_adds_new_and_is_idempotent() {
        let init = from_init(&[s("compact"), s("verify")], &[s("verify")], &[], &[]);
        let init: Vec<_> = init.into_iter().filter(|c| !c.terminal_only).collect();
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
        assert_eq!(apply_changed(&enriched, &meta), enriched);
    }
}
