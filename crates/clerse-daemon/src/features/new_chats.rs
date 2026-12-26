use crate::App;
use crate::drivers::Setup;
use crate::errors::internal;
use crate::features::actions::Action;
use crate::features::agent_tools::{BRANCH, OPEN};
use crate::features::spawned::{Calls, Made};
use crate::features::{accounts, chat, inbox};
use clerse_protocol::{ItemState, Node, NodeId, PermissionMode, Project, ProjectId, TurnOptions};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

const TEXT: &str = "What its agent has to do. It is a message from you, not from the user.";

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
                "text": {"type": "string", "minLength": 1, "description": TEXT},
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
                "text": {"type": "string", "minLength": 1, "description": TEXT},
            },
            "required": ["text"],
            "additionalProperties": false,
        },
    })
}

pub(crate) async fn open(app: &Arc<App>, calls: &Calls, input: &Value) -> Result<Value, String> {
    let made = calls.take(OPEN, input).await?;
    Action::Open.check(app)?;
    let project = folder(app, &made.by, &made.input)?.id;
    begin(app, &made, project, None)
}

pub(crate) async fn branch(app: &Arc<App>, calls: &Calls, input: &Value) -> Result<Value, String> {
    let made = calls.take(BRANCH, input).await?;
    Action::Branch.check(app)?;
    let (project, before) = before(app, made.reply)?;
    begin(app, &made, project, Some(before))
}

fn begin(
    app: &App,
    made: &Made,
    project: ProjectId,
    parent: Option<NodeId>,
) -> Result<Value, String> {
    if !answers_the_user(app, made.reply)? {
        return Err(
            "a chat opens others only in a reply to the user's own words, and this is \
                    none. Say what you wanted to open"
                .into(),
        );
    }
    let options = TurnOptions {
        account_id: Some(made.by.cli.account),
        model: made.by.model.clone(),
        effort: made.by.effort.clone(),
    };
    let new = || {
        let auto = Some(PermissionMode::Auto);
        chat::create_branch(app, project, parent, None, options, auto)
    };
    let text = made.input["text"].as_str().unwrap_or_default();
    let message = inbox::write_to(app, made.reply, text, new).map_err(|e| e.message)?;
    Ok(json!({"chat": message.node_id, "state": "waiting"}))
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

fn folder(app: &App, by: &Setup, input: &Value) -> Result<Project, String> {
    let path = match &input["folder"] {
        Value::Null => by.cwd.as_path(),
        Value::String(path) => Path::new(path),
        other => return Err(format!("folder must be a path, not {other}")),
    };
    let known = app.store.list_projects().map_err(|e| internal(e).message)?;
    let known = known.into_iter().filter(|p| p.state == ItemState::Active);
    let mut found = known.filter(|p| Path::new(&p.path) == path);
    found.next().ok_or_else(|| {
        let path = path.display();
        format!("Clerse has no folder {path}: only the user can add one")
    })
}

pub(crate) fn says(app: &App, by: &Setup, tool: &str, input: &Value) -> String {
    let what = match folder(app, by, input) {
        _ if tool == BRANCH => "a branch of this chat".to_owned(),
        Ok(folder) => format!("a new chat in {}", folder.path),
        Err(why) => return format!("nothing will open: {why}"),
    };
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
}
