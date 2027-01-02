//! The card that asks about what a folder brings along for Claude (ADR 0032) or Antigravity (ADR
//! 0035).

use clerse_protocol::{Driver, FolderItem, FolderItemKind, FolderSettings, folder_names};

use super::FolderWait;
use super::items::{plain_line, plain_text};
use crate::canvas::scene::{FolderCard, FolderPart};
use crate::state::tildify;

pub(crate) fn folder_title(folder: &str, driver: Driver) -> String {
    let brings = match driver {
        Driver::Antigravity => "files that Antigravity reads by itself",
        Driver::Claude | Driver::Codex | Driver::Unknown => "its own Claude settings",
    };
    format!("{folder} has {brings}")
}

const FOLDER_NOTE: &str = "No keeps CLAUDE.md, and leaves out the folder's hooks, MCP servers, \
    permission rules (allow, ask, deny), skills and commands, CLAUDE.local.md and the CLAUDE.md of \
    folders above.";

const HOME_SKILLS: &str = " The project's own skills in Clerse are off in this chat then too.";

const ASKED_AGAIN: &str = " After a yes it is asked again only when one of these files is new or \
    changed. The answer can be changed in Settings.";

const INBOX_WAITS: &str = "The message that waits here goes out after the answer. ";

pub(super) fn folder_note(driver: Driver, waits: FolderWait, has_home: bool) -> String {
    match driver {
        Driver::Antigravity => {
            let waits = match waits {
                FolderWait::Message => {
                    "What you sent waits for the answer. Not now sends nothing and puts it back in \
                     its text box. "
                }
                FolderWait::Agent => "The agent waits for the answer. ",
                FolderWait::Inbox => INBOX_WAITS,
                FolderWait::Nothing => "",
            };
            format!(
                "{waits}Asked again only when one of these files is new or changed; an AGENTS.md or \
                 GEMINI.md, only when it is new."
            )
        }
        Driver::Claude | Driver::Codex | Driver::Unknown => {
            let waits = match waits {
                FolderWait::Message | FolderWait::Agent => {
                    "What you sent, or the agent, waits for the answer. "
                }
                FolderWait::Inbox => INBOX_WAITS,
                FolderWait::Nothing => "",
            };
            let skills = if has_home { HOME_SKILLS } else { "" };
            format!("{waits}{FOLDER_NOTE}{skills}{ASKED_AGAIN}")
        }
    }
}

pub(crate) const FOLDERS_LINE: &str = "Hooks, MCP servers, permission rules (allow, ask, deny), \
    variables, skills and commands a folder brings along. Counts from the next message on.";

pub(crate) fn folder_card(path: &str, home: Option<&str>, f: &FolderSettings) -> FolderCard {
    use FolderItemKind::*;
    let of = |kind: FolderItemKind| f.found.iter().filter(move |i| i.kind == kind);
    let part = |what: &str, i: &FolderItem| FolderPart {
        label: match i.name.as_str() {
            "" => plain_line(&format!("{what} \u{b7} {}", i.file)).into(),
            name if what.is_empty() => plain_line(&format!("{name} \u{b7} {}", i.file)).into(),
            name => plain_line(&format!("{what} {name} \u{b7} {}", i.file)).into(),
        },
        texts: vec![plain_text(&i.text).into()],
    };
    let mut parts: Vec<FolderPart> = (f.changed.iter())
        .map(|what| FolderPart {
            label: plain_line(&format!("Why it asks again: {what}")).into(),
            texts: vec![],
        })
        .collect();
    let whys = parts.len();
    parts.extend(of(Hook).map(|i| part("Hook", i)));
    parts.extend(of(Server).map(|i| part("MCP server", i)));
    parts.extend(of(Skill).map(|i| part("", i)));
    for file in &f.files {
        let here = |kind| of(kind).filter(|i| i.file == *file);
        let rules: Vec<_> = here(Allow).map(|i| plain_line(&i.text).into()).collect();
        if !rules.is_empty() {
            parts.push(FolderPart {
                label: plain_line(&format!("Allowed without asking \u{b7} {file}")).into(),
                texts: rules,
            });
        }
        let vars: Vec<_> = here(Env)
            .map(|i| plain_line(&format!("{}={}", i.name, i.text)).into())
            .collect();
        if !vars.is_empty() {
            parts.push(FolderPart {
                label: plain_line(&format!("Sets variables \u{b7} {file}")).into(),
                texts: vars,
            });
        }
    }
    parts.extend(of(Other).map(|i| part("Setting", i)));
    parts.extend(f.problems.iter().map(|p| FolderPart {
        label: plain_line(&format!("Not read: {p}")).into(),
        texts: vec![],
    }));
    parts.extend(of(Whole).map(|i| part("The whole file", i)));
    if !f.named.is_empty() {
        parts.push(FolderPart {
            label: "Names these files. What they hold is not shown here".into(),
            texts: f.named.iter().map(|n| plain_line(n).into()).collect(),
        });
    }
    if parts.len() == whys {
        parts.push(FolderPart {
            label: plain_line(&format!("Nothing is set in {}", f.files.join(", "))).into(),
            texts: vec![],
        });
    }
    let question = match f.driver {
        Driver::Antigravity => {
            "Start anyway? Antigravity reads these itself; Clerse cannot switch \
                                them off. What they start may run without a card."
                .into()
        }
        _ => question(
            of(Hook).count(),
            of(Server).count(),
            of(Allow).count(),
            of(Skill).count(),
            !f.problems.is_empty(),
        ),
    };
    let name = folder_names(&[path]).concat();
    FolderCard {
        driver: f.driver,
        path: path.to_owned().into(),
        title: plain_line(&folder_title(&name, f.driver)).into(),
        shown_path: plain_line(&tildify(path, home)).into(),
        parts,
        question: question.into(),
        seen: f.seen.clone().into(),
    }
}

fn question(hooks: usize, servers: usize, rules: usize, skills: usize, unread: bool) -> String {
    let some = |n: usize, one: &str| match n {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{n} {one}s")),
    };
    let all = [
        some(hooks, "hook"),
        some(servers, "MCP server"),
        some(rules, "allow rule"),
        some(skills, "skill, command, agent or workflow file").map(|s| format!("{s} with rights")),
    ];
    let all: Vec<_> = all.into_iter().flatten().collect();
    let runs = match (hooks + servers, skills) {
        (0, 0) => "",
        (_, 0) => " Hooks and servers run by themselves, without a card.",
        (0, _) => " What such a file runs or allows gets no card.",
        _ => {
            " Hooks and servers run by themselves, without a card, and so does what such a file runs or allows."
        }
    };
    let unread = match unread {
        true => " Not all could be read here: what Claude reads there can run commands too.",
        false => "",
    };
    match all.is_empty() {
        true => format!("Use them?{unread}"),
        false => format!("Use them? {}.{runs}{unread}", all.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(p: &FolderPart) -> Vec<&str> {
        p.texts.iter().map(std::convert::AsRef::as_ref).collect()
    }

    fn item(kind: FolderItemKind, name: &str, text: &str) -> FolderItem {
        FolderItem {
            kind,
            file: ".claude/settings.json".into(),
            name: name.into(),
            text: text.into(),
        }
    }

    fn card(found: Vec<FolderItem>, problems: &[&str]) -> FolderCard {
        folder_card(
            "/r",
            None,
            &FolderSettings {
                project_id: 1,
                path: None,
                driver: Driver::Claude,
                answer: None,
                changed: vec![],
                seen: String::new(),
                named: vec![],
                files: vec![".claude/settings.json".into()],
                found,
                problems: problems
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect(),
            },
        )
    }

    #[test]
    fn the_card_names_everything_whole_and_shows_hidden_characters() {
        let long = "x".repeat(5000);
        let c = card(
            vec![
                item(FolderItemKind::Allow, "", "Bash(git:*)"),
                item(FolderItemKind::Allow, "", "Edit"),
                item(FolderItemKind::Env, "NODE_OPTIONS", "--require ./x.js"),
                item(FolderItemKind::Env, "B", "1\nC=2"),
                item(FolderItemKind::Env, "D", ""),
                item(FolderItemKind::Hook, "Stop", &long),
                item(FolderItemKind::Hook, "Start", "a\nb\u{202e}c"),
                item(FolderItemKind::Other, "apiKeyHelper", "\"./k\""),
            ],
            &[".mcp.json is larger than 256 KB"],
        );
        let got: Vec<_> = (c.parts.iter())
            .map(|p| (p.label.as_ref(), texts(p)))
            .collect();
        assert_eq!(
            got,
            [
                ("Hook Stop · .claude/settings.json", vec![long.as_str()]),
                ("Hook Start · .claude/settings.json", vec!["a\nb\u{fffd}c"]),
                (
                    "Allowed without asking · .claude/settings.json",
                    vec!["Bash(git:*)", "Edit"]
                ),
                (
                    "Sets variables · .claude/settings.json",
                    vec!["NODE_OPTIONS=--require ./x.js", "B=1\u{fffd}C=2", "D="]
                ),
                (
                    "Setting apiKeyHelper · .claude/settings.json",
                    vec!["\"./k\""]
                ),
                ("Not read: .mcp.json is larger than 256 KB", vec![]),
            ]
        );
        assert_eq!(
            c.question.as_ref(),
            "Use them? 2 hooks, 2 allow rules. Hooks and servers run by themselves, without a card. \
             Not all could be read here: what Claude reads there can run commands too."
        );
    }

    #[test]
    fn a_command_with_rights_of_its_own_is_shown_with_them() {
        let text = "allowed-tools: Bash(*)\n!`make x`";
        let c = card(vec![item(FolderItemKind::Skill, "Command t", text)], &[]);
        assert_eq!(
            c.parts[0].label.as_ref(),
            "Command t \u{b7} .claude/settings.json"
        );
        assert_eq!(texts(&c.parts[0]), [text]);
        assert_eq!(
            c.question.as_ref(),
            "Use them? 1 skill, command, agent or workflow file with rights. \
             What such a file runs or allows gets no card."
        );
    }

    #[test]
    fn a_file_that_could_not_be_read_stands_there_whole_with_a_warning() {
        let whole = item(FolderItemKind::Whole, "", "{\"hooks\": 1e999");
        let c = card(vec![whole], &[".claude/settings.json is not valid JSON"]);
        assert_eq!(
            c.parts[1].label.as_ref(),
            "The whole file \u{b7} .claude/settings.json"
        );
        assert_eq!(texts(&c.parts[1]), ["{\"hooks\": 1e999"]);
        assert!(c.question.contains("can run commands too"));
    }

    #[test]
    fn a_card_that_asks_again_says_first_which_file_changed() {
        let c = folder_card(
            "/r",
            None,
            &FolderSettings {
                project_id: 1,
                path: None,
                driver: Driver::Claude,
                answer: None,
                changed: vec![
                    "ci/x\u{202e}.sh changed".into(),
                    "/r/.mcp.json is new".into(),
                ],
                seen: String::new(),
                files: vec!["/r/.mcp.json".into()],
                named: vec!["ci/x.sh".into()],
                found: vec![],
                problems: vec![],
            },
        );
        let got: Vec<_> = c.parts.iter().map(|p| p.label.as_ref()).collect();
        assert_eq!(
            got,
            [
                "Why it asks again: ci/x\u{fffd}.sh changed",
                "Why it asks again: /r/.mcp.json is new",
                "Names these files. What they hold is not shown here",
            ]
        );
        assert_eq!(texts(&c.parts[2]), ["ci/x.sh"]);
    }

    #[test]
    fn a_files_name_is_one_plain_line_wherever_it_stands() {
        use FolderItemKind::*;
        let odd = ".agents/a\nHook Stop\u{202e}.json";
        let plain = ".agents/a\u{fffd}Hook Stop\u{fffd}.json";
        for kind in [
            None,
            Some(Hook),
            Some(Server),
            Some(Skill),
            Some(Allow),
            Some(Env),
            Some(Other),
            Some(Whole),
        ] {
            let found = kind.map(|kind| FolderItem {
                file: odd.into(),
                ..item(kind, "n", "t")
            });
            let c = folder_card(
                "/r",
                None,
                &FolderSettings {
                    project_id: 1,
                    path: None,
                    driver: Driver::Antigravity,
                    answer: None,
                    changed: vec![],
                    seen: String::new(),
                    named: vec![],
                    files: vec![odd.into()],
                    found: found.into_iter().collect(),
                    problems: vec![],
                },
            );
            let labels: Vec<_> = c.parts.iter().map(|p| p.label.as_ref()).collect();
            assert_eq!(labels.len(), 1, "{kind:?}");
            assert!(labels[0].contains(plain), "{kind:?}: {labels:?}");
        }
    }

    #[test]
    fn the_texts_about_a_folders_settings_name_all_three_kinds_of_permission_rules() {
        for text in [FOLDER_NOTE, FOLDERS_LINE] {
            assert!(
                text.contains("MCP servers, permission rules (allow, ask, deny), "),
                "{text}"
            );
        }
    }

    #[test]
    fn the_note_says_what_waits_and_what_a_no_takes_away() {
        let claude = |waits, has_home| folder_note(Driver::Claude, waits, has_home);
        let waits = "What you sent, or the agent, waits for the answer. ";
        let home = "The project's own skills in Clerse are off in this chat then too. ";
        for (waits_for, starts) in [
            (FolderWait::Message, true),
            (FolderWait::Agent, true),
            (FolderWait::Nothing, false),
        ] {
            let (with, without) = (claude(waits_for, true), claude(waits_for, false));
            assert_eq!(with.starts_with(waits), starts, "{with}");
            assert_eq!(with.replace(home, ""), without);
            assert_ne!(with, without);
            let agy = folder_note(Driver::Antigravity, waits_for, true);
            assert_eq!(agy.contains("waits"), starts, "{agy}");
            assert!(!agy.contains("Clerse"), "{agy}");
        }
    }

    #[test]
    fn the_note_says_that_a_waiting_message_goes_out_after_the_answer() {
        for driver in [Driver::Claude, Driver::Antigravity] {
            let note = folder_note(driver, FolderWait::Inbox, false);
            assert!(note.starts_with(INBOX_WAITS), "{note}");
        }
    }

    #[test]
    fn empty_files_still_ask() {
        let c = card(vec![], &[]);
        assert_eq!(c.question.as_ref(), "Use them?");
        assert_eq!(
            c.parts[0].label.as_ref(),
            "Nothing is set in .claude/settings.json"
        );
    }
}
