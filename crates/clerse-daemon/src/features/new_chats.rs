use crate::App;
use crate::data::store::FirstRepos;
use crate::drivers::Setup;
use crate::errors::internal;
use crate::features::agent_tools::{BRANCH, OPEN};
use crate::features::chat::BranchAt;
use crate::features::projects::folder_at;
use crate::features::spawned::Made;
use crate::features::{accounts, canvas_chats, chat, inbox};
use clerse_protocol::{
    ChatMessage, ItemState, Node, NodeId, PermissionMode, Project, ProjectId, RpcError, TurnOptions,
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
    let new = || chat::create_chat(app, project, options(made), repos);
    begin(app, made, || {
        canvas_chats::with_room(app, project, || write_first(app, made, new))
    })
}

pub(crate) fn branch(app: &Arc<App>, made: &Made) -> Result<Value, String> {
    let (project, before) = before(app, made.reply)?;
    let (at, auto) = (BranchAt::Reply(before), Some(PermissionMode::Auto));
    let new = || chat::create_branch(app, project, at, options(made), auto);
    begin(app, made, || write_first(app, made, new))
}

fn begin(
    app: &App,
    made: &Made,
    write: impl FnOnce() -> Result<ChatMessage, RpcError>,
) -> Result<Value, String> {
    if !answers_the_user(app, made.reply)? {
        return Err(
            "a chat opens others only in a reply to the user's own words, and this is \
                    none. Say what you wanted to open"
                .into(),
        );
    }
    let message = write().map_err(|e| e.message)?;
    Ok(json!({"chat": message.node_id, "state": "waiting"}))
}

fn options(made: &Made) -> TurnOptions {
    TurnOptions {
        account_id: Some(made.by.cli.account),
        model: made.by.model.clone(),
        effort: made.by.effort.clone(),
    }
}

fn write_first(
    app: &App,
    made: &Made,
    new: impl FnOnce() -> Result<Node, RpcError>,
) -> Result<ChatMessage, RpcError> {
    let text = made.input["text"].as_str().unwrap_or_default();
    inbox::write_to(app, made.reply, text, new)
}

fn message_of(app: &App, reply: NodeId) -> Result<Node, String> {
    let node = |id| app.store.get_node(id).map_err(|e| internal(e).message);
    let message = node(reply)?.and_then(|reply| reply.parent_id);
    let message = message.map(node).transpose()?.flatten();
    message.ok_or_else(|| "this reply is gone".into())
}

fn answers_the_user(app: &App, reply: NodeId) -> Result<bool, String> {
    let said = message_of(app, reply)?.content;
    Ok(said.written_by.is_none() && said.shell_id.is_none() && !said.woken)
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
    starts_in: String,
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
        let starts_in = repos.first().cloned().or(home);
        Ok(Place {
            project: project.id,
            starts_in: starts_in.unwrap_or_else(|| "a new folder of Clerse".into()),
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

pub(crate) fn opens(app: &App, by: &Setup, place: &Result<Place, String>) -> String {
    let what = match place {
        Ok(place) => match &place.repos[..] {
            [first, others @ ..] if !others.is_empty() => {
                let others = others.join(", ");
                format!("a new chat in {first}, with the repo {others},")
            }
            _ => format!("a new chat in {}", place.starts_in),
        },
        Err(why) => return format!("nothing will open: {why}"),
    };
    starts_working(app, by, &what)
}

pub(crate) fn branches(app: &App, by: &Setup) -> String {
    starts_working(app, by, "a branch of this chat")
}

fn starts_working(app: &App, by: &Setup, what: &str) -> String {
    let account = accounts::list(app).unwrap_or_default().into_iter();
    let account = account.into_iter().find(|a| a.id == by.cli.account);
    let name = account.map_or_default(|a| a.name);
    format!(
        "{what} opens and starts working, in Auto mode on the account \u{201c}{name}\u{201d}, and \
         uses its quota"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::store::Store;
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
            assert_eq!(answers_the_user(&app, reply), Ok(opens), "{message:?}");
        }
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
            let want = (project, at(name), repos);
            assert_eq!(found(json!({"folder": at(name)})), Ok(want));
        }
        let want = (own, "a new folder of Clerse".to_owned(), these(&[]));
        assert_eq!(found(json!({})), Ok(want));
        for repo in ["a", "b"] {
            app.store.add_repo(reply, &at(repo)).unwrap();
        }
        let want = (own, at("a"), these(&["a", "b"]));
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
            assert!(now.1 == at("open") || now.2 == these(&["a", "open"]));
        }

        let archived = Some(ItemState::Archived);
        let away = (app.store).update_project(own, None, archived, None, None);
        away.unwrap().unwrap();
        assert_eq!(found(json!({})), Err(unknown("own")));
        assert_eq!(found(json!({"folder": "/repo"})), Err(unknown("/repo")));
    }
}
