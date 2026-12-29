use crate::App;
use crate::data::store::FirstRepos;
use crate::drivers::{Folders, Setup};
use crate::errors::internal;
use crate::execution::start::check_options;
use crate::features::actions::Action;
use crate::features::agent_tools::{BRANCH, OPEN};
use crate::features::canvas::Middle;
use crate::features::chat::BranchAt;
use crate::features::inbox::Stored;
use crate::features::projects::folder_at;
use crate::features::spawned::Made;
use crate::features::{accounts, canvas_chats, chat, folder, inbox, send_message};
use clerse_protocol::{
    ChatOpening, ItemState, Node, NodeId, OpeningKind, OpeningOutcome, PermissionMode, Project,
    ProjectId, RpcError, TurnOptions,
};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

fn text() -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": inbox::MOST_WORDS,
        "description": "What its agent has to do. It is a message from you, not from the user.",
    })
}

pub(crate) fn open_tool() -> Value {
    json!({
        "name": OPEN,
        "description": "Opens a new chat in Clerse and writes its first message. The chat stays \
             there for the user, works on what you wrote and knows nothing of this conversation, so say \
             all it needs. Returns its number at once; no answer comes \
             back by itself: ask for one, and it reaches you as a message. Only for what the user \
             wants as a chat of its own, and only in a reply to the user's own words.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": text(),
                "folder": {
                    "type": "string",
                    "description": "The path of a folder that Clerse knows. Left out: this one.",
                },
            },
            "required": ["text"],
            "additionalProperties": false,
        },
    })
}

pub(crate) fn branch_tool() -> Value {
    json!({
        "name": BRANCH,
        "description": "Opens a branch of this chat in Clerse and writes its first message. The \
             branch knows what was said here before the user's last message, but nothing of this \
             reply, so say what it needs of that. It stays there for the user. Returns its number \
             at once; no answer comes back by itself: ask for one, and it reaches you as a \
             message. Only in a reply to the user's own words.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "text": text(),
            },
            "required": ["text"],
            "additionalProperties": false,
        },
    })
}

pub(crate) fn open(app: &Arc<App>, made: &Made) -> Result<Value, String> {
    let place = place(app, made.reply, &made.input)?;
    if (made.shown_place.as_ref()).is_some_and(|shown| shown.as_ref() != Some(&place)) {
        return Err(
            "where this chat would open was changed after the user was asked: nothing was opened. \
             Call again, and the user is asked about it as it is now"
                .into(),
        );
    }
    let Place { project, repos, .. } = place;
    let repos = FirstRepos::These(repos);
    let new = || chat::create_chat(app, project, options(&made.by), repos);
    begin(app, made, || {
        canvas_chats::with_room(
            app,
            project,
            |_| Middle::Stays,
            || write_first(app, made, new),
        )
    })
}

pub(crate) fn branch(app: &Arc<App>, made: &Made) -> Result<Value, String> {
    let (project, before) = before(app, made.reply)?;
    let (at, auto) = (BranchAt::Reply(before), Some(PermissionMode::Auto));
    let new = || chat::create_branch(app, project, at, options(&made.by), auto);
    begin(app, made, || write_first(app, made, new))
}

fn begin(
    app: &App,
    made: &Made,
    write: impl FnOnce() -> Result<Stored, RpcError>,
) -> Result<Value, String> {
    answers_the_user(app, made.reply)?;
    let stored = write().map_err(|e| e.message)?;
    Ok(json!({"chat": stored.chat, "state": "waiting"}))
}

fn options(by: &Setup) -> TurnOptions {
    TurnOptions {
        account_id: Some(by.cli.account),
        model: by.model.clone(),
        effort: by.effort.clone(),
    }
}

fn write_first(
    app: &App,
    made: &Made,
    new: impl FnOnce() -> Result<Node, RpcError>,
) -> Result<Stored, RpcError> {
    inbox::write_to(app, made.reply, send_message::text(&made.input), new)
}

fn message_of(app: &App, reply: NodeId) -> Result<Node, String> {
    let node = |id| app.store.get_node(id).map_err(|e| internal(e).message);
    let message = node(reply)?.and_then(|reply| reply.parent_id);
    let message = message.map(node).transpose()?.flatten();
    message.ok_or_else(|| "this reply is gone".into())
}

fn answers_the_user(app: &App, reply: NodeId) -> Result<(), String> {
    let said = message_of(app, reply)?.content;
    if said.written_by.is_none() && said.shell_id.is_none() && !said.woken {
        return Ok(());
    }
    Err(
        "a chat opens others only in a reply to the user's own words, and this is none. Say what \
         you wanted to open"
            .into(),
    )
}

fn before(app: &App, reply: NodeId) -> Result<(ProjectId, NodeId), String> {
    let message = message_of(app, reply)?;
    let last = message.parent_id.map(|id| app.store.get_node(id));
    let last = last.transpose().map_err(|e| internal(e).message)?.flatten();
    let last = last.filter(|last| last.content.session_epoch == message.content.session_epoch);
    let last = last.ok_or("nothing was said here before this message: open a chat instead")?;
    Ok((message.project_id, last.id))
}

#[derive(Clone, PartialEq)]
pub(crate) struct Place {
    project: ProjectId,
    starts_in: Option<String>,
    repos: Vec<String>,
}

pub(crate) fn place(app: &App, reply: NodeId, input: &Value) -> Result<Place, String> {
    let asked = match &input["folder"] {
        Value::Null => None,
        Value::String(path) => Some(path),
        other => return Err(format!("folder must be a path, not {other}")),
    };
    let own = message_of(app, reply)?.project_id;
    let known = app.store.list_projects().map_err(|e| internal(e).message)?;
    let own = known.iter().find(|p| p.id == own);
    let own = own.ok_or("the project of this chat is gone")?;
    let unknown = |path| format!("Clerse has no folder {path}: only the user can add one");
    let is_open = |p: &&Project| p.state == ItemState::Active;
    let own = Some(own).filter(is_open).ok_or_else(|| unknown(&own.path));
    let here = |project: &Project, repos: Vec<String>| {
        let real = |path: &String| folder_at(&app.looking, path).map(|(real, _)| real);
        let repos: Result<Vec<_>, _> = repos.iter().map(real).collect();
        let repos = repos.map_err(|e| e.message)?;
        let home = project.home.as_ref().filter(|_| repos.is_empty());
        let home = home.map(real).transpose().map_err(|e| e.message)?;
        Ok(Place {
            project: project.id,
            starts_in: repos.first().cloned().or(home),
            repos,
        })
    };
    let Some(asked) = asked else {
        let (own, repos) = (own?, app.store.repos(reply));
        return here(own, repos.map_err(|e| internal(e).message)?.1);
    };
    let chats = match &own {
        Ok(own) => (app.store.repos_in(own.id)).map_err(|e| internal(e).message)?,
        Err(_) => vec![],
    };
    let find = |path: &str| {
        let is_it = |known: &str| Path::new(known) == Path::new(path);
        let these = |repo: Option<&String>| repo.cloned().into_iter().collect();
        let mut workspaces = known.iter().filter(is_open);
        if let Some(workspace) = workspaces.find(|p| is_it(&p.path)) {
            let repo = Some(&workspace.path).filter(|path| workspace.home.as_ref() != Some(path));
            return Some(here(workspace, these(repo)));
        }
        let repo = (chats.iter().flat_map(|(_, repos)| repos)).find(|repo| is_it(repo))?;
        Some(here(own.as_ref().ok()?, these(Some(repo))))
    };
    let behind_links = || {
        let is_whole = Path::new(asked).is_absolute();
        let real = is_whole.then(|| folder_at(&app.looking, asked).ok())??;
        find(&real.0)
    };
    find(asked)
        .or_else(behind_links)
        .ok_or_else(|| unknown(asked))?
}

pub(crate) fn opens(
    app: &App,
    reply: NodeId,
    by: &Setup,
    input: &Value,
    place: &Result<Place, String>,
) -> (ChatOpening, Vec<String>) {
    let starts = || {
        Action::Open.check(app)?;
        let place = place.as_ref().map_err(String::clone)?;
        let starts = OpeningOutcome::Starts {
            folder: place.starts_in.clone(),
            repos: place.repos.iter().skip(1).cloned().collect(),
            account: account_that_starts(app, reply, by, input)?,
        };
        Ok((starts, asks_first(app, by, place.project, &place.repos)?))
    };
    opening(OpeningKind::New, input, starts())
}

pub(crate) fn branches(
    app: &App,
    reply: NodeId,
    by: &Setup,
    input: &Value,
) -> (ChatOpening, Vec<String>) {
    let starts = || {
        Action::Branch.check(app)?;
        let (project, _) = before(app, reply)?;
        let starts = OpeningOutcome::Starts {
            folder: None,
            repos: vec![],
            account: account_that_starts(app, reply, by, input)?,
        };
        let (_, repos) = app.store.repos(reply).map_err(|e| internal(e).message)?;
        Ok((starts, asks_first(app, by, project, &repos)?))
    };
    opening(OpeningKind::Branch, input, starts())
}

fn opening(
    kind: OpeningKind,
    input: &Value,
    starts: Result<(OpeningOutcome, Vec<String>), String>,
) -> (ChatOpening, Vec<String>) {
    let (outcome, asks) = starts.unwrap_or_else(|why| (OpeningOutcome::Nothing { why }, vec![]));
    let text = send_message::text(input).to_owned();
    (
        ChatOpening {
            kind,
            text,
            outcome,
        },
        asks,
    )
}

fn account_that_starts(
    app: &App,
    reply: NodeId,
    by: &Setup,
    input: &Value,
) -> Result<String, String> {
    answers_the_user(app, reply)?;
    let may_start = || {
        inbox::may_write(app, reply, send_message::text(input))?;
        check_options(app, &options(by))?;
        accounts::row(app, by.cli.account)
    };
    Ok(may_start().map_err(|e| e.message)?.name)
}

fn asks_first(
    app: &App,
    by: &Setup,
    project: ProjectId,
    repos: &[String],
) -> Result<Vec<String>, String> {
    let project = app.store.get_project(project);
    let project = project.map_err(|e| internal(e).message)?;
    let project = project.ok_or("the project of this chat is gone")?;
    if repos.is_empty() && project.home.is_none() {
        return Ok(vec![]);
    }
    let folders = Folders::of(app, &project, Some(repos));
    Ok(folder::start_says(app, &folders, by.cli.driver))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
    use crate::features::spawned::tests::setup;
    use clerse_protocol::{NodeContent, NodeStatus, Role, Writer, WrittenBy};

    #[test]
    fn only_words_of_the_user_let_a_reply_open_a_chat() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let app = App::for_test(store);
        let written = |writer| NodeContent {
            written_by: Some(WrittenBy {
                writer,
                chat: None,
                reply: None,
            }),
            ..Default::default()
        };
        let told = NodeContent {
            shell_id: Some(1),
            ..Default::default()
        };
        let woken = NodeContent {
            woken: true,
            ..Default::default()
        };
        for (message, opens) in [
            (NodeContent::default(), true),
            (written(Writer::Chat), false),
            (written(Writer::Clerse), false),
            (told, false),
            (woken, false),
        ] {
            let node = |parent, role, content| {
                let made =
                    (app.store).insert_node(project, parent, role, NodeStatus::Done, content);
                made.unwrap().id
            };
            let said = node(None, Role::User, message.clone());
            let reply = node(Some(said), Role::Assistant, NodeContent::default());
            let answers = answers_the_user(&app, reply);
            assert_eq!(answers.is_ok(), opens, "{message:?}: {answers:?}");
        }
    }

    #[test]
    fn the_card_says_when_the_account_is_unknown() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let project = store.add_project("/p", "p").unwrap().id;
        let app = App::for_test(store);
        let node = |parent, role| {
            let empty = NodeContent::default();
            let made = (app.store).insert_node(project, parent, role, NodeStatus::Done, empty);
            made.unwrap().id
        };
        let first = node(Some(node(None, Role::User)), Role::Assistant);
        let reply = node(Some(node(Some(first), Role::User)), Role::Assistant);
        let mut by = setup();
        by.cli.account = 9;
        let input = json!({"text": "t"});
        let place = place(&app, reply, &input);
        assert!(place.is_ok());
        let nothing = |kind| {
            let why = "no account 9".into();
            let opening = ChatOpening {
                kind,
                text: "t".into(),
                outcome: OpeningOutcome::Nothing { why },
            };
            (opening, vec![])
        };
        let new = opens(&app, reply, &by, &input, &place);
        assert_eq!(new, nothing(OpeningKind::New));
        let branch = branches(&app, reply, &by, &input);
        assert_eq!(branch, nothing(OpeningKind::Branch));
    }

    #[test]
    fn a_folder_is_an_open_workspace_or_a_repo_of_a_chat_in_this_project() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("a.db")).unwrap();
        let real = dir.path().canonicalize().unwrap();
        let at = |name: &str| real.join(name).to_str().unwrap().to_owned();
        for name in ["own", "open", "away", "blank", "repo", "theirs", "a", "b"] {
            std::fs::create_dir(at(name)).unwrap();
        }
        let project = |name| store.add_project(&at(name), "p").unwrap().id;
        let [own, open, away, blank] = ["own", "open", "away", "blank"].map(project);
        let archive = |id| {
            let archived = Some(ItemState::Archived);
            let done = store.update_project(id, None, archived, None, None);
            done.unwrap().unwrap();
        };
        archive(away);
        let home = store.update_project(blank, None, None, None, Some(&at("blank")));
        home.unwrap().unwrap();
        let node = |project, parent, role| {
            let empty = NodeContent::default();
            let node = store.insert_node(project, parent, role, NodeStatus::Done, empty);
            node.unwrap().id
        };
        let reply = node(own, Some(node(own, None, Role::User)), Role::Assistant);
        let beside = node(own, None, Role::User);
        let theirs = node(open, None, Role::User);
        for (chat, repo) in [(beside, "repo"), (beside, "away"), (theirs, "theirs")] {
            store.add_repo(chat, &at(repo)).unwrap();
        }
        let app = App::for_test(store);
        let found = |input| {
            let place = place(&app, reply, &input)?;
            Ok::<_, String>((place.project, place.starts_in, place.repos))
        };
        let these = |names: &[&str]| names.iter().map(|name| at(name)).collect::<Vec<_>>();
        for (name, project, repos) in [
            ("open", open, these(&["open"])),
            ("repo", own, these(&["repo"])),
            ("away", own, these(&["away"])),
            ("blank", blank, these(&[])),
        ] {
            let want = (project, Some(at(name)), repos);
            assert_eq!(found(json!({"folder": at(name)})), Ok(want));
        }
        let want = (own, None, these(&[]));
        assert_eq!(found(json!({})), Ok(want));
        for repo in ["a", "b"] {
            app.store.add_repo(reply, &at(repo)).unwrap();
        }
        let want = (own, Some(at("a")), these(&["a", "b"]));
        assert_eq!(found(json!({})), Ok(want));
        let unknown = |name| {
            let path = at(name);
            format!("Clerse has no folder {path}: only the user can add one")
        };
        let theirs = json!({"folder": at("theirs")});
        assert_eq!(found(theirs), Err(unknown("theirs")));

        for (gone, asked) in [("b", json!({})), ("blank", json!({"folder": at("blank")}))] {
            let was = found(asked.clone()).unwrap();
            std::fs::remove_dir(at(gone)).unwrap();
            let why = found(asked.clone()).unwrap_err();
            assert!(why.starts_with(&at(gone)), "{why}");
            std::os::unix::fs::symlink(at("open"), at(gone)).unwrap();
            let now = found(asked).unwrap();
            assert_ne!(now, was);
            assert!(now.1 == Some(at("open")) || now.2 == these(&["a", "open"]));
        }

        let archived = Some(ItemState::Archived);
        let away = (app.store).update_project(own, None, archived, None, None);
        away.unwrap().unwrap();
        assert_eq!(found(json!({})), Err(unknown("own")));
        assert_eq!(found(json!({"folder": "/repo"})), Err(unknown("/repo")));
    }
}
